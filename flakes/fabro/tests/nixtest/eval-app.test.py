#!/usr/bin/env python3
"""Offline tests for the Fabro service evaluator app.

The tests drive the app's standard-library entry point with a fake ``nix``
executable so every failure mode is fast and store-free. One optional real
pilot runs only when ``NIXTEST_EVAL_APP`` points at the built companion app.
"""

import contextlib
import importlib.util
import io
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
AREA_ROOT = HERE.parents[1]
HARNESS_DIR = pathlib.Path(
    os.environ.get("NIXTEST_HARNESS_DIR", HERE.parents[3] / "flakes" / "nixtest-support" / "lib")
)
if str(HARNESS_DIR) not in sys.path:
    sys.path.insert(0, str(HARNESS_DIR))
APP_PATH = AREA_ROOT / "scripts" / "nixtest-eval-fabro-service.py"
COLLECTOR_PATH = pathlib.Path(
    os.environ.get(
        "NIXTEST_OBSERVE_PY",
        HERE.parents[3] / "flakes" / "nixtest-support" / "lib" / "nixtest-observe.py",
    )
)
FIXTURE_DIR = HERE / "fixtures"
VALID_FIXTURE = FIXTURE_DIR / "fabro-service-valid-control.nix"
INVALID_FIXTURE = FIXTURE_DIR / "fabro-service-undeclared-keychain.nix"

OPTION_PATH = "programs.fabro.keychainSecrets.SESSION_SECRET"
TYPE_DESCRIPTION = "must name a home.mcp.keychainSecrets entry"

EXPECTED_STDERR = (
    "error:\n"
    "       … while evaluating the option `assertions':\n"
    "\n"
    "       … while evaluating definitions from `<unknown-file>':\n"
    "\n"
    "       Failed assertions:\n"
    "       - %s %s (\"fabro-session-secret\").\n"
) % (OPTION_PATH, TYPE_DESCRIPTION)

EXPECTED_DIAGNOSTIC = (
    "       - %s %s (\"fabro-session-secret\")." % (OPTION_PATH, TYPE_DESCRIPTION)
)

UNRELATED_CONNECTION_ERROR = (
    "error: cannot connect to daemon at '/nix/var/nix/daemon-socket/socket'\n"
)
READ_ONLY_STORE_ERROR = (
    "error: cannot add path '/nix/store/deadbeef-source' to the store: "
    "cannot be created in read-only mode\n"
)


def load_module(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    if spec is None or spec.loader is None:
        raise AssertionError("cannot load %s" % path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def load_app_module():
    return load_module("nixtest_eval_fabro_service", APP_PATH)


def load_collector_module():
    return load_module("nixtest_observe_fabro", COLLECTOR_PATH)


def control_result():
    app = load_app_module()
    return json.dumps(
        {
            "hasAgent": True,
            "programArguments": ["/nix/store/fake-fabro/bin/fabro"]
            + app.CONTROL_PROGRAM_ARGUMENTS,
            "wrapper": app.CONTROL_WRAPPER,
        }
    )


def fake_nix_source(control):
    source = """#!/bin/sh
if [ -n "${FAKE_NIX_ARGS_LOG:-}" ]; then
  printf '%s\\n' "$*" >> "$FAKE_NIX_ARGS_LOG"
fi
mode="${FAKE_NIX_MODE:-expected}"
expression=""
previous=""
for arg in "$@"; do
  if [ "$previous" = "--expr" ]; then
    expression="$arg"
  fi
  previous="$arg"
done

expected_stderr() {
  cat <<'EXPECTED_STDERR'
@@EXPECTED_STDERR@@EXPECTED_STDERR
}

case "$expression" in
  *fabro-service-valid-control.nix*)
    if [ "$mode" = "control-failure" ]; then
      echo "error: control fixture boom" >&2
      exit 1
    fi
    if [ "$mode" = "control-mismatch" ]; then
      printf '%s\n' '{"hasAgent":true,"programArguments":["/nix/store/fake/bin/fabro","server","start"],"wrapper":"/nix/store/fake-wrapper"}'
      exit 0
    fi
    printf '%s\n' '@@CONTROL@@'
    exit 0
    ;;
esac

case "$mode" in
  timeout)
    sleep 30
    exit 0
    ;;
  signal)
    echo "terminated by evaluator" >&2
    kill -9 $$
    ;;
  unexpected-success)
    printf '%s\n' '@@CONTROL@@'
    exit 0
    ;;
  missing-diagnostic)
    echo "error: some other evaluation failure" >&2
    exit 1
    ;;
  missing-entry)
    echo "error: @@OPTION_PATH@@ failed" >&2
    exit 1
    ;;
  forbidden)
    expected_stderr >&2
    echo "ERROR: SESSION_SECRET (fabro-session-secret) unavailable from macOS Keychain; not starting without it." >&2
    exit 1
    ;;
  unrelated)
    expected_stderr >&2
    echo "@@UNRELATED@@" >&2
    exit 1
    ;;
  unrelated-store)
    expected_stderr >&2
    echo "error: path '/nix/store/deadbeef-source' is not valid" >&2
    exit 1
    ;;
  read-only-store)
    expected_stderr >&2
    echo "@@READ_ONLY@@" >&2
    exit 1
    ;;
  long-streams)
    echo "noise-start"
    yes x | head -c 70000
    echo "noise-end" >&2
    yes y | head -c 70000 >&2
    expected_stderr >&2
    exit 1
    ;;
esac

echo "partial stdout"
expected_stderr >&2
exit 1
"""
    replacements = {
        "@@CONTROL@@": control,
        "@@EXPECTED_STDERR@@": EXPECTED_STDERR,
        "@@OPTION_PATH@@": OPTION_PATH,
        "@@UNRELATED@@": UNRELATED_CONNECTION_ERROR.rstrip("\n"),
        "@@READ_ONLY@@": READ_ONLY_STORE_ERROR.rstrip("\n"),
    }
    for placeholder, value in replacements.items():
        source = source.replace(placeholder, value)
    return source


class EvaluatorAppTests(unittest.TestCase):
    def setUp(self):
        self.app = load_app_module()
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = pathlib.Path(self.tmp.name)
        self.bin_dir = self.root / "bin"
        self.bin_dir.mkdir()
        self.output = self.root / "observation.json"
        self.fake_nix = self.bin_dir / "nix"
        self.fake_nix.write_text(fake_nix_source(control_result()))
        self.fake_nix.chmod(0o755)

    def run_app(self, mode, timeout="30", extra=()):
        argv = [
            "--nix-bin",
            str(self.fake_nix),
            "--area-root",
            str(AREA_ROOT),
            "--nixpkgs-path",
            "/nix/store/fake-nixpkgs",
            "--home-manager-path",
            "/nix/store/fake-home-manager",
            "--system",
            "aarch64-darwin",
            "--timeout",
            timeout,
        ]
        argv.extend(extra)
        argv.extend(["--output", str(self.output)])
        stdout = io.StringIO()
        stderr = io.StringIO()
        with mock.patch.dict(os.environ, {"FAKE_NIX_MODE": mode}):
            with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(
                stderr
            ):
                status = self.app.main(argv)
        return status, stdout.getvalue(), stderr.getvalue()

    def observation(self):
        payload = json.loads(self.output.read_text(encoding="utf-8"))
        self.assertIsInstance(payload, list)
        self.assertEqual(len(payload), 1)
        return payload[0]

    def assert_clean_failure(self, status, stderr, needle):
        self.assertNotEqual(status, 0)
        self.assertIn(needle, stderr)
        self.assertNotIn("Traceback", stderr)
        self.assertFalse(self.output.exists())

    def test_expected_invalid_rejection_emits_observation(self):
        status, stdout, stderr = self.run_app("expected")

        self.assertEqual(status, 0, stderr)
        self.assertEqual(stdout, "")
        self.assertEqual(stderr, "")
        observation = self.observation()
        self.assertEqual(set(observation), {"suite", "case", "actual"})
        self.assertEqual(observation["suite"], "fabro/fabro-service")
        self.assertEqual(
            observation["case"],
            "undeclared keychain secret references fail the eval loudly",
        )
        actual = observation["actual"]
        self.assertEqual(
            set(actual), {"status", "signal", "stdout", "stderr", "diagnostic"}
        )
        self.assertEqual(actual["status"], 1)
        self.assertIsNone(actual["signal"])
        self.assertEqual(actual["stdout"], "partial stdout\n")
        self.assertEqual(actual["stderr"], EXPECTED_STDERR)
        self.assertEqual(actual["diagnostic"], EXPECTED_DIAGNOSTIC)

    def test_observation_fills_a_declared_collector_slot(self):
        status, _, stderr = self.run_app("expected")
        self.assertEqual(status, 0, stderr)
        observation = self.observation()
        collector = load_collector_module()
        manifest = [
            {
                "name": observation["suite"],
                "tests": [
                    {
                        "name": observation["case"],
                        "type": "unit",
                        "expected": {"status": 1},
                        "actual": None,
                    }
                ],
            }
        ]
        updated = collector.collect(manifest, [observation])
        self.assertEqual(updated[0]["tests"][0]["actual"], observation["actual"])

    def test_observation_is_written_to_stdout_without_output_flag(self):
        argv = [
            "--nix-bin",
            str(self.fake_nix),
            "--area-root",
            str(AREA_ROOT),
            "--nixpkgs-path",
            "/nix/store/fake-nixpkgs",
            "--home-manager-path",
            "/nix/store/fake-home-manager",
            "--system",
            "aarch64-darwin",
            "--timeout",
            "30",
        ]
        stdout = io.StringIO()
        stderr = io.StringIO()
        with mock.patch.dict(os.environ, {"FAKE_NIX_MODE": "expected"}):
            with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(
                stderr
            ):
                status = self.app.main(argv)
        self.assertEqual(status, 0, stderr.getvalue())
        payload = json.loads(stdout.getvalue())
        self.assertEqual(payload[0]["actual"]["diagnostic"], EXPECTED_DIAGNOSTIC)
        self.assertFalse(self.output.exists())

    def test_offline_flag_is_passed_to_nested_evaluation(self):
        log = self.root / "nix-args"
        with mock.patch.dict(os.environ, {"FAKE_NIX_ARGS_LOG": str(log)}):
            status, _, stderr = self.run_app("expected", extra=["--offline"])
        self.assertEqual(status, 0, stderr)
        calls = [
            line
            for line in log.read_text(encoding="utf-8").splitlines()
            if line.startswith("eval ")
        ]
        self.assertEqual(len(calls), 2)
        for call in calls:
            self.assertIn("--offline", call)

    def test_offline_env_is_passed_to_nested_evaluation(self):
        log = self.root / "nix-args"
        with mock.patch.dict(
            os.environ,
            {"FAKE_NIX_ARGS_LOG": str(log), "NIXTEST_NIX_OFFLINE": "1"},
        ):
            status, _, stderr = self.run_app("expected")
        self.assertEqual(status, 0, stderr)
        calls = [
            line
            for line in log.read_text(encoding="utf-8").splitlines()
            if line.startswith("eval ")
        ]
        self.assertEqual(len(calls), 2)
        for call in calls:
            self.assertIn("--offline", call)

    def test_unexpected_success_fails(self):
        status, _, stderr = self.run_app("unexpected-success")
        self.assert_clean_failure(status, stderr, "evaluated successfully")

    def test_missing_required_diagnostic_fails(self):
        status, _, stderr = self.run_app("missing-diagnostic")
        self.assert_clean_failure(status, stderr, "missing required diagnostic")

    def test_failure_removes_stale_output(self):
        for mode, needle in (
            ("missing-diagnostic", "missing required diagnostic"),
            ("unrelated", "unrelated evaluator failure"),
        ):
            with self.subTest(mode=mode):
                self.output.write_text('{"stale": true}\n', encoding="utf-8")
                status, _, stderr = self.run_app(mode)
                self.assert_clean_failure(status, stderr, needle)

    def test_missing_option_diagnostic_fails(self):
        status, _, stderr = self.run_app("missing-entry")
        self.assert_clean_failure(status, stderr, TYPE_DESCRIPTION)

    def test_forbidden_keychain_wrapper_diagnostic_fails(self):
        status, _, stderr = self.run_app("forbidden")
        self.assert_clean_failure(status, stderr, "forbidden keychain wrapper diagnostic")

    def test_unrelated_evaluator_failure_fails(self):
        status, _, stderr = self.run_app("unrelated")
        self.assert_clean_failure(status, stderr, "unrelated evaluator failure")

    def test_unrelated_store_failure_fails(self):
        status, _, stderr = self.run_app("unrelated-store")
        self.assert_clean_failure(status, stderr, "unrelated evaluator failure")

    def test_read_only_store_failure_is_not_a_valid_negative_result(self):
        status, _, stderr = self.run_app("read-only-store")
        self.assert_clean_failure(status, stderr, "unrelated evaluator failure")

    def test_process_start_error_fails(self):
        argv = [
            "--nix-bin",
            str(self.root / "missing-nix"),
            "--area-root",
            str(AREA_ROOT),
            "--nixpkgs-path",
            "/nix/store/fake-nixpkgs",
            "--home-manager-path",
            "/nix/store/fake-home-manager",
            "--system",
            "aarch64-darwin",
            "--output",
            str(self.output),
        ]
        stderr = io.StringIO()
        with contextlib.redirect_stderr(stderr):
            status = self.app.main(argv)
        self.assert_clean_failure(status, stderr.getvalue(), "cannot start nix")

    def test_non_executable_nix_is_process_start_error(self):
        blocked = self.bin_dir / "blocked-nix"
        blocked.write_text("#!/bin/sh\nexit 0\n")
        blocked.chmod(0o644)
        argv = [
            "--nix-bin",
            str(blocked),
            "--area-root",
            str(AREA_ROOT),
            "--nixpkgs-path",
            "/nix/store/fake-nixpkgs",
            "--home-manager-path",
            "/nix/store/fake-home-manager",
            "--system",
            "aarch64-darwin",
            "--output",
            str(self.output),
        ]
        stderr = io.StringIO()
        with contextlib.redirect_stderr(stderr):
            status = self.app.main(argv)
        self.assert_clean_failure(status, stderr.getvalue(), "cannot start nix")

    def test_timeout_fails(self):
        status, _, stderr = self.run_app("timeout", timeout="0.5")
        self.assert_clean_failure(status, stderr, "timed out")

    def test_signal_termination_fails(self):
        status, _, stderr = self.run_app("signal")
        self.assert_clean_failure(status, stderr, "signal")

    def test_control_failure_fails(self):
        status, _, stderr = self.run_app("control-failure")
        self.assert_clean_failure(status, stderr, "control fixture")

    def test_control_mismatch_fails(self):
        status, _, stderr = self.run_app("control-mismatch")
        self.assert_clean_failure(status, stderr, "control fixture")

    def test_streams_are_bounded_to_the_tail(self):
        status, _, stderr = self.run_app("long-streams")
        self.assertEqual(status, 0, stderr)
        actual = self.observation()["actual"]
        self.assertLessEqual(len(actual["stderr"]), self.app.MAX_STREAM_CHARS)
        self.assertLessEqual(len(actual["stdout"]), self.app.MAX_STREAM_CHARS)
        self.assertTrue(actual["stderr"].endswith(EXPECTED_STDERR))
        self.assertEqual(actual["diagnostic"], EXPECTED_DIAGNOSTIC)

    def test_fixtures_are_fixed_and_activation_free(self):
        for fixture in (VALID_FIXTURE, INVALID_FIXTURE):
            text = fixture.read_text(encoding="utf-8")
            self.assertIn("programs.fabro", text)
            self.assertNotIn("activation", text)
            self.assertNotIn("secretValue", text)
        self.assertIn(
            "programs.fabro.keychainSecrets.SESSION_SECRET",
            INVALID_FIXTURE.read_text(encoding="utf-8"),
        )
        self.assertNotIn(
            "keychainSecrets",
            VALID_FIXTURE.read_text(encoding="utf-8"),
        )

    @unittest.skipUnless(
        os.environ.get("NIXTEST_EVAL_APP"),
        "set NIXTEST_EVAL_APP to the built nixtest-eval-fabro-service program",
    )
    def test_real_pilot(self):
        result = subprocess.run(
            [os.environ["NIXTEST_EVAL_APP"], "--output", str(self.output)],
            capture_output=True,
            text=True,
            timeout=900,
            env=dict(os.environ),
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        observation = self.observation()
        actual = observation["actual"]
        self.assertNotEqual(actual["status"], 0)
        self.assertIn(OPTION_PATH, actual["stderr"])
        self.assertIn(TYPE_DESCRIPTION, actual["stderr"])
        self.assertIn(OPTION_PATH, actual["diagnostic"])
        self.assertNotIn("unavailable from macOS Keychain", actual["stderr"])
        self.assertNotIn("cannot be created in read-only mode", actual["stderr"])


if __name__ == "__main__":
    unittest.main(verbosity=2)
