#!/usr/bin/env python3
"""Conformance cases for the Nixtest observation collector.

The collector is a standard-library-only JSON filter. These cases prove that
only declared `(suite, case)` slots with `actual == null` are filled, that
every invalid mapping fails with the offending suite/case named, and that the
adapter's optional `observations` wiring reaches the collector and the pinned
comparison CLI.
"""

import copy
import importlib.util
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stderr
from io import StringIO
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parents[2]

OBSERVER = pathlib.Path(
    os.environ.get(
        "NIXTEST_OBSERVE_PY",
        REPO / "flakes" / "nixtest-support" / "lib" / "nixtest-observe.py",
    )
)
FIXTURES = pathlib.Path(
    os.environ.get("NIXTEST_OBSERVE_FIXTURES", HERE / "fixtures" / "observe")
)


def load_observer():
    spec = importlib.util.spec_from_file_location("nixtest_observe", str(OBSERVER))
    if spec is None or spec.loader is None:
        raise RuntimeError("cannot load observation collector from %s" % OBSERVER)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


OBSERVE = load_observer()


def sample_manifest():
    return [
        {
            "name": "Observer Suite",
            "tests": [
                {
                    "name": "slot case",
                    "type": "unit",
                    "expected": {"answer": 42},
                    "actual": None,
                    "pos": "fixtures/slot.nix:1",
                },
                {
                    "name": "untouched case",
                    "type": "unit",
                    "expected": {"kept": [1, 2, 3]},
                    "actual": {"kept": [1, 2, 3]},
                    "description": "left alone",
                },
                {
                    "name": "assertions case",
                    "type": "assertions",
                    "assertions": {"passed": {"ok": True, "message": ""}},
                },
            ],
        },
        {
            "name": "Second Suite",
            "tests": [
                {
                    "name": "other slot",
                    "type": "unit",
                    "expected": "value from the evaluator",
                    "actual": None,
                }
            ],
        },
    ]


def run_cli(manifest, observations):
    with tempfile.TemporaryDirectory(prefix="nixtest-observe-test-") as workdir:
        workdir = pathlib.Path(workdir)
        manifest_path = workdir / "manifest.json"
        observations_path = workdir / "observations.json"
        output_path = workdir / "observed.json"
        manifest_path.write_text(
            manifest if isinstance(manifest, str) else json.dumps(manifest)
        )
        observations_path.write_text(
            observations if isinstance(observations, str) else json.dumps(observations)
        )
        result = subprocess.run(
            [
                sys.executable,
                str(OBSERVER),
                "--manifest",
                str(manifest_path),
                "--observations",
                str(observations_path),
                "--output",
                str(output_path),
            ],
            capture_output=True,
            text=True,
        )
        output = output_path.read_text() if output_path.exists() else None
        return result, output


class CollectorTests(unittest.TestCase):
    def assert_rejected(self, result, output, *needles):
        self.assertNotEqual(
            result.returncode,
            0,
            "expected the collector to reject the input\nstdout:\n%s\nstderr:\n%s"
            % (result.stdout, result.stderr),
        )
        self.assertNotIn("Traceback", result.stderr)
        for needle in needles:
            self.assertIn(
                needle,
                result.stderr,
                "expected %r in collector diagnostic\nstderr:\n%s"
                % (needle, result.stderr),
            )
        self.assertIsNone(output, "a rejected observation set must not write output")

    def test_valid_observations_fill_only_declared_slots(self):
        manifest = sample_manifest()
        observations = [
            {"suite": "Observer Suite", "case": "slot case", "actual": {"answer": 42}},
            {"suite": "Second Suite", "case": "other slot", "actual": "value from the evaluator"},
        ]
        result, output = run_cli(manifest, observations)
        self.assertEqual(result.returncode, 0, result.stderr)
        assert output is not None, "the collector did not write an output manifest"
        observed = json.loads(output)
        expected = sample_manifest()
        expected[0]["tests"][0]["actual"] = {"answer": 42}
        expected[1]["tests"][0]["actual"] = "value from the evaluator"
        self.assertEqual(observed, expected)
        self.assertEqual(len(observed), len(manifest))
        self.assertEqual(len(observed[0]["tests"]), 3)

    def test_collect_does_not_mutate_the_input_manifest(self):
        manifest = sample_manifest()
        before = copy.deepcopy(manifest)
        observed = OBSERVE.collect(
            manifest,
            [
                {"suite": "Observer Suite", "case": "slot case", "actual": 7},
                {"suite": "Second Suite", "case": "other slot", "actual": None},
            ],
        )
        self.assertEqual(manifest, before)
        self.assertEqual(observed[0]["tests"][0]["actual"], 7)
        self.assertIsNone(observed[1]["tests"][0]["actual"])

    def test_missing_observation_fails(self):
        observations = [
            {"suite": "Observer Suite", "case": "slot case", "actual": {"answer": 42}}
        ]
        result, output = run_cli(sample_manifest(), observations)
        self.assert_rejected(result, output, "Second Suite", "other slot", "missing observation")

    def test_missing_observation_fails_when_expected_value_is_null(self):
        manifest = [
            {
                "name": "Null Suite",
                "tests": [
                    {
                        "name": "null expected",
                        "type": "unit",
                        "expected": None,
                        "actual": None,
                    }
                ],
            }
        ]
        result, output = run_cli(manifest, [])
        self.assert_rejected(
            result, output, "Null Suite", "null expected", "missing observation"
        )

    def test_extra_observation_for_unknown_case_fails(self):
        observations = [
            {"suite": "Observer Suite", "case": "slot case", "actual": {"answer": 42}},
            {"suite": "Second Suite", "case": "other slot", "actual": "value from the evaluator"},
            {"suite": "Observer Suite", "case": "not declared", "actual": None},
        ]
        result, output = run_cli(sample_manifest(), observations)
        self.assert_rejected(
            result, output, "Observer Suite", "not declared", "unknown case"
        )

    def test_extra_observation_for_unknown_suite_fails(self):
        observations = [
            {"suite": "Observer Suite", "case": "slot case", "actual": {"answer": 42}},
            {"suite": "Second Suite", "case": "other slot", "actual": "value from the evaluator"},
            {"suite": "Missing Suite", "case": "slot case", "actual": 1},
        ]
        result, output = run_cli(sample_manifest(), observations)
        self.assert_rejected(
            result, output, "Missing Suite", "slot case", "unknown suite"
        )

    def test_extra_null_observation_for_non_slot_case_fails(self):
        observations = [
            {"suite": "Observer Suite", "case": "slot case", "actual": {"answer": 42}},
            {"suite": "Second Suite", "case": "other slot", "actual": "value from the evaluator"},
            {"suite": "Observer Suite", "case": "untouched case", "actual": None},
        ]
        result, output = run_cli(sample_manifest(), observations)
        self.assert_rejected(
            result, output, "Observer Suite", "untouched case", "null actual placeholder"
        )

    def test_duplicate_observation_fails(self):
        duplicate = {
            "suite": "Observer Suite",
            "case": "slot case",
            "actual": {"answer": 42},
        }
        observations = [
            duplicate,
            dict(duplicate),
            {"suite": "Second Suite", "case": "other slot", "actual": "value from the evaluator"},
        ]
        result, output = run_cli(sample_manifest(), observations)
        self.assert_rejected(
            result, output, "duplicate observation", "Observer Suite", "slot case"
        )

    def test_observation_for_non_null_actual_fails(self):
        observations = [
            {"suite": "Observer Suite", "case": "slot case", "actual": {"answer": 42}},
            {"suite": "Second Suite", "case": "other slot", "actual": "value from the evaluator"},
            {"suite": "Observer Suite", "case": "assertions case", "actual": None},
        ]
        result, output = run_cli(sample_manifest(), observations)
        self.assert_rejected(
            result, output, "Observer Suite", "assertions case", "null actual placeholder"
        )

    def test_assertions_case_with_null_actual_is_not_a_slot(self):
        manifest = [
            {
                "name": "Assertions Suite",
                "tests": [
                    {
                        "name": "null actual assertion",
                        "type": "assertions",
                        "assertions": {"passed": {"ok": True, "message": ""}},
                        "actual": None,
                    }
                ],
            }
        ]
        result, output = run_cli(manifest, [])
        self.assertEqual(result.returncode, 0, result.stderr)
        assert output is not None, "the collector did not write an output manifest"
        observed = json.loads(output)
        self.assertIsNone(observed[0]["tests"][0]["actual"])

        result, output = run_cli(
            manifest,
            [
                {
                    "suite": "Assertions Suite",
                    "case": "null actual assertion",
                    "actual": True,
                }
            ],
        )
        self.assert_rejected(
            result, output, "Assertions Suite", "null actual assertion", "unit"
        )

    def test_non_standard_json_constants_are_rejected(self):
        for constant in ("NaN", "Infinity", "-Infinity"):
            with self.subTest(constant=constant):
                observations = (
                    '[{"suite": "Observer Suite", "case": "slot case", '
                    '"actual": %s}]' % constant
                )
                result, output = run_cli(sample_manifest(), observations)
                self.assert_rejected(
                    result, output, "non-standard JSON constant", constant
                )
        manifest = (
            '[{"name": "S", "tests": [{"name": "C", "type": "unit", '
            '"expected": NaN, "actual": null}]}]'
        )
        result, output = run_cli(manifest, [])
        self.assert_rejected(result, output, "non-standard JSON constant", "NaN")

    def test_lone_surrogate_observation_is_written_without_traceback(self):
        manifest = [
            {
                "name": "Surrogate Suite",
                "tests": [
                    {
                        "name": "surrogate value",
                        "type": "unit",
                        "expected": "placeholder",
                        "actual": None,
                    }
                ],
            }
        ]
        surrogate = "lone \ud800 surrogate"
        result, output = run_cli(
            manifest,
            [
                {
                    "suite": "Surrogate Suite",
                    "case": "surrogate value",
                    "actual": surrogate,
                }
            ],
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("Traceback", result.stderr)
        assert output is not None, "the collector did not write an output manifest"
        observed = json.loads(output)
        self.assertEqual(observed[0]["tests"][0]["actual"], surrogate)
        self.assertIn("\\ud800", output)

    def test_null_observation_value_fills_a_declared_slot(self):
        manifest = [
            {
                "name": "Null Suite",
                "tests": [
                    {
                        "name": "declared slot",
                        "type": "unit",
                        "expected": {"status": "ok"},
                        "actual": None,
                    }
                ],
            }
        ]
        result, output = run_cli(
            manifest,
            [{"suite": "Null Suite", "case": "declared slot", "actual": None}],
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        assert output is not None, "the collector did not write an output manifest"
        observed = json.loads(output)
        self.assertIsNone(observed[0]["tests"][0]["actual"])
        self.assertEqual(observed[0]["tests"][0]["expected"], {"status": "ok"})

    def test_success_with_warning_observation_is_preserved_verbatim(self):
        warning = {
            "status": "success",
            "warnings": [
                {
                    "code": "missing-builder-pin",
                    "message": "using the default builder",
                    "streams": {"stderr": "warning: no pin\n"},
                }
            ],
            "result": {"pinned": False, "value": [1, {"nested": None}]},
        }
        manifest = [
            {
                "name": "Warning Suite",
                "tests": [
                    {
                        "name": "warns but succeeds",
                        "type": "unit",
                        "expected": warning,
                        "actual": None,
                    }
                ],
            }
        ]
        result, output = run_cli(
            manifest,
            [{"suite": "Warning Suite", "case": "warns but succeeds", "actual": warning}],
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        assert output is not None, "the collector did not write an output manifest"
        observed = json.loads(output)
        self.assertEqual(observed[0]["tests"][0]["actual"], warning)

    def test_write_failure_removes_partial_output_and_reports_cleanly(self):
        with tempfile.TemporaryDirectory(prefix="nixtest-observe-test-") as workdir:
            workdir = pathlib.Path(workdir)
            manifest_path = workdir / "manifest.json"
            observations_path = workdir / "observations.json"
            output_path = workdir / "observed.json"
            manifest_path.write_text(json.dumps(sample_manifest()))
            observations_path.write_text(
                json.dumps(
                    [
                        {"suite": "Observer Suite", "case": "slot case", "actual": 1},
                        {
                            "suite": "Second Suite",
                            "case": "other slot",
                            "actual": 2,
                        },
                    ]
                )
            )
            stderr = StringIO()
            with mock.patch.object(
                OBSERVE.json,
                "dump",
                side_effect=UnicodeEncodeError("utf-8", "", 0, 1, "surrogate"),
            ):
                with redirect_stderr(stderr):
                    code = OBSERVE.main(
                        [
                            "--manifest",
                            str(manifest_path),
                            "--observations",
                            str(observations_path),
                            "--output",
                            str(output_path),
                        ]
                    )
            self.assertEqual(code, 1)
            self.assertFalse(
                output_path.exists(),
                "a failed write must not leave a partial output manifest",
            )
            diagnostic = stderr.getvalue()
            self.assertIn("nixtest-observe: cannot write output", diagnostic)
            self.assertNotIn("Traceback", diagnostic)

    def test_unwritable_output_is_rejected_cleanly(self):
        with tempfile.TemporaryDirectory(prefix="nixtest-observe-test-") as workdir:
            workdir = pathlib.Path(workdir)
            manifest_path = workdir / "manifest.json"
            observations_path = workdir / "observations.json"
            output_path = workdir / "output-directory"
            output_path.mkdir()
            manifest_path.write_text(json.dumps(sample_manifest()))
            observations_path.write_text(
                json.dumps(
                    [
                        {"suite": "Observer Suite", "case": "slot case", "actual": 1},
                        {
                            "suite": "Second Suite",
                            "case": "other slot",
                            "actual": 2,
                        },
                    ]
                )
            )
            result = subprocess.run(
                [
                    sys.executable,
                    str(OBSERVER),
                    "--manifest",
                    str(manifest_path),
                    "--observations",
                    str(observations_path),
                    "--output",
                    str(output_path),
                ],
                capture_output=True,
                text=True,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("nixtest-observe: cannot write output", result.stderr)
            self.assertNotIn("Traceback", result.stderr)

    def test_malformed_observations_are_rejected(self):
        cases = [
            ("{not json", "not valid JSON"),
            ("{}", "must be a JSON list"),
            ("[1]", "not a JSON object"),
            ('[{"suite": "Observer Suite", "case": "slot case"}]', "missing the actual value"),
            ('[{"suite": "", "case": "slot case", "actual": 1}]', "suite"),
            ('[{"suite": "Observer Suite", "case": "", "actual": 1}]', "case"),
            ('[{"suite": 1, "case": "slot case", "actual": 1}]', "suite"),
            (
                '[{"suite": "Observer Suite", "case": "slot case", "actual": 1, "extra": true}]',
                "unexpected field",
            ),
        ]
        for text, needle in cases:
            with self.subTest(observations=text):
                result, output = run_cli(sample_manifest(), text)
                self.assert_rejected(result, output, needle)

    def test_malformed_manifest_is_rejected(self):
        cases = [
            ("{not json", "not valid JSON"),
            ("{}", "manifest must be a JSON list"),
            ("[1]", "not a JSON object"),
            ('[{"tests": []}]', "suite"),
            ('[{"name": "S"}]', "tests list"),
            ('[{"name": "S", "tests": [1]}]', "not a JSON object"),
            ('[{"name": "S", "tests": [{"type": "unit"}]}]', "case"),
            ('[{"name": "S", "tests": []}, {"name": "S", "tests": []}]', "duplicate suite"),
            (
                '[{"name": "S", "tests": [{"name": "C", "actual": null}, {"name": "C", "actual": null}]}]',
                "duplicate case",
            ),
        ]
        for text, needle in cases:
            with self.subTest(manifest=text):
                result, output = run_cli(text, [])
                self.assert_rejected(result, output, needle)

    def test_fixture_files_are_rejected_cleanly(self):
        for name, needle in (
            ("malformed.json", "not valid JSON"),
            ("not-a-list.json", "must be a JSON list"),
        ):
            with self.subTest(fixture=name):
                result, output = run_cli(
                    sample_manifest(), (FIXTURES / name).read_text()
                )
                self.assert_rejected(result, output, needle)


class AdapterIntegrationTests(unittest.TestCase):
    def adapter_output(self, name):
        value = os.environ.get(name)
        if not value:
            self.skipTest("adapter integration check did not provide %s" % name)
        return pathlib.Path(value)

    def test_literal_observations_drive_the_collector_and_runner(self):
        output = self.adapter_output("NIXTEST_OBSERVE_ADAPTER_LITERAL")
        self.assertTrue(output.exists(), "the observed contract check did not build")

    def test_store_path_observations_drive_the_collector_and_runner(self):
        output = self.adapter_output("NIXTEST_OBSERVE_ADAPTER_PATH")
        self.assertTrue(output.exists(), "the observed contract check did not build")

    def test_raw_path_observations_drive_the_collector_and_runner(self):
        output = self.adapter_output("NIXTEST_OBSERVE_ADAPTER_RAW_PATH")
        self.assertTrue(
            output.exists(), "the raw-path observed contract check did not build"
        )

    def test_derivation_observations_drive_the_collector_and_runner(self):
        output = self.adapter_output("NIXTEST_OBSERVE_ADAPTER_DERIVATION")
        self.assertTrue(
            output.exists(), "the derivation observed contract check did not build"
        )

    def test_missing_observation_fails_the_contract_check(self):
        output = self.adapter_output("NIXTEST_OBSERVE_ADAPTER_MISSING")
        log = (output / "testBuildFailure.log").read_text()
        exit_code = int((output / "testBuildFailure.exit").read_text().strip())
        self.assertNotEqual(exit_code, 0)
        self.assertIn("missing observation", log)
        self.assertIn("Observer Suite", log)
        self.assertIn("filled by observation", log)
        self.assertNotIn("Traceback", log)

    def test_extra_observation_fails_the_contract_check(self):
        output = self.adapter_output("NIXTEST_OBSERVE_ADAPTER_EXTRA")
        log = (output / "testBuildFailure.log").read_text()
        exit_code = int((output / "testBuildFailure.exit").read_text().strip())
        self.assertNotEqual(exit_code, 0)
        self.assertIn("unknown case", log)
        self.assertIn("undeclared case", log)
        self.assertNotIn("Traceback", log)


if __name__ == "__main__":
    unittest.main()
