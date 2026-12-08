#!/usr/bin/env python3
"""Contract tests for the reusable iii sandbox invocation probe.

The probe wraps the pinned `iii call` CLI so the disposable fixture and later
public-RPC scenarios share one invocation path. These tests drive the probe
against a fake CLI: they pin the argv it emits, the JSON it prints, and the
exit status it reports for a success, an expected sandbox error, an unexpected
sandbox error, and an unparseable transport failure.
"""

import json
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest

HERE = pathlib.Path(__file__).resolve().parent
# A Nix store path is a single file, so the check passes the probe explicitly;
# a plain checkout next to this file uses the adjacent default.
PROBE = pathlib.Path(os.environ.get("SANDBOX_PODMAN_PROBE", HERE / "probe.py"))


class ProbeTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.dir = pathlib.Path(self.tmp.name)
        self.argv_file = self.dir / "argv.json"

    def fake_iii(self, body, exit_code=0):
        script = self.dir / "iii"
        script.write_text(
            "#!/usr/bin/env python3\n"
            "import json, sys\n"
            "open(%r, 'w').write(json.dumps(sys.argv[1:]))\n"
            "%s\n"
            "sys.exit(%d)\n"
            % (str(self.argv_file), body, exit_code)
        )
        script.chmod(0o755)
        return script

    def run_probe(self, *args, **kwargs):
        return subprocess.run(
            [sys.executable, str(PROBE), *args],
            capture_output=True,
            text=True,
            timeout=30,
            env=dict(os.environ, HOME=self.tmp.name, **(kwargs.get("env") or {})),
        )

    def recorded_argv(self):
        return json.loads(self.argv_file.read_text())

    def test_success_prints_the_contract_result_and_forwards_the_call(self):
        fake = self.fake_iii('print(\'{"images": []}\')')
        result = self.run_probe(
            "call",
            "sandbox::catalog::list",
            "--json",
            "{}",
            "--engine",
            "ws://127.0.0.1:49134",
            "--iii-bin",
            str(fake),
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout), {"images": []})
        argv = self.recorded_argv()
        self.assertEqual(argv[0], "call")
        self.assertEqual(argv[1], "sandbox::catalog::list")
        self.assertIn("--json", argv)
        self.assertEqual(json.loads(argv[argv.index("--json") + 1]), {})
        self.assertEqual(argv[argv.index("--engine") + 1], "ws://127.0.0.1:49134")
        self.assertEqual(argv[argv.index("--namespace") + 1], "default")

    def test_expected_sandbox_error_succeeds_with_its_code(self):
        detail = {
            "type": "transient",
            "code": "S301",
            "message": "adapter sandbox-podman not connected",
            "docs_url": "https://iii.dev/docs/creating-workers/sandboxes#S301",
            "retryable": True,
            "fix": None,
            "fix_note": None,
        }
        envelope = {"code": "invocation_failed", "message": json.dumps(detail)}
        fake = self.fake_iii(
            "sys.stderr.write('Error: ' + json.dumps(%r))" % (envelope,),
            exit_code=1,
        )
        result = self.run_probe(
            "call",
            "sandbox::catalog::list",
            "--engine",
            "ws://127.0.0.1:49134",
            "--iii-bin",
            str(fake),
            "--expect-error",
            "S301",
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), "S301")

    def test_unexpected_sandbox_error_fails_with_both_codes(self):
        detail = {"type": "invalid_request", "code": "S100", "message": "unknown image"}
        envelope = {"code": "invocation_failed", "message": json.dumps(detail)}
        fake = self.fake_iii(
            "sys.stderr.write('Error: ' + json.dumps(%r))" % (envelope,),
            exit_code=1,
        )
        result = self.run_probe(
            "call",
            "sandbox::catalog::list",
            "--engine",
            "ws://127.0.0.1:49134",
            "--iii-bin",
            str(fake),
            "--expect-error",
            "S301",
        )
        self.assertEqual(result.returncode, 1)
        self.assertIn("S100", result.stderr)
        self.assertIn("S301", result.stderr)

    def test_transport_failure_without_an_envelope_is_a_probe_error(self):
        fake = self.fake_iii(
            "sys.stderr.write('Error: connection refused\\n')", exit_code=1
        )
        result = self.run_probe(
            "call",
            "sandbox::catalog::list",
            "--engine",
            "ws://127.0.0.1:49134",
            "--iii-bin",
            str(fake),
            "--expect-error",
            "S301",
        )
        self.assertEqual(result.returncode, 2)
        self.assertIn("connection refused", result.stderr.lower())

    def test_non_json_success_is_a_probe_error(self):
        fake = self.fake_iii("print('not json')")
        result = self.run_probe(
            "call",
            "sandbox::catalog::list",
            "--engine",
            "ws://127.0.0.1:49134",
            "--iii-bin",
            str(fake),
        )
        self.assertEqual(result.returncode, 2)
        self.assertIn("not json", result.stderr.lower())

    def test_missing_cli_is_a_probe_error(self):
        result = self.run_probe(
            "call",
            "sandbox::catalog::list",
            "--engine",
            "ws://127.0.0.1:49134",
            "--iii-bin",
            str(self.dir / "missing"),
        )
        self.assertEqual(result.returncode, 2)
        self.assertIn("missing", result.stderr.lower())


if __name__ == "__main__":
    unittest.main()
