"""Offline tests for the disposable stock-Nix evaluator probe."""

import copy
import json
import pathlib
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

import evaluator_probe

HERE = pathlib.Path(__file__).resolve().parent

ROOT_LOCK = {
    "nodes": {
        "a": {
            "inputs": {"b": "b"},
            "locked": {"path": "./flakes/a", "type": "path"},
            "original": {"path": "./flakes/a", "type": "path"},
            "parent": [],
        },
        "b": {
            "locked": {"path": "../b", "type": "path"},
            "original": {"path": "../b", "type": "path"},
            "parent": ["a"],
        },
        "root": {"inputs": {"a": "a"}},
    },
    "root": "root",
    "version": 7,
}

AREA_LOCK = {
    "nodes": {
        "b": {
            "locked": {"path": "../b", "type": "path"},
            "original": {"path": "../b", "type": "path"},
            "parent": [],
        },
        "root": {"inputs": {"b": "b"}},
    },
    "root": "root",
    "version": 7,
}


def clone(value):
    return copy.deepcopy(value)


def metadata_result(returncode=0, stdout=None, stderr=""):
    return {
        "returncode": returncode,
        "stdout": json.dumps(stdout) if stdout is not None else "",
        "stderr": stderr,
    }


class StockNixVersionTests(unittest.TestCase):
    def test_parses_supported_stock_release(self):
        info = evaluator_probe.parse_nix_version("nix (Nix) 2.34.9\n")
        gate = evaluator_probe.stock_nix_gate("nix (Nix) 2.34.9\n")
        self.assertEqual(info["variant"], "Nix")
        self.assertEqual(info["release"], (2, 34, 9))
        self.assertTrue(info["stock"])
        self.assertTrue(gate["ok"])

    def test_rejects_lix(self):
        info = evaluator_probe.parse_nix_version("nix (Lix, like Nix) 2.95.4\n")
        gate = evaluator_probe.stock_nix_gate("nix (Lix, like Nix) 2.95.4\n")
        self.assertFalse(info["stock"])
        self.assertFalse(gate["ok"])
        self.assertEqual(gate["blocker"]["id"], "stock-nix-not-stock")

    def test_rejects_unknown_and_old_stock(self):
        self.assertIsNone(evaluator_probe.parse_nix_version("nix 2.18.1\n"))
        gate = evaluator_probe.stock_nix_gate("nix (Nix) 2.25.0\n")
        self.assertFalse(gate["ok"])
        self.assertEqual(gate["blocker"]["id"], "stock-nix-too-old")


class PlatformTests(unittest.TestCase):
    def test_maps_native_systems(self):
        cases = [
            ("arm64", "Darwin", "aarch64-darwin"),
            ("aarch64", "Linux", "aarch64-linux"),
            ("x86_64", "Linux", "x86_64-linux"),
        ]
        for machine, os_name, expected in cases:
            with self.subTest(machine=machine, os_name=os_name):
                self.assertEqual(
                    evaluator_probe.detect_system(machine, os_name), expected
                )

    def test_runner_availability_matches_designated_arm_linux(self):
        blocked = evaluator_probe.runner_report("aarch64-darwin", "arm64")
        available = evaluator_probe.runner_report("aarch64-linux", "aarch64")
        x86 = evaluator_probe.runner_report("x86_64-linux", "x86_64")
        self.assertFalse(blocked["native"])
        self.assertEqual(blocked["status"], "blocked")
        self.assertEqual(blocked["designatedRunner"], "ubuntu-24.04-arm")
        self.assertEqual(blocked["designatedShell"], "native aarch64-linux shell")
        self.assertEqual(blocked["blocker"]["id"], "native-arm-linux-runner")
        self.assertTrue(available["native"])
        self.assertEqual(available["status"], "available")
        self.assertIsNone(available["blocker"])
        self.assertFalse(x86["native"])
        self.assertEqual(x86["status"], "blocked")


class LockTests(unittest.TestCase):
    def test_effective_lock_equality(self):
        reordered = {
            "version": ROOT_LOCK["version"],
            "root": ROOT_LOCK["root"],
            "nodes": {
                "root": ROOT_LOCK["nodes"]["root"],
                "b": ROOT_LOCK["nodes"]["b"],
                "a": ROOT_LOCK["nodes"]["a"],
            },
        }
        self.assertTrue(evaluator_probe.locks_equal(ROOT_LOCK, reordered))
        changed = clone(ROOT_LOCK)
        changed["nodes"]["b"]["locked"]["path"] = "../c"
        self.assertFalse(evaluator_probe.locks_equal(changed, ROOT_LOCK))

    def test_root_lock_shape_requires_root_and_sibling_edges(self):
        self.assertEqual(evaluator_probe.root_lock_shape_errors(ROOT_LOCK), [])
        changed = clone(ROOT_LOCK)
        changed["nodes"]["b"]["locked"]["path"] = "../c"
        self.assertTrue(evaluator_probe.root_lock_shape_errors(changed))
        changed = clone(ROOT_LOCK)
        del changed["nodes"]["b"]["parent"]
        self.assertTrue(evaluator_probe.root_lock_shape_errors(changed))

    def test_area_lock_shape_requires_sibling_edge(self):
        self.assertEqual(evaluator_probe.area_lock_shape_errors(AREA_LOCK), [])
        changed = clone(AREA_LOCK)
        changed["nodes"]["b"]["locked"]["path"] = "./b"
        self.assertTrue(evaluator_probe.area_lock_shape_errors(changed))

    def test_stale_lock_detected_from_warning_or_effective_drift(self):
        detected, reason = evaluator_probe.stale_lock_detected(
            metadata_result(
                stdout={"locks": ROOT_LOCK},
                stderr="warning: not writing modified lock file of flake 'x'",
            ),
            ROOT_LOCK,
        )
        self.assertTrue(detected)
        self.assertIn("out-of-date", reason)

        changed = clone(ROOT_LOCK)
        del changed["nodes"]["a"]
        del changed["nodes"]["root"]["inputs"]["a"]
        detected, reason = evaluator_probe.stale_lock_detected(
            metadata_result(stdout={"locks": ROOT_LOCK}), changed
        )
        self.assertTrue(detected)
        self.assertIn("differs", reason)

        detected, reason = evaluator_probe.stale_lock_detected(
            metadata_result(returncode=1), ROOT_LOCK
        )
        self.assertTrue(detected)
        self.assertIn("rejected", reason)

        detected, reason = evaluator_probe.stale_lock_detected(
            metadata_result(returncode=None), ROOT_LOCK
        )
        self.assertFalse(detected)
        self.assertIn("complete", reason)

    def test_clean_lock_is_not_stale(self):
        detected, reason = evaluator_probe.stale_lock_detected(
            metadata_result(stdout={"locks": ROOT_LOCK}), ROOT_LOCK
        )
        self.assertFalse(detected)
        self.assertIn("matches", reason)


class StatusTests(unittest.TestCase):
    def test_overall_status_separates_failures_and_blockers(self):
        self.assertEqual(
            evaluator_probe.overall_status([{"status": "pass"}], []), "pass"
        )
        self.assertEqual(
            evaluator_probe.overall_status(
                [{"status": "pass"}], [{"id": "blocked"}]
            ),
            "blocked",
        )
        self.assertEqual(
            evaluator_probe.overall_status(
                [{"status": "fail"}], [{"id": "blocked"}]
            ),
            "fail",
        )
        self.assertEqual(
            evaluator_probe.overall_status([], [{"id": "blocked"}]), "blocked"
        )


class CleanupTests(unittest.TestCase):
    def test_remove_workdir_clears_read_only_store(self):
        with tempfile.TemporaryDirectory() as parent:
            base = pathlib.Path(parent) / "flake-layout-probe-readonly"
            store = base / "store" / "hash"
            store.mkdir(parents=True)
            (store / "payload").write_text("x")
            (store / "payload").chmod(0o444)
            store.chmod(0o555)
            evaluator_probe.remove_workdir(base)
            self.assertFalse(base.exists())


class ProbeContextTests(unittest.TestCase):
    def run_check(self, check, effective):
        with tempfile.TemporaryDirectory() as workdir:
            lock = pathlib.Path(workdir) / "flake.lock"
            lock.write_text(json.dumps(AREA_LOCK))
            with mock.patch.object(
                    evaluator_probe, "run_metadata",
                    return_value=metadata_result(stdout={"locks": effective})), \
                    mock.patch.object(
                        evaluator_probe, "run_eval",
                        return_value=metadata_result(
                            stdout=evaluator_probe.BASELINE_VALUE)):
                return check("case", "nix", "store", {}, pathlib.Path(workdir),
                             ".", lock)

    def test_check_clean_context_distinguishes_match_and_drift(self):
        clean = self.run_check(
            lambda *args: evaluator_probe.check_clean_context(
                *args, evaluator_probe.area_lock_shape_errors,
                evaluator_probe.BASELINE_VALUE),
            AREA_LOCK)
        drifted = clone(AREA_LOCK)
        drifted["nodes"]["b"]["locked"]["path"] = "../c"
        drift = self.run_check(
            lambda *args: evaluator_probe.check_clean_context(
                *args, evaluator_probe.area_lock_shape_errors,
                evaluator_probe.BASELINE_VALUE),
            drifted)
        self.assertEqual(clean["status"], "pass")
        self.assertEqual(drift["status"], "fail")
        self.assertIn("differs", drift["message"])


class CliGateTests(unittest.TestCase):
    def run_probe(self, nix_path):
        return subprocess.run(
            [
                sys.executable,
                str(HERE / "evaluator_probe.py"),
                "--nix",
                str(nix_path),
                "--json",
            ],
            capture_output=True,
            text=True,
        )

    def test_blocked_gates_never_report_a_pass(self):
        with tempfile.TemporaryDirectory() as workdir:
            lix = pathlib.Path(workdir) / "lix"
            lix.write_text("#!/bin/sh\necho 'nix (Lix, like Nix) 2.95.4'\n")
            old = pathlib.Path(workdir) / "old"
            old.write_text("#!/bin/sh\necho 'nix (Nix) 2.25.0'\n")
            lix.chmod(0o755)
            old.chmod(0o755)
            cases = [
                ("/nonexistent/nix", "stock-nix-unavailable"),
                (lix, "stock-nix-not-stock"),
                (old, "stock-nix-too-old"),
            ]
            for nix_path, expected in cases:
                with self.subTest(blocker=expected):
                    result = self.run_probe(nix_path)
                    report = json.loads(result.stdout)
                    self.assertEqual(result.returncode, 2)
                    self.assertEqual(report["status"], "blocked")
                    self.assertIn(
                        expected, [entry["id"] for entry in report["blockers"]]
                    )
                    self.assertEqual(report["cases"], [])


if __name__ == "__main__":
    unittest.main()
