#!/usr/bin/env python3
"""Unit cases for the root Git MCP signing companion app.

The conformance check cannot evaluate the real Darwin host inside its sandbox,
so these cases exercise the app's fixed-fixture boundary with synthetic
evaluator streams: the valid host control, each mapped negative fixture and its
required option diagnostic, unrelated failures, unexpected success, forbidden
messages, missing fixtures, spawn errors, timeouts, signals, and `--output`
cleanup. The separate live run (enabled with
`NIXTEST_GIT_MCP_SIGNING_LIVE=1`) evaluates the real fixtures with normal store
access.
"""

import importlib.util
import io
import json
import os
import pathlib
import shutil
import subprocess
import tempfile
import unittest
from contextlib import redirect_stderr
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parents[2]
APP = pathlib.Path(
    os.environ.get("NIXTEST_ROOT_GIT_MCP_SIGNING_APP")
    or REPO / "checks" / "lib" / "nixtest-root-git-mcp-signing.py"
)


def load_app():
    spec = importlib.util.spec_from_file_location(
        "nixtest_root_git_mcp_signing", str(APP)
    )
    if spec is None or spec.loader is None:
        raise RuntimeError("cannot load signing app from %s" % APP)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


SIGNING = load_app()

FIXTURES = pathlib.Path(
    os.environ.get("NIXTEST_ROOT_GIT_MCP_SIGNING_FIXTURES")
    or REPO / SIGNING.FIXTURE_DIR
)
BASELINE = pathlib.Path(
    os.environ.get("NIXTEST_ROOT_GIT_MCP_SIGNING_BASELINE")
    or REPO / "tests" / "git-mcp" / "hm-render.test.js"
)


def fixture_data():
    return json.loads((FIXTURES / SIGNING.CASES_FILE).read_text())


def negative_cases():
    return [case for case in fixture_data()["cases"] if not case.get("valid")]


def control_stdout():
    enrollment = fixture_data()["fixtureEnrollment"]
    return json.dumps(
        {
            "drvPath": "/nix/store/00000000000000000000000000000000-darwin-system.drv",
            "signing": {
                "enable": True,
                "identityLabel": enrollment["identityLabel"],
                "ctkPublicKeyHash": enrollment["ctkPublicKeyHash"],
                "stateDir": enrollment["stateDir"],
            },
        }
    )


def make_repo(workdir, data=None):
    repo = pathlib.Path(workdir) / "repo"
    fixtures = repo / SIGNING.FIXTURE_DIR
    fixtures.mkdir(parents=True)
    (repo / "flake.nix").write_text("{}\n")
    payload = fixture_data() if data is None else data
    (fixtures / SIGNING.CASES_FILE).write_text(json.dumps(payload))
    return repo


class FixtureWiringTests(unittest.TestCase):
    def test_fixture_table_is_locked_and_unique(self):
        data = fixture_data()
        self.assertEqual(data["schemaVersion"], 1)
        enrollment = data["fixtureEnrollment"]
        self.assertEqual(
            enrollment["stateDir"], "/var/tmp/git-mcp-signing-fixture-state"
        )
        self.assertEqual(enrollment["identityLabel"], "git-mcp-signing-fixture")
        self.assertEqual(
            enrollment["ctkPublicKeyHash"],
            "abcdefabcdefabcdefabcdefabcdefabcdefabcd",
        )
        names = [case["fixture"] for case in data["cases"]]
        self.assertEqual(len(names), len(set(names)), "fixture names must be unique")

    def test_twenty_three_negative_cases_are_declared(self):
        cases = negative_cases()
        self.assertEqual(len(cases), 23)
        valid = [case for case in fixture_data()["cases"] if case.get("valid")]
        self.assertEqual(len(valid), 1)
        self.assertEqual(valid[0]["fixture"], SIGNING.CONTROL_CASE)

    def test_every_negative_case_names_a_required_option(self):
        allowed = {
            "identityLabel",
            "githubSigningKeyRegistered",
            "stateDir",
            "ctkPublicKeyHash",
            "sshPublicKey",
            "sshFingerprint",
            "signerPackage",
            "adminPackage",
        }
        for case in negative_cases():
            with self.subTest(case=case["case"]):
                self.assertTrue(case["required"])
                self.assertLessEqual(set(case["required"]), allowed)
                self.assertTrue(case["case"].startswith(case["baselineCase"]))
                self.assertIn(case["subcase"], case["case"])

    def test_every_baseline_name_appears_in_the_baseline_suite(self):
        baseline = BASELINE.read_text()
        for case in negative_cases():
            with self.subTest(case=case["case"]):
                self.assertIn(
                    "test('%s'" % case["baselineCase"].replace("'", "\\'"),
                    baseline,
                )

    def test_fixture_specs_cover_the_baseline_wire_cases(self):
        specs = {
            case.get("sshPublicKeySpec", {}).get("kind")
            for case in negative_cases()
            if case.get("sshPublicKeySpec")
        }
        self.assertEqual(
            specs,
            {
                "invalid-point",
                "large-application",
                "nul-application",
                "trailing-wire",
                "truncate-base64",
                "unpadded-partial",
            },
        )

    def test_large_valid_key_fixture_is_within_the_accepted_line_bound(self):
        path = FIXTURES / SIGNING.LARGE_VALID_KEY_FIXTURE
        self.assertTrue(path.is_file(), "missing %s" % path)
        public_key = path.read_text().strip()
        self.assertGreater(len(public_key), 16 * 1024)
        self.assertLessEqual(len(public_key), 64 * 1024)
        self.assertNotIn("PRIVATE KEY", public_key)


class ConstructionTests(unittest.TestCase):
    def enrollment(self):
        return fixture_data()["fixtureEnrollment"]

    def test_truncated_base64_blob_shrinks_by_eight_characters(self):
        key = SIGNING.build_ssh_public_key(
            {"kind": "truncate-base64", "characters": 8}, self.enrollment()
        )
        original = self.enrollment()["sshPublicKey"].split(" ")[1]
        self.assertEqual(key.split(" ")[1], original[:-8])

    def test_trailing_wire_and_invalid_point_keep_blob_length(self):
        enrollment = self.enrollment()
        original = enrollment["sshPublicKey"].split(" ")[1]
        trailing = SIGNING.build_ssh_public_key(
            {"kind": "trailing-wire"}, enrollment
        )
        invalid = SIGNING.build_ssh_public_key(
            {"kind": "invalid-point"}, enrollment
        )
        self.assertEqual(len(trailing.split(" ")[1]) - len(original), 4)
        self.assertEqual(len(invalid.split(" ")[1]), len(original))
        self.assertNotEqual(invalid.split(" ")[1], original)

    def test_nul_application_is_wire_encoded_with_a_nul_byte(self):
        key = SIGNING.build_ssh_public_key({"kind": "nul-application"}, self.enrollment())
        blob = SIGNING.base64.b64decode(key.split(" ")[1])
        self.assertIn(b"\x00", blob)

    def test_over_64_kib_key_line_is_rejected_by_the_length_bound(self):
        key = SIGNING.build_ssh_public_key(
            {"kind": "large-application", "bytes": 48 * 1024}, self.enrollment()
        )
        self.assertGreater(len(key), SIGNING.MAX_SSH_PUBLIC_KEY_LINE_LENGTH)

    def test_sixteen_kib_application_matches_the_committed_fixture(self):
        key = SIGNING.build_ssh_public_key(
            {"kind": "application", "bytes": 16 * 1024}, self.enrollment()
        )
        committed = (FIXTURES / SIGNING.LARGE_VALID_KEY_FIXTURE).read_text().strip()
        self.assertEqual(key, committed)

    def test_unpadded_partial_base64_drops_the_padding(self):
        key = SIGNING.build_ssh_public_key(
            {"kind": "unpadded-partial"}, self.enrollment()
        )
        self.assertFalse(key.split(" ")[1].endswith("="))


class ControlTests(unittest.TestCase):
    def test_valid_control_passes(self):
        SIGNING.validate_control(
            0, control_stdout(), "", fixture_data()["fixtureEnrollment"]
        )

    def test_control_failure_fails(self):
        with self.assertRaisesRegex(SIGNING.SigningFailure, "valid control failed"):
            SIGNING.validate_control(
                1, "", "error: evaluation failed", fixture_data()["fixtureEnrollment"]
            )

    def test_control_unrelated_failure_fails(self):
        with self.assertRaisesRegex(SIGNING.SigningFailure, "unrelated"):
            SIGNING.validate_control(
                0,
                control_stdout(),
                "error: cannot connect to daemon",
                fixture_data()["fixtureEnrollment"],
            )

    def test_control_wrong_signing_fails(self):
        payload = json.loads(control_stdout())
        payload["signing"]["identityLabel"] = "wrong"
        with self.assertRaisesRegex(SIGNING.SigningFailure, "signing"):
            SIGNING.validate_control(
                0, json.dumps(payload), "", fixture_data()["fixtureEnrollment"]
            )

    def test_control_wrong_shape_fails(self):
        with self.assertRaisesRegex(SIGNING.SigningFailure, "JSON object"):
            SIGNING.validate_control(
                0, "[]", "", fixture_data()["fixtureEnrollment"]
            )

    def test_control_bad_drv_path_fails(self):
        payload = json.loads(control_stdout())
        payload["drvPath"] = "not-a-store-path"
        with self.assertRaisesRegex(SIGNING.SigningFailure, "drvPath"):
            SIGNING.validate_control(
                0, json.dumps(payload), "", fixture_data()["fixtureEnrollment"]
            )

    def test_control_non_json_fails(self):
        with self.assertRaisesRegex(SIGNING.SigningFailure, "did not return JSON"):
            SIGNING.validate_control(
                0, "not json", "", fixture_data()["fixtureEnrollment"]
            )


class CollectionTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(
            prefix="nixtest-signing-app-test-"
        )
        self.addCleanup(self.temporary.cleanup)
        self.repo = make_repo(self.temporary.name)

    def failure(self, case):
        diagnostics = "\n".join("error: %s" % token for token in case["required"])
        return (1, "", diagnostics + "\n")

    def responses(self):
        return [(0, control_stdout(), "")] + [
            self.failure(case) for case in negative_cases()
        ]

    def collect(self, responses):
        with mock.patch.object(SIGNING, "run_nix", side_effect=responses):
            return SIGNING.collect_observations(str(self.repo), "nix", 5.0)

    def test_emits_one_observation_per_negative_fixture(self):
        observations = self.collect(self.responses())
        cases = negative_cases()
        self.assertEqual(len(observations), 23)
        for observation, case in zip(observations, cases):
            with self.subTest(case=case["case"]):
                self.assertEqual(observation["suite"], "root/git-mcp-signing")
                self.assertEqual(observation["case"], case["case"])
                self.assertEqual(
                    observation["actual"],
                    {
                        "status": 1,
                        "signal": None,
                        "diagnostic": case["required"][0],
                        "required": case["required"],
                        "forbidden": case.get("forbidden", []),
                    },
                )

    def test_each_negative_requires_all_required_diagnostics(self):
        for index, case in enumerate(negative_cases()):
            with self.subTest(case=case["case"]):
                responses = self.responses()
                responses[index + 1] = (1, "", "error: some other diagnostic\n")
                with self.assertRaisesRegex(
                    SIGNING.SigningFailure, "required diagnostic"
                ):
                    self.collect(responses)

    def test_each_negative_requires_every_required_diagnostic(self):
        data = fixture_data()
        data["cases"][1]["required"] = data["cases"][1]["required"] + [
            "ctkPublicKeyHash"
        ]
        (self.repo / SIGNING.FIXTURE_DIR / SIGNING.CASES_FILE).write_text(
            json.dumps(data)
        )
        with self.assertRaisesRegex(SIGNING.SigningFailure, "required diagnostic"):
            self.collect(self.responses())

    def test_forbidden_diagnostic_fails(self):
        index = next(
            index
            for index, case in enumerate(negative_cases())
            if case.get("forbidden")
        )
        case = negative_cases()[index]
        responses = self.responses()
        responses[index + 1] = (
            1,
            "",
            "error: %s\nstack overflow\n" % case["required"][0],
        )
        with self.assertRaisesRegex(SIGNING.SigningFailure, "forbidden"):
            self.collect(responses)

    def test_unexpected_success_fails(self):
        responses = self.responses()
        responses[1] = (0, control_stdout(), "")
        with self.assertRaisesRegex(SIGNING.SigningFailure, "unexpectedly succeeded"):
            self.collect(responses)

    def test_unrelated_failure_fails(self):
        responses = self.responses()
        responses[1] = (1, "", "error: cannot connect to daemon\n")
        with self.assertRaisesRegex(SIGNING.SigningFailure, "unrelated"):
            self.collect(responses)

    def test_control_failure_stops_before_negatives(self):
        responses = [(1, "", "error: evaluation failed")] + self.responses()[1:]
        with self.assertRaisesRegex(SIGNING.SigningFailure, "valid control failed"):
            self.collect(responses)

    def test_missing_fixture_file_fails(self):
        (self.repo / SIGNING.FIXTURE_DIR / SIGNING.CASES_FILE).unlink()
        with self.assertRaisesRegex(SIGNING.SigningFailure, "missing fixture"):
            self.collect(self.responses())

    def test_missing_case_fails(self):
        data = fixture_data()
        (self.repo / SIGNING.FIXTURE_DIR / SIGNING.CASES_FILE).write_text(
            json.dumps(dict(data, cases=[data["cases"][0]] + data["cases"][2:]))
        )
        with self.assertRaisesRegex(SIGNING.SigningFailure, "negative cases"):
            self.collect(self.responses())

    def test_malformed_fixture_table_fails(self):
        data = fixture_data()
        broken = dict(data, cases=data["cases"] + [data["cases"][0]])
        (self.repo / SIGNING.FIXTURE_DIR / SIGNING.CASES_FILE).write_text(
            json.dumps(broken)
        )
        with self.assertRaisesRegex(SIGNING.SigningFailure, "duplicate fixture"):
            self.collect(self.responses())


class RunNixTests(unittest.TestCase):
    def test_spawn_error_fails(self):
        with self.assertRaisesRegex(SIGNING.SigningFailure, "cannot start nix"):
            SIGNING.run_nix("/nonexistent/nix", "true", ".", 5.0)

    def test_timeout_fails(self):
        process = mock.Mock()
        process.wait.side_effect = [subprocess.TimeoutExpired("nix", 1), 0]
        with mock.patch.object(SIGNING.subprocess, "Popen", return_value=process):
            with self.assertRaisesRegex(SIGNING.SigningFailure, "timed out"):
                SIGNING.run_nix("nix", "true", ".", 1.0)
        process.kill.assert_called_once()

    def test_signal_fails(self):
        process = mock.Mock()
        process.wait.return_value = -9
        with mock.patch.object(SIGNING.subprocess, "Popen", return_value=process):
            with self.assertRaisesRegex(SIGNING.SigningFailure, "signal 9"):
                SIGNING.run_nix("nix", "true", ".", 5.0)


class OutputTests(unittest.TestCase):
    def observation(self):
        case = negative_cases()[0]
        return [
            {
                "suite": "root/git-mcp-signing",
                "case": case["case"],
                "actual": {
                    "status": 1,
                    "signal": None,
                    "diagnostic": case["required"][0],
                    "required": case["required"],
                    "forbidden": case.get("forbidden", []),
                },
            }
        ]

    def run_main(self, output, workdir, **overrides):
        repo = pathlib.Path(workdir) / "repo"
        repo.mkdir()
        (repo / "flake.nix").write_text("{}\n")
        patches = {
            "collect_observations": mock.Mock(return_value=self.observation()),
        }
        patches.update(overrides)
        with mock.patch.multiple(SIGNING, **patches):
            return SIGNING.main(
                [
                    "--repo",
                    str(repo),
                    "--nix",
                    "nix",
                    "--output",
                    str(output),
                ]
            )

    def test_main_writes_the_output_file(self):
        with tempfile.TemporaryDirectory(
            prefix="nixtest-signing-app-test-"
        ) as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            self.assertEqual(self.run_main(output, workdir), 0)
            self.assertEqual(json.loads(output.read_text()), self.observation())

    def test_main_removes_the_output_file_on_failure(self):
        with tempfile.TemporaryDirectory(
            prefix="nixtest-signing-app-test-"
        ) as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            output.write_text("stale")
            stderr = io.StringIO()
            with redirect_stderr(stderr):
                self.assertEqual(
                    self.run_main(
                        output,
                        workdir,
                        collect_observations=mock.Mock(
                            side_effect=SIGNING.SigningFailure("declared failure")
                        ),
                    ),
                    1,
                )
            self.assertFalse(output.exists(), "a failed app must not leave output")
            self.assertIn(
                "nixtest-eval-root-git-mcp-signing: declared failure",
                stderr.getvalue(),
            )
            self.assertNotIn("Traceback", stderr.getvalue())

    def test_repo_without_flake_fails_without_traceback(self):
        with tempfile.TemporaryDirectory(
            prefix="nixtest-signing-app-test-"
        ) as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            stderr = io.StringIO()
            with redirect_stderr(stderr):
                code = SIGNING.main(
                    [
                        "--repo",
                        workdir,
                        "--nix",
                        "nix",
                        "--output",
                        str(output),
                    ]
                )
            self.assertEqual(code, 1)
            self.assertIn("not a nix-config checkout", stderr.getvalue())
            self.assertNotIn("Traceback", stderr.getvalue())

    def test_invalid_timeout_removes_stale_output(self):
        with tempfile.TemporaryDirectory(
            prefix="nixtest-signing-app-test-"
        ) as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            output.write_text("stale")
            stderr = io.StringIO()
            with mock.patch.dict(os.environ, {"NIXTEST_TIMEOUT": "soon"}):
                with redirect_stderr(stderr):
                    with self.assertRaises(SystemExit):
                        SIGNING.main(
                            [
                                "--repo",
                                workdir,
                                "--nix",
                                "nix",
                                "--output",
                                str(output),
                            ]
                        )
            self.assertFalse(output.exists(), "a parse failure must not leave output")
            self.assertIn("NIXTEST_TIMEOUT", stderr.getvalue())
            self.assertNotIn("Traceback", stderr.getvalue())


class LiveTests(unittest.TestCase):
    @unittest.skipUnless(
        os.environ.get("NIXTEST_GIT_MCP_SIGNING_LIVE") == "1",
        "set NIXTEST_GIT_MCP_SIGNING_LIVE=1 to evaluate the real fixtures",
    )
    def test_live_control_and_negative_fixtures(self):
        nix = shutil.which("nix")
        if nix is None:
            self.skipTest("nix is required")
        observations = SIGNING.collect_observations(str(REPO), nix, 600.0)
        self.assertEqual(len(observations), 23)
        cases = negative_cases()
        self.assertEqual(
            [observation["case"] for observation in observations],
            [case["case"] for case in cases],
        )
        for observation, case in zip(observations, cases):
            with self.subTest(case=case["case"]):
                self.assertEqual(observation["actual"]["status"], 1)
                self.assertEqual(
                    observation["actual"]["diagnostic"], case["required"][0]
                )


if __name__ == "__main__":
    unittest.main()
