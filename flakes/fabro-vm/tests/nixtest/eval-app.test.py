#!/usr/bin/env python3
"""Offline tests for the pinned sandbox wrapper evaluator app.

The tests drive the app's standard-library entry point with a fake
``nix-instantiate`` executable so every failure mode is fast and store-free.
One optional real pilot runs only when ``NIXTEST_EVAL_APP`` points at the
built companion app.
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
APP_PATH = AREA_ROOT / "scripts" / "nixtest-eval-sandbox-pin.py"
COLLECTOR_PATH = pathlib.Path(
    os.environ.get(
        "NIXTEST_OBSERVE_PY",
        HERE.parents[3] / "flakes" / "nixtest-support" / "lib" / "nixtest-observe.py",
    )
)
FIXTURE_DIR = AREA_ROOT / "tests" / "sandbox" / "fixtures"

PINNED_REV = "8e875fb8eeb28947e2b4c3e7552f511d8d1f405a"
PINNED_NAR_HASH = "sha256-uPdgkgNV4nOKeGRH2Ucy0XlR0pVgfxvi7w55GfBVo3A="

EXPECTED_MESSAGES = {
    "flake.lock.unpinned": (
        "fabro-sandbox-pinned: the node 'nix-snapshotter_2' resolved from "
        "flake.lock root.inputs.nix-snapshotter is unpinned"
    ),
    "flake.lock.missing": (
        "fabro-sandbox-pinned: flake.lock has no root.inputs.nix-snapshotter edge"
    ),
    "flake.lock.dangling": (
        "fabro-sandbox-pinned: flake.lock root.inputs.nix-snapshotter edge is dangling"
    ),
}

EXPECTED_CASES = {
    "flake.lock.unpinned": (
        "the pinned wrapper rejects an unpinned node with the named message"
    ),
    "flake.lock.missing": (
        "the pinned wrapper rejects a lock without the root edge with the named message"
    ),
    "flake.lock.dangling": (
        "the pinned wrapper rejects a dangling root edge with the named message"
    ),
}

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
    return load_module("nixtest_eval_sandbox_pin", APP_PATH)


def load_collector_module():
    return load_module("nixtest_observe_sandbox_pin", COLLECTOR_PATH)


def control_result():
    return json.dumps(
        {
            "name": "fabro-sandbox-pinned",
            "env": {
                "rev": PINNED_REV,
                "narHash": PINNED_NAR_HASH,
            },
            "text": "rendered wrapper",
            "passthru": {"node": "nix-snapshotter_2"},
        }
    )


def fake_nix_source(control):
    source = """#!/bin/sh
if [ -n "${FAKE_NIX_ARGS_LOG:-}" ]; then
  printf 'CALL %s\\n' "$(printf '%s' "$*" | tr '\\n' ' ')" >> "$FAKE_NIX_ARGS_LOG"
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

unpinned_message() {
  cat <<'MESSAGE'
error: @@UNPINNED@@
MESSAGE
}

missing_message() {
  cat <<'MESSAGE'
error: @@MISSING@@
MESSAGE
}

dangling_message() {
  cat <<'MESSAGE'
error: @@DANGLING@@
MESSAGE
}

case "$expression" in
  *flake.lock.renamed*|*flake.lock.follows*)
    if [ "$mode" = "control-failure" ]; then
      echo "error: control fixture boom" >&2
      exit 1
    fi
    if [ "$mode" = "control-mismatch" ]; then
      printf '%s\n' '{"name":"fabro-sandbox-pinned","env":{"rev":"deadbeef","narHash":"sha256-bad"},"passthru":{"node":"other-node"}}'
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
  wrong-diagnostic)
    case "$expression" in
      *flake.lock.unpinned*) missing_message >&2 ;;
      *flake.lock.missing*) dangling_message >&2 ;;
      *flake.lock.dangling*) unpinned_message >&2 ;;
    esac
    exit 1
    ;;
  unrelated)
    case "$expression" in
      *flake.lock.unpinned*) unpinned_message >&2 ;;
      *flake.lock.missing*) missing_message >&2 ;;
      *flake.lock.dangling*) dangling_message >&2 ;;
    esac
    printf '%s' "@@UNRELATED@@" >&2
    exit 1
    ;;
  read-only-store)
    case "$expression" in
      *flake.lock.unpinned*) unpinned_message >&2 ;;
      *flake.lock.missing*) missing_message >&2 ;;
      *flake.lock.dangling*) dangling_message >&2 ;;
    esac
    printf '%s' "@@READ_ONLY@@" >&2
    exit 1
    ;;
  long-streams)
    echo "noise-start"
    yes x | head -c 70000
    echo "noise-end" >&2
    yes y | head -c 70000 >&2
    case "$expression" in
      *flake.lock.unpinned*) unpinned_message >&2 ;;
      *flake.lock.missing*) missing_message >&2 ;;
      *flake.lock.dangling*) dangling_message >&2 ;;
    esac
    exit 1
    ;;
esac

echo "partial stdout"
case "$expression" in
  *flake.lock.unpinned*) unpinned_message >&2 ;;
  *flake.lock.missing*) missing_message >&2 ;;
  *flake.lock.dangling*) dangling_message >&2 ;;
esac
exit 1
"""
    replacements = {
        "@@CONTROL@@": control,
        "@@UNPINNED@@": EXPECTED_MESSAGES["flake.lock.unpinned"],
        "@@MISSING@@": EXPECTED_MESSAGES["flake.lock.missing"],
        "@@DANGLING@@": EXPECTED_MESSAGES["flake.lock.dangling"],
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
        self.fake_nix = self.bin_dir / "nix-instantiate"
        self.fake_nix.write_text(fake_nix_source(control_result()))
        self.fake_nix.chmod(0o755)

    def run_app(self, mode, timeout="30", extra=()):
        argv = [
            "--nix-bin",
            str(self.fake_nix),
            "--area-root",
            str(AREA_ROOT),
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
        self.assertEqual(len(payload), 3)
        return {entry["case"]: entry for entry in payload}

    def assert_clean_failure(self, status, stderr, needle):
        self.assertNotEqual(status, 0)
        self.assertIn(needle, stderr)
        self.assertNotIn("Traceback", stderr)
        self.assertFalse(self.output.exists())

    def test_expected_rejections_emit_observations(self):
        status, stdout, stderr = self.run_app("expected")

        self.assertEqual(status, 0, stderr)
        self.assertEqual(stdout, "")
        self.assertEqual(stderr, "")
        observations = self.observations()
        for lock_name, message in EXPECTED_MESSAGES.items():
            observation = observations[EXPECTED_CASES[lock_name]]
            self.assertEqual(set(observation), {"suite", "case", "actual"})
            self.assertEqual(observation["suite"], "fabro-vm/sandbox-pin")
            actual = observation["actual"]
            self.assertEqual(
                set(actual), {"status", "signal", "stdout", "stderr", "diagnostic"}
            )
            self.assertEqual(actual["status"], 1)
            self.assertIsNone(actual["signal"])
            self.assertEqual(actual["stdout"], "partial stdout\n")
            self.assertIn(message, actual["stderr"])
            self.assertEqual(actual["diagnostic"].strip(), "error: " + message)

    def test_observations_fill_declared_collector_slots(self):
        status, _, stderr = self.run_app("expected")
        self.assertEqual(status, 0, stderr)
        observations = json.loads(self.output.read_text(encoding="utf-8"))
        collector = load_collector_module()
        manifest = [
            {
                "name": "fabro-vm/sandbox-pin",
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

    def test_observations_are_written_to_stdout_without_output_flag(self):
        argv = [
            "--nix-bin",
            str(self.fake_nix),
            "--area-root",
            str(AREA_ROOT),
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
        self.assertEqual(len(payload), 3)
        self.assertFalse(self.output.exists())

    def test_controls_are_evaluated_first_through_the_dummy_store(self):
        log = self.root / "nix-args"
        with mock.patch.dict(os.environ, {"FAKE_NIX_ARGS_LOG": str(log)}):
            status, _, stderr = self.run_app("expected")
        self.assertEqual(status, 0, stderr)
        calls = [
            line[len("CALL "):]
            for line in log.read_text(encoding="utf-8").splitlines()
            if line.startswith("CALL ")
        ]
        self.assertEqual(len(calls), 5)
        for call in calls:
            self.assertIn("--store dummy://", call)
            self.assertIn("--eval", call)
            self.assertIn("--strict", call)
        self.assertIn("flake.lock.renamed", calls[0])
        self.assertIn("flake.lock.follows", calls[1])

    def test_unexpected_success_fails(self):
        status, _, stderr = self.run_app("unexpected-success")
        self.assert_clean_failure(status, stderr, "evaluated successfully")

    def test_missing_required_diagnostic_fails(self):
        status, _, stderr = self.run_app("missing-diagnostic")
        self.assert_clean_failure(status, stderr, "missing required diagnostic")

    def test_wrong_named_message_fails(self):
        status, _, stderr = self.run_app("wrong-diagnostic")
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

    def test_unrelated_evaluator_failure_fails(self):
        status, _, stderr = self.run_app("unrelated")
        self.assert_clean_failure(status, stderr, "unrelated evaluator failure")

    def test_read_only_store_failure_is_not_a_valid_negative_result(self):
        status, _, stderr = self.run_app("read-only-store")
        self.assert_clean_failure(status, stderr, "unrelated evaluator failure")

    def test_control_failure_fails(self):
        status, _, stderr = self.run_app("control-failure")
        self.assert_clean_failure(status, stderr, "control fixture")

    def test_control_mismatch_fails(self):
        status, _, stderr = self.run_app("control-mismatch")
        self.assert_clean_failure(status, stderr, "control fixture")

    def test_process_start_error_fails(self):
        argv = [
            "--nix-bin",
            str(self.root / "missing-nix-instantiate"),
            "--area-root",
            str(AREA_ROOT),
            "--output",
            str(self.output),
        ]
        stderr = io.StringIO()
        with contextlib.redirect_stderr(stderr):
            status = self.app.main(argv)
        self.assert_clean_failure(status, stderr.getvalue(), "cannot start nix-instantiate")

    def test_non_executable_nix_is_process_start_error(self):
        blocked = self.bin_dir / "blocked-nix-instantiate"
        blocked.write_text("#!/bin/sh\nexit 0\n")
        blocked.chmod(0o644)
        argv = [
            "--nix-bin",
            str(blocked),
            "--area-root",
            str(AREA_ROOT),
            "--output",
            str(self.output),
        ]
        stderr = io.StringIO()
        with contextlib.redirect_stderr(stderr):
            status = self.app.main(argv)
        self.assert_clean_failure(status, stderr.getvalue(), "cannot start nix-instantiate")

    def test_timeout_fails(self):
        status, _, stderr = self.run_app("timeout", timeout="0.5")
        self.assert_clean_failure(status, stderr, "timed out")

    def test_signal_termination_fails(self):
        status, _, stderr = self.run_app("signal")
        self.assert_clean_failure(status, stderr, "signal")

    def test_streams_are_bounded_to_the_tail(self):
        status, _, stderr = self.run_app("long-streams")
        self.assertEqual(status, 0, stderr)
        observations = self.observations()
        expected_by_case = {
            EXPECTED_CASES[lock_name]: message
            for lock_name, message in EXPECTED_MESSAGES.items()
        }
        for case, observation in observations.items():
            actual = observation["actual"]
            self.assertLessEqual(len(actual["stderr"]), self.app.MAX_STREAM_CHARS)
            self.assertLessEqual(len(actual["stdout"]), self.app.MAX_STREAM_CHARS)
            self.assertTrue(
                actual["stderr"].endswith("error: " + expected_by_case[case] + "\n")
            )

    def test_fixtures_are_fixed(self):
        for lock_name in EXPECTED_MESSAGES:
            fixture = FIXTURE_DIR / lock_name
            self.assertTrue(fixture.is_file(), fixture)
            text = fixture.read_text(encoding="utf-8")
            self.assertIn("nix-snapshotter", text)
            self.assertIn("version", text)

    @unittest.skipUnless(
        os.environ.get("NIXTEST_EVAL_APP"),
        "set NIXTEST_EVAL_APP to the built nixtest-eval-sandbox-pin program",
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
        observations = self.observations()
        for lock_name, message in EXPECTED_MESSAGES.items():
            actual = observations[EXPECTED_CASES[lock_name]]["actual"]
            self.assertNotEqual(actual["status"], 0)
            self.assertIn(message, actual["stderr"])
            self.assertIn(message, actual["diagnostic"])
            self.assertNotIn("cannot connect to daemon", actual["stderr"])
        self.assertEqual(len(observations), 3)


if __name__ == "__main__":
    unittest.main(verbosity=2)
