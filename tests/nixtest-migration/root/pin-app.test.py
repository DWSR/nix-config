#!/usr/bin/env python3
"""Unit cases for the Linux builder host-key pin companion app.

The conformance check cannot evaluate the actual personal host inside its
sandbox, so these cases exercise the app's fixed-fixture boundary with
synthetic evaluator streams: the committed-pin control, the successful
missing-pin warning and fail-closed record, the malformed-pin diagnostic,
unrelated failures, unexpected success, wrong output shape, spawn errors,
timeouts, signals, and `--output` cleanup. The separate live app run evaluates
the real personal configuration with normal store access.
"""

import base64
import importlib.util
import io
import json
import os
import pathlib
import subprocess
import tempfile
import unittest
from contextlib import redirect_stderr
from unittest import mock

APP = pathlib.Path(
    os.environ.get("NIXTEST_ROOT_PIN_APP")
    or pathlib.Path(__file__).resolve().parents[3] / "checks" / "lib" / "nixtest-root-pin.py"
)

VALID_KEY = (
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f "
    "linux-builder\n"
)
MALFORMED_KEY = "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABgQ linux-builder\n"
DARWIN_RECORD = (
    "ssh-ng://nix-builder@mac-builder.tuxedo-musical.ts.net aarch64-darwin "
    "/run/secrets/mac-builder-ssh-private-key 8 1 - - "
    "c3NoLWVkMjU1MTkgQUFBQUMzTnphQzFsWkRJMU5URTVBQUFBSU1XOEpoU2lLaXA3aVlHc3AyY08zVTBJTmNYeTliZkNRU0lPVEdvejRPcUkK"
)


def load_app():
    spec = importlib.util.spec_from_file_location("nixtest_root_pin", str(APP))
    if spec is None or spec.loader is None:
        raise RuntimeError("cannot load pin app from %s" % APP)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


PIN = load_app()


def fixture_base64(text):
    return base64.b64encode(text.encode("utf-8")).decode("ascii")


def control_stdout():
    pinned = "%s %s" % (PIN.LINUX_RECORD_BASE, fixture_base64(VALID_KEY))
    return json.dumps({"buildersText": "%s\n%s\n" % (DARWIN_RECORD, pinned)})


def missing_stdout():
    return json.dumps({"buildersText": "%s\n%s\n" % (DARWIN_RECORD, PIN.LINUX_RECORD_BASE)})


def make_repo(workdir):
    repo = pathlib.Path(workdir) / "repo"
    (repo / "tests/linux-nix-remote-builder/fixtures").mkdir(parents=True)
    (repo / PIN.VALID_PIN).write_text(VALID_KEY)
    (repo / "tests/nixtest-migration/root/fixtures/linux-builder").mkdir(
        parents=True, exist_ok=True
    )
    (repo / PIN.MALFORMED_PIN).write_text(MALFORMED_KEY)
    (repo / "flake.nix").write_text("{}\n")
    return repo


class ParseTests(unittest.TestCase):
    def test_control_records_have_the_expected_shape(self):
        records = PIN.parse_builders(control_stdout())
        self.assertEqual(len(records), 2)
        self.assertIn(" aarch64-darwin ", records[0])
        self.assertEqual(records[1], "%s %s" % (PIN.LINUX_RECORD_BASE, fixture_base64(VALID_KEY)))

    def test_non_json_output_fails(self):
        with self.assertRaisesRegex(PIN.PinFailure, "did not return JSON"):
            PIN.parse_builders("not json")

    def test_missing_builders_text_fails(self):
        with self.assertRaisesRegex(PIN.PinFailure, "buildersText"):
            PIN.parse_builders(json.dumps({"other": True}))

    def test_wrong_record_count_fails(self):
        with self.assertRaisesRegex(PIN.PinFailure, "exactly two machine records"):
            PIN.parse_builders(json.dumps({"buildersText": "%s\n" % DARWIN_RECORD}))

    def test_wrong_first_record_fails(self):
        with self.assertRaisesRegex(PIN.PinFailure, "Darwin record"):
            PIN.parse_builders(
                json.dumps(
                    {"buildersText": "ssh-ng://other aarch64-linux 4 1 - -\n%s\n" % PIN.LINUX_RECORD_BASE}
                )
            )


class ControlTests(unittest.TestCase):
    def expected_record(self):
        return "%s %s" % (PIN.LINUX_RECORD_BASE, fixture_base64(VALID_KEY))

    def test_committed_pin_is_clean_and_pinned(self):
        self.assertEqual(
            PIN.validate_control(control_stdout(), "", self.expected_record()),
            self.expected_record(),
        )

    def test_missing_warning_on_the_control_fails(self):
        stderr = "warning: %s/tmp/pin.pub\n" % PIN.WARNING_PREFIX
        with self.assertRaisesRegex(PIN.PinFailure, "unexpectedly warned"):
            PIN.validate_control(control_stdout(), stderr, self.expected_record())

    def test_wrong_pinned_record_fails(self):
        with self.assertRaisesRegex(PIN.PinFailure, "pinned Linux record"):
            PIN.validate_control(control_stdout(), "", "not-the-record")


class CollectionTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="nixtest-pin-app-test-")
        self.addCleanup(self.temporary.cleanup)
        self.repo = make_repo(self.temporary.name)
        self.missing_pin = str(self.repo / PIN.MISSING_PIN)
        self.malformed_pin = str(self.repo / PIN.MALFORMED_PIN)

    def malformed_stderr(self):
        return "error: %s\n" % PIN.malformed_diagnostic(self.malformed_pin)

    def successful_responses(self):
        return [
            (0, control_stdout(), ""),
            (0, missing_stdout(), "warning: %s\n" % PIN.missing_warning(self.missing_pin)),
            (1, "", self.malformed_stderr()),
        ]

    def collect(self, responses):
        with mock.patch.object(PIN, "run_nix", side_effect=responses):
            return PIN.collect_observations(str(self.repo), "nix", 5.0)

    def test_emits_the_missing_and_malformed_observations(self):
        observations = self.collect(self.successful_responses())
        self.assertEqual(len(observations), 2)
        missing, malformed = observations
        self.assertEqual(missing["suite"], "root/linux-builder")
        self.assertEqual(missing["case"], PIN.MISSING_CASE)
        self.assertEqual(
            missing["actual"],
            {
                "status": 0,
                "warning": True,
                "linuxRecord": PIN.LINUX_RECORD_BASE,
            },
        )
        self.assertEqual(malformed["suite"], "root/linux-builder")
        self.assertEqual(malformed["case"], PIN.MALFORMED_CASE)
        self.assertEqual(
            malformed["actual"],
            {
                "status": 1,
                "signal": None,
                "diagnostic": PIN.malformed_diagnostic(self.malformed_pin),
            },
        )

    def test_control_failure_fails(self):
        responses = [
            (1, "", "error: evaluation failed"),
            (0, missing_stdout(), "warning: %s\n" % PIN.missing_warning(self.missing_pin)),
            (1, "", self.malformed_stderr()),
        ]
        with self.assertRaisesRegex(PIN.PinFailure, "committed fixture pin failed"):
            self.collect(responses)

    def test_control_unrelated_failure_fails(self):
        responses = [
            (1, "", "error: cannot connect to daemon"),
            (0, missing_stdout(), "warning: %s\n" % PIN.missing_warning(self.missing_pin)),
            (1, "", self.malformed_stderr()),
        ]
        with self.assertRaisesRegex(PIN.PinFailure, "unrelated"):
            self.collect(responses)

    def test_missing_pin_requires_the_warning(self):
        responses = [
            (0, control_stdout(), ""),
            (0, missing_stdout(), ""),
            (1, "", self.malformed_stderr()),
        ]
        with self.assertRaisesRegex(PIN.PinFailure, "missing-pin warning"):
            self.collect(responses)

    def test_missing_pin_nonzero_status_fails(self):
        responses = [
            (0, control_stdout(), ""),
            (1, "", "error: evaluation failed"),
            (1, "", self.malformed_stderr()),
        ]
        with self.assertRaisesRegex(PIN.PinFailure, "missing-pin evaluation failed"):
            self.collect(responses)

    def test_missing_pin_wrong_record_fails_closed(self):
        pinned = "%s %s" % (PIN.LINUX_RECORD_BASE, fixture_base64(VALID_KEY))
        unpinned = json.dumps({"buildersText": "%s\n%s\n" % (DARWIN_RECORD, pinned)})
        responses = [
            (0, control_stdout(), ""),
            (0, unpinned, "warning: %s\n" % PIN.missing_warning(self.missing_pin)),
            (1, "", self.malformed_stderr()),
        ]
        with self.assertRaisesRegex(PIN.PinFailure, "fails closed"):
            self.collect(responses)

    def test_missing_pin_wrong_output_shape_fails(self):
        responses = [
            (0, control_stdout(), ""),
            (0, json.dumps({"other": True}), "warning: %s\n" % PIN.missing_warning(self.missing_pin)),
            (1, "", self.malformed_stderr()),
        ]
        with self.assertRaisesRegex(PIN.PinFailure, "buildersText"):
            self.collect(responses)

    def test_missing_pin_fixture_must_not_exist(self):
        (self.repo / PIN.MISSING_PIN).write_text(VALID_KEY)
        with self.assertRaisesRegex(PIN.PinFailure, "must not exist"):
            self.collect(self.successful_responses())

    def test_missing_committed_fixture_fails(self):
        (self.repo / PIN.VALID_PIN).unlink()
        with self.assertRaisesRegex(PIN.PinFailure, "missing committed fixture pin"):
            self.collect(self.successful_responses())

    def test_missing_malformed_fixture_fails(self):
        (self.repo / PIN.MALFORMED_PIN).unlink()
        with self.assertRaisesRegex(PIN.PinFailure, "missing malformed fixture pin"):
            self.collect(self.successful_responses())

    def test_malformed_pin_unexpected_success_fails(self):
        responses = [
            (0, control_stdout(), ""),
            (0, missing_stdout(), "warning: %s\n" % PIN.missing_warning(self.missing_pin)),
            (0, control_stdout(), ""),
        ]
        with self.assertRaisesRegex(PIN.PinFailure, "succeeded"):
            self.collect(responses)

    def test_malformed_pin_requires_the_diagnostic(self):
        responses = [
            (0, control_stdout(), ""),
            (0, missing_stdout(), "warning: %s\n" % PIN.missing_warning(self.missing_pin)),
            (1, "", "error: evaluation failed"),
        ]
        with self.assertRaisesRegex(PIN.PinFailure, "malformed-pin diagnostic"):
            self.collect(responses)

    def test_malformed_pin_wrong_path_fails(self):
        responses = [
            (0, control_stdout(), ""),
            (0, missing_stdout(), "warning: %s\n" % PIN.missing_warning(self.missing_pin)),
            (1, "", "error: %s/other.pub\n" % PIN.DIAGNOSTIC_PREFIX),
        ]
        with self.assertRaisesRegex(PIN.PinFailure, "malformed-pin diagnostic"):
            self.collect(responses)

    def test_malformed_pin_unrelated_failure_fails(self):
        responses = [
            (0, control_stdout(), ""),
            (0, missing_stdout(), "warning: %s\n" % PIN.missing_warning(self.missing_pin)),
            (1, "", "error: cannot connect to daemon"),
        ]
        with self.assertRaisesRegex(PIN.PinFailure, "unrelated"):
            self.collect(responses)


class RunNixTests(unittest.TestCase):
    def test_spawn_error_fails(self):
        with self.assertRaisesRegex(PIN.PinFailure, "cannot start nix"):
            PIN.run_nix("/nonexistent/nix", "true", ".", 5.0)

    def test_timeout_fails(self):
        process = mock.Mock()
        process.wait.side_effect = [subprocess.TimeoutExpired("nix", 1), 0]
        with mock.patch.object(PIN.subprocess, "Popen", return_value=process):
            with self.assertRaisesRegex(PIN.PinFailure, "timed out"):
                PIN.run_nix("nix", "true", ".", 1.0)
        process.kill.assert_called_once()

    def test_signal_fails(self):
        process = mock.Mock()
        process.wait.return_value = -9
        with mock.patch.object(PIN.subprocess, "Popen", return_value=process):
            with self.assertRaisesRegex(PIN.PinFailure, "signal 9"):
                PIN.run_nix("nix", "true", ".", 5.0)


class OutputTests(unittest.TestCase):
    def observation(self):
        return [
            {
                "suite": "root/linux-builder",
                "case": PIN.MISSING_CASE,
                "actual": {"status": 0, "warning": True, "linuxRecord": PIN.LINUX_RECORD_BASE},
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
        with mock.patch.multiple(PIN, **patches):
            return PIN.main(
                ["--repo", str(repo), "--nix", "nix", "--output", str(output)]
            )

    def test_main_writes_the_output_file(self):
        with tempfile.TemporaryDirectory(prefix="nixtest-pin-app-test-") as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            self.assertEqual(self.run_main(output, workdir), 0)
            self.assertEqual(json.loads(output.read_text()), self.observation())

    def test_main_removes_the_output_file_on_failure(self):
        with tempfile.TemporaryDirectory(prefix="nixtest-pin-app-test-") as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            output.write_text("stale")
            stderr = io.StringIO()
            with redirect_stderr(stderr):
                self.assertEqual(
                    self.run_main(
                        output,
                        workdir,
                        collect_observations=mock.Mock(
                            side_effect=PIN.PinFailure("declared failure")
                        ),
                    ),
                    1,
                )
            self.assertFalse(output.exists(), "a failed app must not leave output")
            self.assertIn(
                "nixtest-eval-root-linux-builder-pin: declared failure",
                stderr.getvalue(),
            )
            self.assertNotIn("Traceback", stderr.getvalue())

    def test_repo_without_flake_fails(self):
        with tempfile.TemporaryDirectory(prefix="nixtest-pin-app-test-") as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            stderr = io.StringIO()
            with redirect_stderr(stderr):
                code = PIN.main(
                    ["--repo", workdir, "--nix", "nix", "--output", str(output)]
                )
            self.assertEqual(code, 1)
            self.assertIn("not a nix-config checkout", stderr.getvalue())
            self.assertNotIn("Traceback", stderr.getvalue())


if __name__ == "__main__":
    unittest.main()
