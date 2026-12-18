#!/usr/bin/env python3
"""Offline tests for the Home Base Tailscale Serve evaluator app.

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
APP_PATH = AREA_ROOT / "scripts" / "nixtest-eval-tailscale-serve.py"
COLLECTOR_PATH = pathlib.Path(
    os.environ.get(
        "NIXTEST_OBSERVE_PY",
        HERE.parents[3] / "flakes" / "nixtest-support" / "lib" / "nixtest-observe.py",
    )
)
FIXTURE_DIR = HERE / "fixtures"
VALID_FIXTURE = FIXTURE_DIR / "tailscale-serve-valid-control.nix"

OPTION_PATH = "home.tailscaleServe.entries.badPort.listen.port"
TYPE_DESCRIPTION = "TCP port from 1 through 65535"

PILOT_STDERR = (
    "error:\n"
    "       … while evaluating attribute 'badPort'\n"
    "\n"
    "       … while evaluating attribute 'listen'\n"
    "\n"
    "       … while evaluating the option `%s':\n"
    "\n"
    "       error: A definition for option `%s' is not of type `%s'. "
    "Definition values:\n"
    "       - In `<unknown-file>': 0\n"
) % (OPTION_PATH, OPTION_PATH, TYPE_DESCRIPTION)

DIAGNOSTICS = {
    "tailscale-serve-invalid-port.nix": PILOT_STDERR,
    "tailscale-serve-invalid-funnel-public.nix": (
        "error: The option `home.tailscaleServe.entries.publicWeb.public' "
        "does not exist. Definition values:\n"
    ),
    "tailscale-serve-invalid-file-kind.nix": (
        "error: The option `home.tailscaleServe.entries.fileServer.target.path' "
        "does not exist. Definition values:\n"
    ),
    "tailscale-serve-invalid-directory-kind.nix": (
        "error: The option `home.tailscaleServe.entries.dirServer.target.path' "
        "does not exist. Definition values:\n"
    ),
    "tailscale-serve-invalid-text-kind.nix": (
        "error: The option `home.tailscaleServe.entries.textServer.target.text' "
        "does not exist. Definition values:\n"
    ),
    "tailscale-serve-invalid-remote-url.nix": (
        "error: A definition for option `home.tailscaleServe.entries.remote.target.url' "
        "is not of type `null or local loopback proxy URL using http, https, tcp, "
        "or https+insecure'. TypeError: Definition values:\n"
    ),
    "tailscale-serve-invalid-listener-port-above.nix": (
        "error: A definition for option `home.tailscaleServe.entries.badPort.listen.port' "
        "is not of type `%s'. Definition values:\n" % TYPE_DESCRIPTION
    ),
    "tailscale-serve-invalid-target-port-below.nix": (
        "error: A definition for option `home.tailscaleServe.entries.badTargetPort.target.port' "
        "is not of type `null or %s'. TypeError: Definition values:\n" % TYPE_DESCRIPTION
    ),
    "tailscale-serve-invalid-target-port-above.nix": (
        "error: A definition for option `home.tailscaleServe.entries.badTargetPort.target.port' "
        "is not of type `null or %s'. TypeError: Definition values:\n" % TYPE_DESCRIPTION
    ),
    "tailscale-serve-invalid-tcp-path.nix": (
        "error:\n"
        "       Failed assertions:\n"
        "       - home.tailscaleServe.entries.tcpPath.listen.path is only "
        "supported for http and https listeners\n"
    ),
    "tailscale-serve-invalid-tls-tcp-path.nix": (
        "error:\n"
        "       Failed assertions:\n"
        "       - home.tailscaleServe.entries.tlsPath.listen.path is only "
        "supported for http and https listeners\n"
    ),
    "tailscale-serve-invalid-url-port-above.nix": (
        "error: A definition for option `home.tailscaleServe.entries.badUrlPort.target.url' "
        "is not of type `null or local loopback proxy URL using http, https, tcp, "
        "or https+insecure'. TypeError: Definition values:\n"
    ),
}

DIAGNOSTIC_LINES = {
    "tailscale-serve-invalid-port.nix": (
        "       error: A definition for option `%s' is not of type `%s'. "
        "Definition values:" % (OPTION_PATH, TYPE_DESCRIPTION)
    ),
    "tailscale-serve-invalid-funnel-public.nix": (
        "error: The option `home.tailscaleServe.entries.publicWeb.public' "
        "does not exist. Definition values:"
    ),
    "tailscale-serve-invalid-file-kind.nix": (
        "error: The option `home.tailscaleServe.entries.fileServer.target.path' "
        "does not exist. Definition values:"
    ),
    "tailscale-serve-invalid-directory-kind.nix": (
        "error: The option `home.tailscaleServe.entries.dirServer.target.path' "
        "does not exist. Definition values:"
    ),
    "tailscale-serve-invalid-text-kind.nix": (
        "error: The option `home.tailscaleServe.entries.textServer.target.text' "
        "does not exist. Definition values:"
    ),
    "tailscale-serve-invalid-remote-url.nix": (
        "error: A definition for option `home.tailscaleServe.entries.remote.target.url' "
        "is not of type `null or local loopback proxy URL using http, https, tcp, "
        "or https+insecure'. TypeError: Definition values:"
    ),
    "tailscale-serve-invalid-listener-port-above.nix": (
        "error: A definition for option `home.tailscaleServe.entries.badPort.listen.port' "
        "is not of type `%s'. Definition values:" % TYPE_DESCRIPTION
    ),
    "tailscale-serve-invalid-target-port-below.nix": (
        "error: A definition for option `home.tailscaleServe.entries.badTargetPort.target.port' "
        "is not of type `null or %s'. TypeError: Definition values:" % TYPE_DESCRIPTION
    ),
    "tailscale-serve-invalid-target-port-above.nix": (
        "error: A definition for option `home.tailscaleServe.entries.badTargetPort.target.port' "
        "is not of type `null or %s'. TypeError: Definition values:" % TYPE_DESCRIPTION
    ),
    "tailscale-serve-invalid-tcp-path.nix": (
        "       - home.tailscaleServe.entries.tcpPath.listen.path is only "
        "supported for http and https listeners"
    ),
    "tailscale-serve-invalid-tls-tcp-path.nix": (
        "       - home.tailscaleServe.entries.tlsPath.listen.path is only "
        "supported for http and https listeners"
    ),
    "tailscale-serve-invalid-url-port-above.nix": (
        "error: A definition for option `home.tailscaleServe.entries.badUrlPort.target.url' "
        "is not of type `null or local loopback proxy URL using http, https, tcp, "
        "or https+insecure'. TypeError: Definition values:"
    ),
}

EXPECTED_CASES = (
    "standalone Tailscale Serve module rejects unsupported exposure "
    "declarations (listener port below range)",
    "standalone Tailscale Serve module rejects unsupported exposure "
    "declarations (funnel/public exposure shape)",
    "standalone Tailscale Serve module rejects unsupported exposure "
    "declarations (file target kind)",
    "standalone Tailscale Serve module rejects unsupported exposure "
    "declarations (directory target kind)",
    "standalone Tailscale Serve module rejects unsupported exposure "
    "declarations (static text target kind)",
    "standalone Tailscale Serve module rejects unsupported exposure "
    "declarations (non-local URL target)",
    "standalone Tailscale Serve module rejects unsupported exposure "
    "declarations (listener port above range)",
    "standalone Tailscale Serve module rejects unsupported exposure "
    "declarations (target port below range)",
    "standalone Tailscale Serve module rejects unsupported exposure "
    "declarations (target port above range)",
    "standalone Tailscale Serve module rejects unsupported exposure "
    "declarations (TCP listener path)",
    "standalone Tailscale Serve module rejects unsupported exposure "
    "declarations (TLS-terminated TCP listener path)",
    "standalone Tailscale Serve module rejects unsupported exposure "
    "declarations (URL target port above range)",
)

UNRELATED_CONNECTION_ERROR = (
    "error: cannot connect to daemon at '/nix/var/nix/daemon-socket/socket'\n"
)


def load_module(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    if spec is None or spec.loader is None:
        raise AssertionError("cannot load %s" % path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def load_app_module():
    return load_module("nixtest_eval_tailscale_serve", APP_PATH)


def load_collector_module():
    return load_module("nixtest_observe", COLLECTOR_PATH)


def fake_nix_source(control_result):
    message_cases = "\n".join(
        """  *%s*)
    cat <<'MESSAGE'
%sMESSAGE
    ;;
""" % (fixture, message)
        for fixture, message in DIAGNOSTICS.items()
    )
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

message_for() {
  case "$1" in
@@MESSAGE_CASES@@  *)
    echo "error: unknown fixture" >&2
    ;;
  esac
}

case "$expression" in
  *tailscale-serve-valid-control.nix*)
    if [ "$mode" = "control-failure" ]; then
      echo "error: control fixture boom" >&2
      exit 1
    fi
    if [ "$mode" = "control-mismatch" ]; then
      printf '%s\\n' '{"entries":{},"renderedCommands":[]}'
      exit 0
    fi
    printf '%s\\n' '@@CONTROL@@'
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
    printf '%s\\n' '@@CONTROL@@'
    exit 0
    ;;
  missing-diagnostic)
    echo "error: some other evaluation failure" >&2
    exit 1
    ;;
  missing-type)
    echo "error: @@OPTION_PATH@@ failed" >&2
    exit 1
    ;;
  wrong-diagnostic)
    echo "error: The option \\`home.tailscaleServe.entries.publicWeb.public' does not exist." >&2
    exit 1
    ;;
  forbidden)
    message_for "$expression" >&2
    echo "error: Applying Tailscale Serve entry: badPort" >&2
    exit 1
    ;;
  unrelated)
    message_for "$expression" >&2
    echo "@@UNRELATED@@" >&2
    exit 1
    ;;
  unrelated-store)
    message_for "$expression" >&2
    echo "error: path '/nix/store/deadbeef-source' is not valid" >&2
    exit 1
    ;;
  long-streams)
    echo "noise-start"
    yes x | head -c 70000
    echo "noise-end" >&2
    yes y | head -c 70000 >&2
    message_for "$expression" >&2
    exit 1
    ;;
esac

echo "partial stdout"
message_for "$expression" >&2
exit 1
"""
    replacements = {
        "@@MESSAGE_CASES@@": message_cases,
        "@@CONTROL@@": control_result,
        "@@OPTION_PATH@@": OPTION_PATH,
        "@@UNRELATED@@": UNRELATED_CONNECTION_ERROR.rstrip("\n"),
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
        self.control_result = json.dumps(
            {
                "entries": self.app.CONTROL_ENTRIES,
                "renderedCommands": self.app.CONTROL_COMMANDS,
            }
        )
        self.fake_nix = self.bin_dir / "nix"
        self.fake_nix.write_text(fake_nix_source(self.control_result))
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

    def observations(self):
        payload = json.loads(self.output.read_text(encoding="utf-8"))
        self.assertIsInstance(payload, list)
        self.assertEqual(len(payload), 12)
        return {entry["case"]: entry for entry in payload}

    def assert_clean_failure(self, status, stderr, needle):
        self.assertNotEqual(status, 0)
        self.assertIn(needle, stderr)
        self.assertNotIn("Traceback", stderr)
        self.assertFalse(self.output.exists())

    def test_case_table_matches_expected_names_and_fixtures(self):
        self.assertEqual(tuple(case for _fixture, case, _groups, _forbidden in self.app.CASES), EXPECTED_CASES)
        self.assertEqual(
            [fixture for fixture, _case, _groups, _forbidden in self.app.CASES],
            list(DIAGNOSTICS),
        )

    def test_expected_rejections_emit_observations(self):
        status, stdout, stderr = self.run_app("expected")

        self.assertEqual(status, 0, stderr)
        self.assertEqual(stdout, "")
        self.assertEqual(stderr, "")
        observations = self.observations()
        for fixture, case, _required, _forbidden in self.app.CASES:
            observation = observations[case]
            self.assertEqual(set(observation), {"suite", "case", "actual"})
            self.assertEqual(observation["suite"], "home-base/tailscale-serve")
            actual = observation["actual"]
            self.assertEqual(
                set(actual), {"status", "signal", "stdout", "stderr", "diagnostic"}
            )
            self.assertEqual(actual["status"], 1)
            self.assertIsNone(actual["signal"])
            self.assertEqual(actual["stdout"], "partial stdout\n")
            self.assertEqual(actual["stderr"], DIAGNOSTICS[fixture])
            self.assertEqual(actual["diagnostic"], DIAGNOSTIC_LINES[fixture])

    def test_observations_fill_declared_collector_slots(self):
        status, _, stderr = self.run_app("expected")
        self.assertEqual(status, 0, stderr)
        observations = json.loads(self.output.read_text(encoding="utf-8"))
        collector = load_collector_module()
        manifest = [
            {
                "name": "home-base/tailscale-serve",
                "tests": [
                    {
                        "name": observation["case"],
                        "type": "unit",
                        "expected": {"status": 1},
                        "actual": None,
                    }
                    for observation in observations
                ],
            }
        ]
        updated = collector.collect(manifest, observations)
        for index, observation in enumerate(observations):
            self.assertEqual(
                updated[0]["tests"][index]["actual"], observation["actual"]
            )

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
        self.assertEqual(len(payload), 12)
        self.assertEqual(payload[0]["actual"]["diagnostic"], DIAGNOSTIC_LINES["tailscale-serve-invalid-port.nix"])
        self.assertFalse(self.output.exists())

    def test_offline_flag_is_passed_to_every_nested_evaluation(self):
        log = self.root / "nix-args"
        with mock.patch.dict(os.environ, {"FAKE_NIX_ARGS_LOG": str(log)}):
            status, _, stderr = self.run_app("expected", extra=["--offline"])
        self.assertEqual(status, 0, stderr)
        calls = [
            line
            for line in log.read_text(encoding="utf-8").splitlines()
            if line.startswith("eval ")
        ]
        self.assertEqual(len(calls), 13)
        for call in calls:
            self.assertIn("--offline", call)

    def test_offline_env_is_passed_to_every_nested_evaluation(self):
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
        self.assertEqual(len(calls), 13)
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

    def test_missing_type_description_fails(self):
        status, _, stderr = self.run_app("missing-type")
        self.assert_clean_failure(status, stderr, TYPE_DESCRIPTION)

    def test_wrong_fixture_diagnostic_fails(self):
        status, _, stderr = self.run_app("wrong-diagnostic")
        self.assert_clean_failure(status, stderr, "missing required diagnostic")

    def test_forbidden_activation_diagnostic_fails(self):
        status, _, stderr = self.run_app("forbidden")
        self.assert_clean_failure(status, stderr, "forbidden activation diagnostic")

    def test_unrelated_evaluator_failure_fails(self):
        status, _, stderr = self.run_app("unrelated")
        self.assert_clean_failure(status, stderr, "unrelated evaluator failure")

    def test_unrelated_store_failure_fails(self):
        status, _, stderr = self.run_app("unrelated-store")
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
        observations = self.observations()
        expected_diagnostics = {
            case: DIAGNOSTIC_LINES[fixture]
            for fixture, case, _required, _forbidden in self.app.CASES
        }
        for case, observation in observations.items():
            actual = observation["actual"]
            self.assertLessEqual(len(actual["stderr"]), self.app.MAX_STREAM_CHARS)
            self.assertLessEqual(len(actual["stdout"]), self.app.MAX_STREAM_CHARS)
            self.assertTrue(actual["stderr"].endswith(DIAGNOSTICS[
                next(fixture for fixture, _case, _required, _forbidden in self.app.CASES if _case == case)
            ]))
            self.assertEqual(actual["diagnostic"], expected_diagnostics[case])

    def test_fixtures_are_fixed_and_activation_free(self):
        fixtures = [VALID_FIXTURE] + [FIXTURE_DIR / name for name in DIAGNOSTICS]
        for fixture in fixtures:
            self.assertTrue(fixture.is_file(), fixture)
            text = fixture.read_text(encoding="utf-8")
            self.assertIn("home.tailscaleServe", text)
            self.assertNotIn("activation", text)
            self.assertNotIn("secret", text.lower())
        self.assertIn("port = 0;", (FIXTURE_DIR / "tailscale-serve-invalid-port.nix").read_text(encoding="utf-8"))
        self.assertIn("port = 65536;", (FIXTURE_DIR / "tailscale-serve-invalid-listener-port-above.nix").read_text(encoding="utf-8"))
        self.assertIn("port = 443;", VALID_FIXTURE.read_text(encoding="utf-8"))

    @unittest.skipUnless(
        os.environ.get("NIXTEST_EVAL_APP"),
        "set NIXTEST_EVAL_APP to the built nixtest-eval-tailscale-serve program",
    )
    def test_real_pilot(self):
        result = subprocess.run(
            [os.environ["NIXTEST_EVAL_APP"], "--output", str(self.output)],
            capture_output=True,
            text=True,
            timeout=1800,
            env=dict(os.environ),
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        observations = self.observations()
        self.assertEqual(set(observations), set(EXPECTED_CASES))
        for fixture, case, required_groups, _forbidden in self.app.CASES:
            actual = observations[case]["actual"]
            self.assertNotEqual(actual["status"], 0, case)
            for group in required_groups:
                self.assertTrue(
                    any(fragment in actual["stderr"] for fragment in group),
                    "%s in %s" % (group, case),
                )
            self.assertTrue(
                any(fragment in actual["diagnostic"] for fragment in required_groups[1]),
                "%s in diagnostic for %s" % (required_groups[1], case),
            )
            for fragment in (
                "Applying Tailscale Serve entry:",
                "Missing Tailscale CLI path:",
                "Failed to apply Tailscale Serve entry:",
            ):
                self.assertNotIn(fragment, actual["stderr"], case)
            self.assertNotIn("cannot connect to daemon", actual["stderr"], case)
        pilot = observations[EXPECTED_CASES[0]]["actual"]
        self.assertIn(OPTION_PATH, pilot["stderr"])
        self.assertIn(TYPE_DESCRIPTION, pilot["stderr"])
        self.assertIn(TYPE_DESCRIPTION, pilot["diagnostic"])


if __name__ == "__main__":
    unittest.main(verbosity=2)
