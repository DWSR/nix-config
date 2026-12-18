#!/usr/bin/env python3
"""Unit cases for the root registration companion app.

The conformance check cannot run the companion's nested evaluator inside its
sandbox, so these cases exercise the app's declared-observation boundary with
synthetic evaluator streams: status normalization, required/forbidden text,
unrelated failures, unexpected success, spawn errors, timeouts, signals, and
`--output` cleanup. A normal-store validation run separately exercises the app
against the locked fixtures; these cases tie its emitted observation to the
declared registry expectation.
"""

import importlib.util
import io
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stderr
from unittest import mock

REJECTION = "nixtest root registration diagnostic: the unrelated host contract was rejected"
DECLARED = {
    "suite": "root/registration",
    "case": "root registration evaluator probe reports the fixed rejection diagnostic",
    "actual": {
        "status": 1,
        "signal": None,
        "diagnostic": REJECTION,
    },
}
if os.environ.get("NIXTEST_ROOT_REGISTRATION_OBSERVATION"):
    DECLARED = json.loads(os.environ["NIXTEST_ROOT_REGISTRATION_OBSERVATION"])
    REJECTION = DECLARED["actual"]["diagnostic"]
APP = pathlib.Path(
    os.environ.get("NIXTEST_ROOT_PROBE_APP")
    or pathlib.Path(__file__).resolve().parents[3] / "checks" / "lib" / "nixtest-root-probe.py"
)
FIXTURES = pathlib.Path(
    os.environ.get("NIXTEST_ROOT_FIXTURES")
    or pathlib.Path(__file__).resolve().parent / "fixtures"
)
HARNESS_DIR = pathlib.Path(
    os.environ.get(
        "NIXTEST_HARNESS_DIR",
        pathlib.Path(__file__).resolve().parents[3]
        / "flakes"
        / "nixtest-support"
        / "lib",
    )
)
if str(HARNESS_DIR) not in sys.path:
    sys.path.insert(0, str(HARNESS_DIR))


def load_probe():
    spec = importlib.util.spec_from_file_location("nixtest_root_probe", str(APP))
    if spec is None or spec.loader is None:
        raise RuntimeError("cannot load root probe app from %s" % APP)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


PROBE = load_probe()


def metadata(**overrides):
    values = {
        "suite": DECLARED["suite"],
        "case": DECLARED["case"],
        "fixture": str(FIXTURES / "diagnostic.nix"),
        "control": str(FIXTURES / "control.nix"),
        "expected_control": {},
        "required": [REJECTION],
        "forbidden": ["switch-to-configuration"],
        "nix_bin": "nix",
    }
    values.update(overrides)
    return values


def rejection_stderr(message=REJECTION):
    return (
        "error:\n"
        "       … while calling the 'throw' builtin\n"
        "         at «string»:1:1:\n"
        '            1| throw "%s"\n'
        "             | ^\n"
        "\n"
        "       error: %s\n" % (message, message)
    )


class RejectionTests(unittest.TestCase):
    def test_normalizes_the_error_line_not_the_source_echo(self):
        self.assertEqual(PROBE.validate_rejection(metadata(), rejection_stderr()), REJECTION)

    def test_missing_required_fragment_fails(self):
        with self.assertRaisesRegex(PROBE.ProbeFailure, "missing required diagnostic"):
            PROBE.validate_rejection(metadata(), "error: evaluator exploded\n")

    def test_forbidden_diagnostic_fails(self):
        stderr = rejection_stderr() + "sudo switch-to-configuration darwin\n"
        with self.assertRaisesRegex(PROBE.ProbeFailure, "forbidden activation diagnostic"):
            PROBE.validate_rejection(metadata(), stderr)

    def test_unrelated_evaluator_failure_fails(self):
        stderr = rejection_stderr() + "error: cannot connect to daemon\n"
        with self.assertRaisesRegex(PROBE.ProbeFailure, "unrelated evaluator failure"):
            PROBE.validate_rejection(metadata(), stderr)


class CollectionTests(unittest.TestCase):
    def test_expected_rejection_emits_the_declared_observation(self):
        control = json.dumps({"owner": "root"})
        with mock.patch.object(
            PROBE,
            "run_nix",
            side_effect=[
                (0, control, ""),
                (1, "", rejection_stderr()),
            ],
        ):
            observations = PROBE.collect_observations(
                metadata(expected_control={"owner": "root"}), 5.0, False
            )
        self.assertEqual(observations, [DECLARED])

    def test_unexpected_success_fails(self):
        with mock.patch.object(
            PROBE,
            "run_nix",
            side_effect=[
                (0, "{}", ""),
                (0, "", ""),
            ],
        ):
            with self.assertRaisesRegex(PROBE.ProbeFailure, "evaluated successfully"):
                PROBE.collect_observations(metadata(), 5.0, False)

    def test_control_failure_fails_before_the_probe(self):
        with mock.patch.object(PROBE, "run_nix", return_value=(1, "", "error: control")):
            with self.assertRaisesRegex(PROBE.ProbeFailure, "control fixture failed"):
                PROBE.collect_observations(metadata(), 5.0, False)

    def test_control_identity_mismatch_fails(self):
        with mock.patch.object(PROBE, "run_nix", return_value=(0, "{}", "")):
            with self.assertRaisesRegex(PROBE.ProbeFailure, "control fixture identity"):
                PROBE.collect_observations(metadata(expected_control={"owner": "root"}), 5.0, False)

    def test_missing_fixture_fails(self):
        with self.assertRaisesRegex(PROBE.ProbeFailure, "missing locked fixture"):
            PROBE.collect_observations(metadata(fixture="/nonexistent"), 5.0, False)

    def test_spawn_error_fails(self):
        with self.assertRaisesRegex(PROBE.ProbeFailure, "cannot start nix"):
            PROBE.run_nix("/nonexistent/nix", "true", os.environ.copy(), ".", 5.0, False)

    def test_timeout_fails(self):
        process = mock.Mock()
        process.wait.side_effect = [subprocess.TimeoutExpired("nix", 1), 0]
        with mock.patch.object(PROBE.subprocess, "Popen", return_value=process):
            with self.assertRaisesRegex(PROBE.ProbeFailure, "timed out"):
                PROBE.run_nix("nix", "true", os.environ.copy(), ".", 1.0, False)
        process.kill.assert_called_once()

    def test_signal_fails(self):
        process = mock.Mock()
        process.wait.return_value = -9
        with mock.patch.object(PROBE.subprocess, "Popen", return_value=process):
            with self.assertRaisesRegex(PROBE.ProbeFailure, "signal 9"):
                PROBE.run_nix("nix", "true", os.environ.copy(), ".", 5.0, False)


class OutputTests(unittest.TestCase):
    def test_main_writes_the_output_file(self):
        observation = DECLARED
        with tempfile.TemporaryDirectory(prefix="nixtest-root-probe-test-") as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            with mock.patch.object(PROBE, "load_metadata", return_value=metadata()):
                with mock.patch.object(
                    PROBE, "collect_observations", return_value=[observation]
                ):
                    self.assertEqual(PROBE.main(["--output", str(output)]), 0)
            self.assertEqual(json.loads(output.read_text()), [observation])

    def test_main_removes_the_output_file_on_failure(self):
        with tempfile.TemporaryDirectory(prefix="nixtest-root-probe-test-") as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            output.write_text("stale")
            stderr = io.StringIO()
            with mock.patch.object(PROBE, "load_metadata", return_value=metadata()):
                with mock.patch.object(
                    PROBE,
                    "collect_observations",
                    side_effect=PROBE.ProbeFailure("declared failure"),
                ):
                    with redirect_stderr(stderr):
                        self.assertEqual(PROBE.main(["--output", str(output)]), 1)
            self.assertFalse(output.exists(), "a failed probe must not leave output")
            self.assertIn("nixtest-eval-root-registration: declared failure", stderr.getvalue())
            self.assertNotIn("Traceback", stderr.getvalue())


if __name__ == "__main__":
    unittest.main()
