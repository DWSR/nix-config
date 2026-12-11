#!/usr/bin/env python3
"""Unit cases for the root LiteLLM service companion app.

The conformance check cannot evaluate the real Home Manager module inside its
sandbox, so these cases exercise the app's fixed-fixture boundary with
synthetic evaluator streams: the valid Home Manager control, each mapped
negative fixture and its exact required diagnostic, unrelated failures,
unexpected success, missing fixtures, spawn errors, timeouts, signals, and
`--output` cleanup. The separate live run (enabled with
`NIXTEST_LITELLM_SERVICE_LIVE=1`) evaluates the real fixtures with normal store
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
    os.environ.get("NIXTEST_ROOT_LITELLM_SERVICE_APP")
    or REPO / "checks" / "lib" / "nixtest-root-litellm-service.py"
)


def load_app():
    spec = importlib.util.spec_from_file_location(
        "nixtest_root_litellm_service", str(APP)
    )
    if spec is None or spec.loader is None:
        raise RuntimeError("cannot load service app from %s" % APP)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


SERVICE = load_app()

FIXTURES = pathlib.Path(
    os.environ.get("NIXTEST_ROOT_LITELLM_SERVICE_FIXTURES")
    or REPO / SERVICE.FIXTURE_DIR
)
BASELINE = pathlib.Path(
    os.environ.get("NIXTEST_ROOT_LITELLM_SERVICE_BASELINE")
    or REPO / "tests" / "litellm-service" / "hm-render.test.js"
)


def control_stdout():
    return json.dumps(SERVICE.CONTROL_PROJECTION)


def make_repo(workdir):
    repo = pathlib.Path(workdir) / "repo"
    fixtures = repo / SERVICE.FIXTURE_DIR
    fixtures.mkdir(parents=True)
    (repo / "flake.nix").write_text("{}\n")
    for name in [SERVICE.CONTROL_FIXTURE] + [
        case["fixture"] for case in SERVICE.CASES
    ]:
        (fixtures / name).write_text("# fixture\n")
    return repo


class FixtureWiringTests(unittest.TestCase):
    def test_every_declared_fixture_exists_in_the_repository(self):
        for name in [SERVICE.CONTROL_FIXTURE] + [
            case["fixture"] for case in SERVICE.CASES
        ]:
            with self.subTest(fixture=name):
                self.assertTrue(
                    (FIXTURES / name).is_file(),
                    "missing fixture %s" % name,
                )

    def test_every_diagnostic_uses_the_production_prefix(self):
        for case in SERVICE.CASES:
            with self.subTest(case=case["case"]):
                self.assertTrue(
                    case["diagnostic"].startswith("programs.litellm.")
                )

    def test_case_names_match_the_baseline_suite(self):
        baseline = BASELINE.read_text()
        for case in SERVICE.CASES:
            with self.subTest(case=case["case"]):
                self.assertIn(
                    "test('%s'" % case["case"].replace("'", "\\'"), baseline
                )


class ControlTests(unittest.TestCase):
    def test_valid_control_passes(self):
        SERVICE.validate_control(0, control_stdout(), "")

    def test_control_failure_fails(self):
        with self.assertRaisesRegex(SERVICE.ServiceFailure, "valid control failed"):
            SERVICE.validate_control(1, "", "error: evaluation failed")

    def test_control_unrelated_failure_fails(self):
        with self.assertRaisesRegex(SERVICE.ServiceFailure, "unrelated"):
            SERVICE.validate_control(
                0, control_stdout(), "error: cannot connect to daemon"
            )

    def test_control_wrong_projection_fails(self):
        payload = json.loads(control_stdout())
        payload["label"] = "org.example.wrong"
        with self.assertRaisesRegex(SERVICE.ServiceFailure, "projected"):
            SERVICE.validate_control(0, json.dumps(payload), "")

    def test_control_wrong_shape_fails(self):
        with self.assertRaisesRegex(SERVICE.ServiceFailure, "JSON object"):
            SERVICE.validate_control(0, json.dumps([]), "")

    def test_control_non_json_fails(self):
        with self.assertRaisesRegex(SERVICE.ServiceFailure, "did not return JSON"):
            SERVICE.validate_control(0, "not json", "")


class CollectionTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="nixtest-service-app-test-")
        self.addCleanup(self.temporary.cleanup)
        self.repo = make_repo(self.temporary.name)

    def failure(self, case):
        return (1, "", "error: %s\n" % case["diagnostic"])

    def responses(self):
        return [(0, control_stdout(), "")] + [
            self.failure(case) for case in SERVICE.CASES
        ]

    def collect(self, responses):
        with mock.patch.object(SERVICE, "run_nix", side_effect=responses):
            return SERVICE.collect_observations(str(self.repo), "nix", 5.0)

    def test_emits_one_observation_per_negative_fixture(self):
        observations = self.collect(self.responses())
        self.assertEqual(len(observations), len(SERVICE.CASES))
        for observation, case in zip(observations, SERVICE.CASES):
            with self.subTest(case=case["case"]):
                self.assertEqual(observation["suite"], "root/litellm-service")
                self.assertEqual(observation["case"], case["case"])
                self.assertEqual(
                    observation["actual"],
                    {
                        "status": 1,
                        "signal": None,
                        "diagnostic": case["diagnostic"],
                    },
                )

    def test_each_negative_requires_its_exact_diagnostic(self):
        for index, case in enumerate(SERVICE.CASES):
            with self.subTest(case=case["case"]):
                responses = self.responses()
                responses[index + 1] = (1, "", "error: some other diagnostic\n")
                with self.assertRaisesRegex(
                    SERVICE.ServiceFailure, "required diagnostic"
                ):
                    self.collect(responses)

    def test_unexpected_success_fails(self):
        responses = self.responses()
        responses[1] = (0, control_stdout(), "")
        with self.assertRaisesRegex(
            SERVICE.ServiceFailure, "unexpectedly succeeded"
        ):
            self.collect(responses)

    def test_unrelated_failure_fails(self):
        responses = self.responses()
        responses[1] = (1, "", "error: cannot connect to daemon\n")
        with self.assertRaisesRegex(SERVICE.ServiceFailure, "unrelated"):
            self.collect(responses)

    def test_control_failure_stops_before_negatives(self):
        responses = [(1, "", "error: evaluation failed")] + self.responses()[1:]
        with self.assertRaisesRegex(SERVICE.ServiceFailure, "valid control failed"):
            self.collect(responses)

    def test_missing_control_fixture_fails(self):
        (self.repo / SERVICE.FIXTURE_DIR / SERVICE.CONTROL_FIXTURE).unlink()
        with self.assertRaisesRegex(SERVICE.ServiceFailure, "missing fixture"):
            self.collect(self.responses())

    def test_missing_negative_fixture_fails(self):
        (self.repo / SERVICE.FIXTURE_DIR / SERVICE.CASES[0]["fixture"]).unlink()
        with self.assertRaisesRegex(SERVICE.ServiceFailure, "missing fixture"):
            self.collect(self.responses())


class RunNixTests(unittest.TestCase):
    def test_spawn_error_fails(self):
        with self.assertRaisesRegex(SERVICE.ServiceFailure, "cannot start nix"):
            SERVICE.run_nix("/nonexistent/nix", "true", ".", 5.0)

    def test_timeout_fails(self):
        process = mock.Mock()
        process.wait.side_effect = [subprocess.TimeoutExpired("nix", 1), 0]
        with mock.patch.object(SERVICE.subprocess, "Popen", return_value=process):
            with self.assertRaisesRegex(SERVICE.ServiceFailure, "timed out"):
                SERVICE.run_nix("nix", "true", ".", 1.0)
        process.kill.assert_called_once()

    def test_signal_fails(self):
        process = mock.Mock()
        process.wait.return_value = -9
        with mock.patch.object(SERVICE.subprocess, "Popen", return_value=process):
            with self.assertRaisesRegex(SERVICE.ServiceFailure, "signal 9"):
                SERVICE.run_nix("nix", "true", ".", 5.0)


class OutputTests(unittest.TestCase):
    def observation(self):
        return [
            {
                "suite": "root/litellm-service",
                "case": SERVICE.CASES[0]["case"],
                "actual": {
                    "status": 1,
                    "signal": None,
                    "diagnostic": SERVICE.CASES[0]["diagnostic"],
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
        with mock.patch.multiple(SERVICE, **patches):
            return SERVICE.main(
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
        with tempfile.TemporaryDirectory(prefix="nixtest-service-app-test-") as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            self.assertEqual(self.run_main(output, workdir), 0)
            self.assertEqual(json.loads(output.read_text()), self.observation())

    def test_main_removes_the_output_file_on_failure(self):
        with tempfile.TemporaryDirectory(prefix="nixtest-service-app-test-") as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            output.write_text("stale")
            stderr = io.StringIO()
            with redirect_stderr(stderr):
                self.assertEqual(
                    self.run_main(
                        output,
                        workdir,
                        collect_observations=mock.Mock(
                            side_effect=SERVICE.ServiceFailure("declared failure")
                        ),
                    ),
                    1,
                )
            self.assertFalse(output.exists(), "a failed app must not leave output")
            self.assertIn(
                "nixtest-eval-root-litellm-service: declared failure",
                stderr.getvalue(),
            )
            self.assertNotIn("Traceback", stderr.getvalue())

    def test_repo_without_flake_fails_without_traceback(self):
        with tempfile.TemporaryDirectory(prefix="nixtest-service-app-test-") as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            stderr = io.StringIO()
            with redirect_stderr(stderr):
                code = SERVICE.main(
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
        with tempfile.TemporaryDirectory(prefix="nixtest-service-app-test-") as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            output.write_text("stale")
            stderr = io.StringIO()
            with mock.patch.dict(os.environ, {"NIXTEST_TIMEOUT": "soon"}):
                with redirect_stderr(stderr):
                    with self.assertRaises(SystemExit):
                        SERVICE.main(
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
        os.environ.get("NIXTEST_LITELLM_SERVICE_LIVE") == "1",
        "set NIXTEST_LITELLM_SERVICE_LIVE=1 to evaluate the real fixtures",
    )
    def test_live_control_and_negative_fixtures(self):
        nix = shutil.which("nix")
        if nix is None:
            self.skipTest("nix is required")
        observations = SERVICE.collect_observations(str(REPO), nix, 600.0)
        self.assertEqual(len(SERVICE.CASES), 3)
        self.assertEqual(
            [observation["case"] for observation in observations],
            [case["case"] for case in SERVICE.CASES],
        )
        for observation, case in zip(observations, SERVICE.CASES):
            with self.subTest(case=case["case"]):
                self.assertEqual(observation["actual"]["status"], 1)
                self.assertEqual(
                    observation["actual"]["diagnostic"], case["diagnostic"]
                )


if __name__ == "__main__":
    unittest.main()
