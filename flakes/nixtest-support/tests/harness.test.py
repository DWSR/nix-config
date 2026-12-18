#!/usr/bin/env python3
"""Unit tests for the shared Nixtest evaluator harness."""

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
HARNESS_DIR = pathlib.Path(
    os.environ.get("NIXTEST_HARNESS_DIR", HERE.parents[0] / "lib")
)
sys.path.insert(0, str(HARNESS_DIR))

import nixtest_harness as harness  # noqa: E402


class TextTests(unittest.TestCase):
    def test_nix_string_is_ascii_json(self):
        self.assertEqual(harness.nix_string("a'b"), '"a\'b"')
        self.assertEqual(harness.nix_string("\u00e9"), '"\\u00e9"')

    def test_excerpt_keeps_the_tail(self):
        self.assertEqual(harness.excerpt("  short  "), "short")
        self.assertEqual(harness.excerpt("abcdef", limit=3), "...def")

    def test_read_tail_bounds_the_stream(self):
        data = b"x" * (harness.MAX_STREAM_CHARS + 10)
        with tempfile.TemporaryFile() as handle:
            handle.write(data)
            self.assertEqual(len(harness.read_tail(handle)), harness.MAX_STREAM_CHARS)
            self.assertEqual(len(harness.read_tail(handle, 12)), 12)

    def test_unrelated_patterns_reports_matching_sources(self):
        import re

        regexes = (re.compile(r"daemon", re.I), re.compile(r"other"))
        self.assertEqual(harness.matched_patterns(regexes, "Cannot DAEMON"), ["daemon"])


class EnvironmentTests(unittest.TestCase):
    def test_evaluation_environment_is_isolated(self):
        with tempfile.TemporaryDirectory() as work_dir:
            with mock.patch.dict(os.environ, {"NIX_REMOTE": "daemon", "HOME": "/root"}):
                env = harness.evaluation_environment(work_dir)
            self.assertNotIn("NIX_REMOTE", env)
            self.assertEqual(env["HOME"], os.path.join(work_dir, "home"))
            self.assertEqual(env["NIX_USER_CONF_FILES"], "")
            self.assertTrue(os.path.isdir(os.path.join(work_dir, "tmp")))

    def test_default_timeout_uses_env_or_default(self):
        with mock.patch.dict(os.environ, {}, clear=True):
            self.assertEqual(harness.default_timeout(120.0), 120.0)
        with mock.patch.dict(os.environ, {"NIXTEST_TIMEOUT": "7"}):
            self.assertEqual(harness.default_timeout(), 7.0)
        with mock.patch.dict(os.environ, {"NIXTEST_TIMEOUT": "soon"}):
            with self.assertRaisesRegex(harness.EvalFailure, "not a number"):
                harness.default_timeout()

    def test_default_offline_parses_truthy_values(self):
        with mock.patch.dict(os.environ, {}, clear=True):
            self.assertFalse(harness.default_offline())
        with mock.patch.dict(os.environ, {"NIXTEST_NIX_OFFLINE": "yes"}):
            self.assertTrue(harness.default_offline())

    def test_add_common_arguments_and_resolve_timeout(self):
        import argparse

        parser = argparse.ArgumentParser()
        harness.add_common_arguments(parser, 90.0, offline=True)
        with mock.patch.dict(os.environ, {}, clear=True):
            args = parser.parse_args(["--output", "out.json"])
            self.assertFalse(args.offline)
            with mock.patch.object(harness, "default_timeout", wraps=harness.default_timeout):
                args = harness.resolve_timeout(parser, args, 90.0)
        self.assertEqual(args.timeout, 90.0)
        self.assertEqual(args.output, "out.json")
        with mock.patch.dict(os.environ, {"NIXTEST_TIMEOUT": "-1"}):
            with self.assertRaises(SystemExit):
                harness.resolve_timeout(parser, parser.parse_args([]), 90.0)


class ObservationTests(unittest.TestCase):
    def test_write_observation_writes_stdout_or_file(self):
        observation = [{"suite": "s", "case": "c", "actual": 1}]
        with tempfile.TemporaryDirectory() as work_dir:
            output = os.path.join(work_dir, "observation.json")
            harness.write_observation(observation, output)
            self.assertEqual(json.loads(pathlib.Path(output).read_text()), observation)
        stream = io.StringIO()
        with mock.patch.object(sys, "stdout", stream):
            harness.write_observation(observation, None)
        self.assertEqual(json.loads(stream.getvalue()), observation)

    def test_write_observation_failure_names_the_output(self):
        with tempfile.TemporaryDirectory() as work_dir:
            with self.assertRaisesRegex(harness.EvalFailure, "cannot write observation"):
                harness.write_observation([], os.path.join(work_dir, "missing", "out.json"))

    def test_remove_output_ignores_missing_files(self):
        harness.remove_output(None)
        harness.remove_output("/nonexistent/observation.json")
        with tempfile.TemporaryDirectory() as work_dir:
            output = os.path.join(work_dir, "observation.json")
            pathlib.Path(output).write_text("stale")
            harness.remove_output(output)
            self.assertFalse(os.path.exists(output))


class ProcessTests(unittest.TestCase):
    def test_spawn_error_fails_with_label(self):
        with self.assertRaisesRegex(harness.EvalFailure, "cannot start nix '/nonexistent/nix'"):
            harness.run_process(["/nonexistent/nix"], ".", dict(os.environ), 5.0)

    def test_timeout_kills_and_names_the_label(self):
        process = mock.Mock()
        process.wait.side_effect = [subprocess.TimeoutExpired("nix-instantiate", 1), 0]
        with mock.patch.object(harness.subprocess, "Popen", return_value=process):
            with self.assertRaisesRegex(harness.EvalFailure, "nix-instantiate evaluation timed out"):
                harness.run_process(["nix-instantiate"], ".", dict(os.environ), 1.0, "nix-instantiate")
        process.kill.assert_called_once()

    def test_signal_fails(self):
        process = mock.Mock()
        process.wait.return_value = -9
        with mock.patch.object(harness.subprocess, "Popen", return_value=process):
            with self.assertRaisesRegex(harness.EvalFailure, "signal 9"):
                harness.run_process(["nix"], ".", dict(os.environ), 5.0)


if __name__ == "__main__":
    unittest.main()
