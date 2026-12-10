#!/usr/bin/env python3
"""Unit cases for the root LiteLLM catalog companion app.

The conformance check cannot evaluate the production catalog inside its
sandbox, so these cases exercise the app's fixed-fixture boundary with
synthetic evaluator streams: the independent valid control, each mapped
negative fixture and its exact `litellm-catalog:` diagnostic, unrelated
failures, unexpected success, missing fixtures, spawn errors, timeouts,
signals, and `--output` cleanup. The separate live run (enabled with
`NIXTEST_LITELLM_LIVE=1`) evaluates the real fixtures with normal store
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
    os.environ.get("NIXTEST_ROOT_LITELLM_CATALOG_APP")
    or REPO / "checks" / "lib" / "nixtest-root-litellm-catalog.py"
)


def load_app():
    spec = importlib.util.spec_from_file_location("nixtest_root_litellm_catalog", str(APP))
    if spec is None or spec.loader is None:
        raise RuntimeError("cannot load catalog app from %s" % APP)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


CATALOG = load_app()

FIXTURES = pathlib.Path(
    os.environ.get("NIXTEST_ROOT_LITELLM_CATALOG_FIXTURES")
    or REPO / CATALOG.FIXTURE_DIR
)
BASELINE = pathlib.Path(
    os.environ.get("NIXTEST_ROOT_LITELLM_CATALOG_BASELINE")
    or REPO / "tests" / "litellm-routing" / "catalog.test.js"
)

NEW_NEGATIVES = {
    "an empty group names the logical model": (
        "empty-group.nix",
        "litellm-catalog: logical model 'foo' has no deployments",
    ),
    "an unknown provider names the deployment and the provider": (
        "unknown-provider.nix",
        "litellm-catalog: logical model 'foo' deployment 'foo@nope' names "
        "unknown provider 'nope'",
    ),
    "a logical id containing a slash names the id and the token": (
        "logical-id-slash.nix",
        "litellm-catalog: logical model 'foo/bar' must not contain provider "
        "or path token '/'",
    ),
    "a logical id containing a provider token names the id and the token": (
        "logical-id-provider-token.nix",
        "litellm-catalog: logical model 'chatgptfoo' must not contain "
        "provider or path token 'chatgpt'",
    ),
    "a duplicate deployment id names the logical model and the duplicate": (
        "duplicate-deployment-id.nix",
        "litellm-catalog: logical model 'baz' has duplicate deployment id "
        "'baz@p'",
    ),
    "an invalid default model names the model": (
        "invalid-default-model.nix",
        "litellm-catalog: default model 'nope' is not a logical model",
    ),
}


def control_stdout():
    return json.dumps(
        [
            {
                "model_name": "solo",
                "model_info": {"id": "solo@p"},
                "litellm_params": {"weight": 1, "order": 1},
            }
        ]
    )


def make_repo(workdir):
    repo = pathlib.Path(workdir) / "repo"
    fixtures = repo / CATALOG.FIXTURE_DIR
    fixtures.mkdir(parents=True)
    (repo / "flake.nix").write_text("{}\n")
    for name in [CATALOG.CONTROL_FIXTURE] + [
        case["fixture"] for case in CATALOG.CASES
    ]:
        (fixtures / name).write_text("# fixture\n")
    return repo


class FixtureWiringTests(unittest.TestCase):
    def test_every_declared_fixture_exists_in_the_repository(self):
        for name in [CATALOG.CONTROL_FIXTURE] + [
            case["fixture"] for case in CATALOG.CASES
        ]:
            with self.subTest(fixture=name):
                self.assertTrue(
                    (FIXTURES / name).is_file(),
                    "missing fixture %s" % name,
                )

    def test_every_diagnostic_uses_the_production_prefix(self):
        for case in CATALOG.CASES:
            with self.subTest(case=case["case"]):
                self.assertTrue(case["diagnostic"].startswith("litellm-catalog: "))

    def test_case_names_match_the_baseline_suite(self):
        baseline = BASELINE.read_text()
        for case in CATALOG.CASES:
            with self.subTest(case=case["case"]):
                self.assertIn("test('%s'" % case["case"].replace("'", "\\'"), baseline)


class NewNegativeDiagnosticTests(unittest.TestCase):
    def test_all_thirteen_negative_fixtures_are_declared(self):
        self.assertEqual(len(CATALOG.CASES), 13)

    def test_each_new_baseline_case_has_its_exact_fixture_and_diagnostic(self):
        cases = {case["case"]: case for case in CATALOG.CASES}
        for name, (fixture, diagnostic) in NEW_NEGATIVES.items():
            with self.subTest(case=name):
                self.assertEqual(cases.get(name, {}).get("fixture"), fixture)
                self.assertEqual(cases.get(name, {}).get("diagnostic"), diagnostic)


class ControlTests(unittest.TestCase):
    def test_valid_control_passes(self):
        CATALOG.validate_control(0, control_stdout(), "")

    def test_control_failure_fails(self):
        with self.assertRaisesRegex(CATALOG.CatalogFailure, "valid control failed"):
            CATALOG.validate_control(1, "", "error: evaluation failed")

    def test_control_unrelated_failure_fails(self):
        with self.assertRaisesRegex(CATALOG.CatalogFailure, "unrelated"):
            CATALOG.validate_control(0, control_stdout(), "error: cannot connect to daemon")

    def test_control_wrong_projection_fails(self):
        payload = json.loads(control_stdout())
        payload[0]["litellm_params"]["order"] = 2
        with self.assertRaisesRegex(CATALOG.CatalogFailure, "projected"):
            CATALOG.validate_control(0, json.dumps(payload), "")

    def test_control_wrong_shape_fails(self):
        with self.assertRaisesRegex(CATALOG.CatalogFailure, "one-entry model list"):
            CATALOG.validate_control(0, json.dumps([]), "")

    def test_control_non_json_fails(self):
        with self.assertRaisesRegex(CATALOG.CatalogFailure, "did not return JSON"):
            CATALOG.validate_control(0, "not json", "")


class CollectionTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="nixtest-catalog-app-test-")
        self.addCleanup(self.temporary.cleanup)
        self.repo = make_repo(self.temporary.name)
        self.nixpkgs = str(pathlib.Path(self.temporary.name) / "nixpkgs")

    def failure(self, case):
        return (1, "", "error: %s\n" % case["diagnostic"])

    def responses(self):
        return [(0, control_stdout(), "")] + [
            self.failure(case) for case in CATALOG.CASES
        ]

    def collect(self, responses):
        with mock.patch.object(CATALOG, "run_nix", side_effect=responses):
            return CATALOG.collect_observations(
                str(self.repo), "nix", self.nixpkgs, 5.0
            )

    def test_emits_one_observation_per_negative_fixture(self):
        observations = self.collect(self.responses())
        self.assertEqual(len(observations), len(CATALOG.CASES))
        for observation, case in zip(observations, CATALOG.CASES):
            with self.subTest(case=case["case"]):
                self.assertEqual(observation["suite"], "root/litellm-catalog")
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
        for index, case in enumerate(CATALOG.CASES):
            with self.subTest(case=case["case"]):
                responses = self.responses()
                responses[index + 1] = (1, "", "error: some other diagnostic\n")
                with self.assertRaisesRegex(CATALOG.CatalogFailure, "required diagnostic"):
                    self.collect(responses)

    def test_unexpected_success_fails(self):
        responses = self.responses()
        responses[1] = (0, control_stdout(), "")
        with self.assertRaisesRegex(CATALOG.CatalogFailure, "unexpectedly succeeded"):
            self.collect(responses)

    def test_unrelated_failure_fails(self):
        responses = self.responses()
        responses[1] = (1, "", "error: cannot connect to daemon\n")
        with self.assertRaisesRegex(CATALOG.CatalogFailure, "unrelated"):
            self.collect(responses)

    def new_negative_indexes(self):
        names = set(NEW_NEGATIVES)
        return [
            index
            for index, case in enumerate(CATALOG.CASES)
            if case["case"] in names
        ]

    def test_each_new_negative_requires_its_exact_diagnostic(self):
        for index in self.new_negative_indexes():
            case = CATALOG.CASES[index]
            with self.subTest(case=case["case"]):
                responses = self.responses()
                responses[index + 1] = (1, "", "error: some other diagnostic\n")
                with self.assertRaisesRegex(CATALOG.CatalogFailure, "required diagnostic"):
                    self.collect(responses)

    def test_each_new_negative_rejects_unexpected_success(self):
        for index in self.new_negative_indexes():
            case = CATALOG.CASES[index]
            with self.subTest(case=case["case"]):
                responses = self.responses()
                responses[index + 1] = (0, control_stdout(), "")
                with self.assertRaisesRegex(
                    CATALOG.CatalogFailure, "unexpectedly succeeded"
                ):
                    self.collect(responses)

    def test_each_new_negative_rejects_unrelated_failure(self):
        for index in self.new_negative_indexes():
            case = CATALOG.CASES[index]
            with self.subTest(case=case["case"]):
                responses = self.responses()
                responses[index + 1] = (1, "", "error: cannot connect to daemon\n")
                with self.assertRaisesRegex(CATALOG.CatalogFailure, "unrelated"):
                    self.collect(responses)

    def test_control_failure_stops_before_negatives(self):
        responses = [(1, "", "error: evaluation failed")] + self.responses()[1:]
        with self.assertRaisesRegex(CATALOG.CatalogFailure, "valid control failed"):
            self.collect(responses)

    def test_missing_control_fixture_fails(self):
        (self.repo / CATALOG.FIXTURE_DIR / CATALOG.CONTROL_FIXTURE).unlink()
        with self.assertRaisesRegex(CATALOG.CatalogFailure, "missing fixture"):
            self.collect(self.responses())

    def test_missing_negative_fixture_fails(self):
        (self.repo / CATALOG.FIXTURE_DIR / CATALOG.CASES[0]["fixture"]).unlink()
        with self.assertRaisesRegex(CATALOG.CatalogFailure, "missing fixture"):
            self.collect(self.responses())


class RunNixTests(unittest.TestCase):
    def test_spawn_error_fails(self):
        with self.assertRaisesRegex(CATALOG.CatalogFailure, "cannot start nix"):
            CATALOG.run_nix("/nonexistent/nix", "true", ".", 5.0)

    def test_timeout_fails(self):
        process = mock.Mock()
        process.wait.side_effect = [subprocess.TimeoutExpired("nix", 1), 0]
        with mock.patch.object(CATALOG.subprocess, "Popen", return_value=process):
            with self.assertRaisesRegex(CATALOG.CatalogFailure, "timed out"):
                CATALOG.run_nix("nix", "true", ".", 1.0)
        process.kill.assert_called_once()

    def test_signal_fails(self):
        process = mock.Mock()
        process.wait.return_value = -9
        with mock.patch.object(CATALOG.subprocess, "Popen", return_value=process):
            with self.assertRaisesRegex(CATALOG.CatalogFailure, "signal 9"):
                CATALOG.run_nix("nix", "true", ".", 5.0)


class OutputTests(unittest.TestCase):
    def observation(self):
        return [
            {
                "suite": "root/litellm-catalog",
                "case": CATALOG.CASES[0]["case"],
                "actual": {
                    "status": 1,
                    "signal": None,
                    "diagnostic": CATALOG.CASES[0]["diagnostic"],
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
        with mock.patch.multiple(CATALOG, **patches):
            return CATALOG.main(
                [
                    "--repo",
                    str(repo),
                    "--nix",
                    "nix",
                    "--nixpkgs",
                    str(pathlib.Path(workdir) / "nixpkgs"),
                    "--output",
                    str(output),
                ]
            )

    def test_main_writes_the_output_file(self):
        with tempfile.TemporaryDirectory(prefix="nixtest-catalog-app-test-") as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            self.assertEqual(self.run_main(output, workdir), 0)
            self.assertEqual(json.loads(output.read_text()), self.observation())

    def test_main_removes_the_output_file_on_failure(self):
        with tempfile.TemporaryDirectory(prefix="nixtest-catalog-app-test-") as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            output.write_text("stale")
            stderr = io.StringIO()
            with redirect_stderr(stderr):
                self.assertEqual(
                    self.run_main(
                        output,
                        workdir,
                        collect_observations=mock.Mock(
                            side_effect=CATALOG.CatalogFailure("declared failure")
                        ),
                    ),
                    1,
                )
            self.assertFalse(output.exists(), "a failed app must not leave output")
            self.assertIn(
                "nixtest-eval-root-litellm-catalog: declared failure",
                stderr.getvalue(),
            )
            self.assertNotIn("Traceback", stderr.getvalue())

    def test_repo_without_flake_fails_without_traceback(self):
        with tempfile.TemporaryDirectory(prefix="nixtest-catalog-app-test-") as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            stderr = io.StringIO()
            with redirect_stderr(stderr):
                code = CATALOG.main(
                    [
                        "--repo",
                        workdir,
                        "--nix",
                        "nix",
                        "--nixpkgs",
                        str(pathlib.Path(workdir) / "nixpkgs"),
                        "--output",
                        str(output),
                    ]
                )
            self.assertEqual(code, 1)
            self.assertIn("not a nix-config checkout", stderr.getvalue())
            self.assertNotIn("Traceback", stderr.getvalue())

    def test_missing_nixpkgs_environment_is_reported_without_traceback(self):
        with tempfile.TemporaryDirectory(prefix="nixtest-catalog-app-test-") as workdir:
            stderr = io.StringIO()
            with mock.patch.dict(os.environ, {}, clear=True):
                with redirect_stderr(stderr):
                    with self.assertRaises(SystemExit):
                        CATALOG.main(["--repo", workdir, "--nix", "nix"])
            self.assertIn(CATALOG.NIXPKGS_ENV, stderr.getvalue())
            self.assertNotIn("Traceback", stderr.getvalue())


    def test_missing_nixpkgs_environment_removes_stale_output(self):
        with tempfile.TemporaryDirectory(prefix="nixtest-catalog-app-test-") as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            output.write_text("stale")
            stderr = io.StringIO()
            with mock.patch.dict(os.environ, {}, clear=True):
                with redirect_stderr(stderr):
                    with self.assertRaises(SystemExit):
                        CATALOG.main(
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
            self.assertIn(CATALOG.NIXPKGS_ENV, stderr.getvalue())
            self.assertNotIn("Traceback", stderr.getvalue())

    def test_invalid_timeout_removes_stale_output(self):
        with tempfile.TemporaryDirectory(prefix="nixtest-catalog-app-test-") as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            output.write_text("stale")
            stderr = io.StringIO()
            with mock.patch.dict(os.environ, {"NIXTEST_TIMEOUT": "soon"}):
                with redirect_stderr(stderr):
                    with self.assertRaises(SystemExit):
                        CATALOG.main(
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
        os.environ.get("NIXTEST_LITELLM_LIVE") == "1",
        "set NIXTEST_LITELLM_LIVE=1 to evaluate the real fixtures",
    )
    def test_live_control_and_negative_fixtures(self):
        nix = shutil.which("nix")
        nixpkgs = os.environ.get(CATALOG.NIXPKGS_ENV)
        if nix is None or not nixpkgs:
            self.skipTest("nix and NIXTEST_LITELLM_NIXPKGS are required")
        observations = CATALOG.collect_observations(
            str(REPO), nix, nixpkgs, 300.0
        )
        self.assertEqual(len(CATALOG.CASES), 13)
        self.assertEqual(
            [observation["case"] for observation in observations],
            [case["case"] for case in CATALOG.CASES],
        )
        for observation, case in zip(observations, CATALOG.CASES):
            with self.subTest(case=case["case"]):
                self.assertEqual(observation["actual"]["status"], 1)
                self.assertEqual(observation["actual"]["diagnostic"], case["diagnostic"])


if __name__ == "__main__":
    unittest.main()
