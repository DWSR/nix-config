#!/usr/bin/env python3
"""Offline tests for scripts/flake-scope.py.

The fixtures are synthetic area repositories: a root lock registering
`area-packages` and `area-home-base`, their area locks, manifests, and a
Dependabot policy. Cases mutate one fact at a time so every failure names the
owner and dependency it detected.
"""

import importlib.util
import json
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parents[1]
SCRIPT = REPO / "scripts" / "flake-scope.py"
FIXTURES = HERE / "fixtures" / "scope"
DISTINCT_PINS = ("nixpkgs-image", "rsync34", "nix-stock")
NIXTEST_PIN = {
    "type": "gitlab",
    "owner": "TECHNOFAB",
    "repo": "nixtest",
    "rev": "c4ab29d7964ac1fabca4960aad12fe8c71242077",
    "dir": "lib",
    "narHash": "sha256-eDCb7LSqUC7Dg6wur1AWetVeTen9RWC0v/Cz4dTY44g=",
}
FINAL_AREAS = (
    "agentmemory",
    "audiomxd-governor",
    "builders",
    "fabro",
    "fabro-vm",
    "fly",
    "home-base",
    "litellm",
    "macos-desktop",
    "mcp",
    "nixvim",
    "opencode",
    "packages",
    "pi",
    "rex",
    "sdd",
    "sqlite-backup",
)


def load_module():
    spec = importlib.util.spec_from_file_location("flake_scope", SCRIPT)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


SCOPE = load_module()


def load(path):
    return json.loads(pathlib.Path(path).read_text())


def save(path, value):
    pathlib.Path(path).write_text(json.dumps(value, indent=2) + "\n")


class FlakeScopeTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.repo = pathlib.Path(self.tmp.name) / "repo"
        shutil.copytree(FIXTURES / "repo", self.repo)
        self.checks = load(FIXTURES / "checks.json")
        self.dag = load(FIXTURES / "dag.json")

    def validate(self, checks=None, dag=None, dependabot=None, policy=None):
        return SCOPE.validate_repo(self.repo, checks=self.checks if checks is None else checks,
                                   dag=self.dag if dag is None else dag, dependabot=dependabot,
                                   policy=policy)

    def root_lock(self):
        return load(self.repo / "flake.lock")

    def area_lock(self, area):
        return load(self.repo / "flakes" / area / "flake.lock")

    def save_root_lock(self, lock):
        save(self.repo / "flake.lock", lock)

    def save_area_lock(self, area, lock):
        save(self.repo / "flakes" / area / "flake.lock", lock)

    def area_json(self, area):
        return load(self.repo / "flakes" / area / "area.json")

    def save_area_json(self, area, manifest):
        save(self.repo / "flakes" / area / "area.json", manifest)

    def failures(self, report):
        return "\n".join(report["failures"])

    def assert_failure_names(self, report, *needles):
        text = self.failures(report)
        for needle in needles:
            self.assertIn(needle, text)
        self.assertEqual(report["status"], "fail")

    def add_nixtest_pin(self):
        """Give the fixture repo a composed root `nixtest` pin on `packages`."""
        original = {key: value for key, value in NIXTEST_PIN.items() if key != "narHash"}
        root = self.root_lock()
        root["nodes"]["nixtest"] = {"locked": dict(NIXTEST_PIN), "original": dict(original)}
        root["nodes"][root["root"]]["inputs"]["nixtest"] = "nixtest"
        root["nodes"]["area-packages"]["inputs"]["nixtest"] = ["nixtest"]
        self.save_root_lock(root)
        area = self.area_lock("packages")
        area["nodes"]["nixtest"] = {"locked": dict(NIXTEST_PIN), "original": dict(original)}
        area["nodes"][area["root"]]["inputs"]["nixtest"] = "nixtest"
        self.save_area_lock("packages", area)

    def write_fly_fixture(self, identity, capture="../../.."):
        fixture = self.repo / "tests" / "fly-app" / "fixture"
        fixture.mkdir(parents=True, exist_ok=True)
        save(fixture / "flake.lock", {
            "nodes": {
                "root": {"inputs": {"repo": "repo"}},
                "repo": {"locked": {"type": "path", "path": capture},
                         "original": {"type": "path", "path": capture}, "parent": []},
                "nixtest": {"locked": dict(identity),
                            "original": {key: value for key, value in identity.items()
                                          if key != "narHash"}},
            },
            "root": "root",
        })

    def test_fixture_repo_passes_and_registers_both_areas(self):
        report = self.validate()
        self.assertEqual(report["status"], "pass", self.failures(report))
        self.assertEqual(report["failures"], [])
        self.assertEqual([area["id"] for area in report["areas"]], ["home-base", "packages"])
        self.assertTrue(all(area["registered"] for area in report["areas"]))
        self.assertEqual(report["checked"]["locks"], 2)
        self.assertEqual(report["checked"]["manifests"], 2)

    def test_distinct_pins_pass_but_shared_drift_still_fails(self):
        root, area = self.root_lock(), self.area_lock("packages")
        for name in DISTINCT_PINS:
            self.assertNotEqual(SCOPE.resolve_input(area, "root", name)["identity"],
                                SCOPE.resolve_input(root, "root", name)["identity"], name)
            self.assertFalse([error for error in SCOPE.shared_pin_errors("packages", area, root)
                              if f"'{name}'" in error], name)
        self.assertNotEqual(SCOPE.resolve_input(area, "upstream", "nixpkgs")["identity"],
                            SCOPE.resolve_input(root, "root", "nixpkgs")["identity"])
        report = self.validate()
        self.assertEqual(report["status"], "pass", self.failures(report))
        self.assertNotEqual(
            SCOPE.resolve_input(root, "area-packages", "nix-stock")["identity"],
            SCOPE.resolve_input(root, "root", "nix-stock")["identity"])
        self.assertFalse([error for error in SCOPE.composed_shared_pin_errors(
            "packages", root, "area-packages") if "'nix-stock'" in error])
        area["nodes"]["nixpkgs"]["locked"]["rev"] = "standalone-drift-rev"
        self.assertTrue(any("'nixpkgs'" in error and "drift" in error
                            for error in SCOPE.shared_pin_errors("packages", area, root)))

    def test_shared_pin_drift_fails_with_owner_and_dependency(self):
        lock = self.area_lock("packages")
        lock["nodes"]["nixpkgs"]["locked"]["rev"] = "standalone-drift-rev"
        lock["nodes"]["nixpkgs"]["locked"]["narHash"] = "sha256-standalone-drift"
        self.save_area_lock("packages", lock)
        self.assert_failure_names(self.validate(), "packages", "'nixpkgs'", "drift")

    def test_composed_shared_pin_drift_fails_with_owner_and_dependency(self):
        lock = self.root_lock()
        lock["nodes"]["area-packages"]["inputs"]["nixpkgs"] = "nixpkgs_2"
        self.save_root_lock(lock)
        self.assert_failure_names(self.validate(), "packages", "'nixpkgs'", "drift")

    def test_shared_pin_dir_drift_fails_with_owner_and_pin(self):
        root, area = self.root_lock(), self.area_lock("packages")
        original = {key: value for key, value in NIXTEST_PIN.items() if key != "narHash"}
        for lock in (root, area):
            lock["nodes"]["nixtest"] = {"locked": dict(NIXTEST_PIN),
                                         "original": dict(original)}
            lock["nodes"][lock["root"]]["inputs"]["nixtest"] = "nixtest"
        self.assertEqual(SCOPE.shared_pin_errors("packages", area, root), [])
        area["nodes"]["nixtest"]["locked"]["dir"] = "lsp"
        standalone = SCOPE.resolve_input(area, "root", "nixtest")["identity"]
        root_pin = SCOPE.resolve_input(root, "root", "nixtest")["identity"]
        self.assertEqual(
            {key: value for key, value in standalone.items() if key != "dir"},
            {key: value for key, value in root_pin.items() if key != "dir"},
        )
        errors = SCOPE.shared_pin_errors("packages", area, root)
        self.assertTrue(
            any("packages" in error and "'nixtest'" in error and "drift" in error
                for error in errors), errors)
        self.assertIn("dir=lsp", "\n".join(errors))

    def test_composed_shared_pin_dir_drift_fails_with_owner_and_pin(self):
        root = self.root_lock()
        for node in ("nixtest", "nixtest_2"):
            root["nodes"][node] = {"locked": dict(NIXTEST_PIN),
                                   "original": {key: value
                                                for key, value in NIXTEST_PIN.items()
                                                if key != "narHash"}}
        root["nodes"]["root"]["inputs"]["nixtest"] = "nixtest"
        root["nodes"]["area-packages"]["inputs"]["nixtest"] = "nixtest_2"
        self.assertEqual(
            SCOPE.composed_shared_pin_errors("packages", root, "area-packages"), [])
        root["nodes"]["nixtest_2"]["locked"]["dir"] = "lsp"
        errors = SCOPE.composed_shared_pin_errors("packages", root, "area-packages")
        self.assertTrue(
            any("packages" in error and "'nixtest'" in error and "drift" in error
                for error in errors), errors)
        self.assertIn("dir=lsp", "\n".join(errors))

    def test_nixtest_pin_drift_fails_by_owner_and_pin(self):
        self.add_nixtest_pin()
        self.write_fly_fixture(NIXTEST_PIN)
        report = self.validate()
        self.assertEqual(report["status"], "pass", self.failures(report))
        by_area = {entry["id"]: entry for entry in report["areas"]}
        self.assertEqual(by_area["packages"]["nixtest"], NIXTEST_PIN)
        self.assertIsNone(by_area["home-base"]["nixtest"])
        self.assertEqual(report["flyFixture"]["identity"], NIXTEST_PIN)
        self.assertEqual(report["flyFixture"]["capture"], "../../..")
        self.assertTrue(report["flyFixture"]["path"].endswith(
            "tests/fly-app/fixture/flake.lock"))
        area = self.area_lock("packages")
        area["nodes"]["nixtest"]["locked"]["rev"] = "standalone-drift-rev"
        self.save_area_lock("packages", area)
        self.assert_failure_names(self.validate(), "packages", "'nixtest'", "drift")

    def test_missing_nixtest_follows_edge_fails_by_name(self):
        self.add_nixtest_pin()
        self.write_fly_fixture(NIXTEST_PIN)
        report = self.validate()
        self.assertEqual(report["status"], "pass", self.failures(report))
        root = self.root_lock()
        del root["nodes"]["area-packages"]["inputs"]["nixtest"]
        self.save_root_lock(root)
        self.assert_failure_names(self.validate(), "packages", "follow", "nixtest")

    def test_fly_fixture_identity_drift_fails_by_name(self):
        self.add_nixtest_pin()
        drifted = dict(NIXTEST_PIN, rev="fixture-drift-rev")
        self.write_fly_fixture(drifted)
        self.assert_failure_names(self.validate(), "tests/fly-app/fixture/flake.lock", "drift")

    def test_fly_fixture_must_capture_the_full_source_tree(self):
        self.add_nixtest_pin()
        self.write_fly_fixture(NIXTEST_PIN, capture="../..")
        self.assert_failure_names(self.validate(), "tests/fly-app/fixture/flake.lock",
                                  "full source")

    def test_missing_pin_fails_by_name(self):
        lock = self.area_lock("packages")
        del lock["nodes"]["nixpkgs"]
        self.save_area_lock("packages", lock)
        self.assert_failure_names(self.validate(), "missing pin", "nixpkgs")

    def test_dependency_on_root_fails_with_owner_and_dependency(self):
        lock = self.area_lock("packages")
        lock["nodes"]["root-path"] = {"locked": {"type": "path", "path": "../.."},
                                      "original": {"type": "path", "path": "../.."}, "parent": []}
        lock["nodes"]["root"]["inputs"]["root"] = "root-path"
        self.save_area_lock("packages", lock)
        self.assert_failure_names(self.validate(), "packages", "depends on root", "reversed")

    def test_absolute_local_path_fails_with_owner_input_and_path(self):
        lock = self.area_lock("packages")
        absolute = str(self.repo.resolve())
        lock["nodes"]["checkout"] = {"locked": {"type": "path", "path": absolute},
                                     "original": {"type": "path", "path": absolute},
                                     "parent": []}
        lock["nodes"]["root"]["inputs"]["checkout"] = "checkout"
        self.save_area_lock("packages", lock)
        self.assert_failure_names(self.validate(), "packages", "'checkout'", absolute)

    def test_ambiguous_local_edge_fails_by_name(self):
        lock = self.area_lock("home-base")
        lock["nodes"]["packages"]["parent"] = ["wrong-parent"]
        self.save_area_lock("home-base", lock)
        self.assert_failure_names(self.validate(), "ambiguous local edge", "home-base", "packages")

    def test_reversed_dag_edge_fails_with_owner_and_dependency(self):
        lock = self.area_lock("packages")
        lock["nodes"]["home-base"] = {"locked": {"type": "path", "path": "../home-base"},
                                      "original": {"type": "path", "path": "../home-base"},
                                      "parent": []}
        lock["nodes"]["root"]["inputs"]["home-base"] = "home-base"
        self.save_area_lock("packages", lock)
        self.assert_failure_names(self.validate(), "packages", "home-base",
                                  "reverses the declared DAG")

    def test_undeclared_sibling_edge_fails_with_owner_and_dependency(self):
        lock = self.area_lock("packages")
        lock["nodes"]["home-base"] = {"locked": {"type": "path", "path": "../home-base"},
                                      "original": {"type": "path", "path": "../home-base"},
                                      "parent": []}
        lock["nodes"]["root"]["inputs"]["home-base"] = "home-base"
        self.save_area_lock("packages", lock)
        self.assert_failure_names(self.validate(dag={}), "packages", "home-base", "not a declared")

    def test_unregistered_production_area_fails_by_name(self):
        shutil.copytree(self.repo / "flakes" / "packages", self.repo / "flakes" / "orphan")
        self.save_area_json("orphan", {"id": "orphan", "systems": ["aarch64-darwin"]})
        self.assert_failure_names(self.validate(), "orphan", "unregistered production area")

    def test_registered_area_without_manifest_fails_by_name(self):
        (self.repo / "flakes" / "home-base" / "area.json").unlink()
        self.assert_failure_names(self.validate(), "home-base",
                                  "no flakes/home-base/area.json manifest")

    def test_missing_manifest_registration_fails_by_name(self):
        dependabot = self.repo / ".github" / "dependabot.yml"
        dependabot.write_text(dependabot.read_text().replace("      - /flakes/home-base\n", ""))
        self.assert_failure_names(self.validate(), "home-base", "Dependabot", "not covered")

    def test_cooldown_below_the_age_policy_fails(self):
        dependabot = self.repo / ".github" / "dependabot.yml"
        dependabot.write_text(dependabot.read_text().replace("default-days: 7", "default-days: 3"))
        self.assert_failure_names(self.validate(), "cools down for 3 days", "expected at least 7")

    def test_declared_system_without_checks_fails_by_name(self):
        checks = json.loads(json.dumps(self.checks))
        del checks["home-base"]["aarch64-linux"]
        self.assert_failure_names(self.validate(checks=checks), "home-base", "aarch64-linux",
                                  "no checks")

    def test_checks_on_an_undeclared_system_fail_by_name(self):
        checks = json.loads(json.dumps(self.checks))
        checks["home-base"]["x86_64-darwin"] = ["shell-render"]
        self.assert_failure_names(self.validate(checks=checks), "home-base", "x86_64-darwin",
                                  "does not declare")

    def test_unsupported_system_fails_by_name(self):
        manifest = self.area_json("home-base")
        manifest["systems"].append("riscv64-linux")
        self.save_area_json("home-base", manifest)
        self.assert_failure_names(self.validate(), "home-base", "unsupported system",
                                  "riscv64-linux")

    def test_empty_system_set_fails_by_name(self):
        manifest = self.area_json("home-base")
        manifest["systems"] = []
        self.save_area_json("home-base", manifest)
        self.assert_failure_names(self.validate(), "home-base", "nonempty")

    def test_area_id_must_match_directory(self):
        manifest = self.area_json("packages")
        manifest["id"] = "wrong"
        self.save_area_json("packages", manifest)
        self.assert_failure_names(self.validate(), "packages", "wrong")

    def test_registered_input_path_must_match_directory(self):
        lock = self.root_lock()
        lock["nodes"]["area-packages"]["locked"]["path"] = "./flakes/other"
        lock["nodes"]["area-packages"]["original"]["path"] = "./flakes/other"
        self.save_root_lock(lock)
        self.assert_failure_names(self.validate(), "area-packages", "flakes/packages")

    def test_missing_checks_inventory_is_not_a_pass(self):
        self.assert_failure_names(self.validate(checks={}), "no checks inventory", "packages")

    def test_cli_validate_current_repo_passes_with_registered_areas(self):
        packages = ["overlay-metadata"]
        home_base = ["shell-render"]
        nixvim = [
            "nixvim-config-fixture",
            "nixvim-integration-fixture",
            "nixvim-smoke-fixture",
            "nixvim-textobjects-keymaps-fixture",
        ]
        macos_desktop_darwin = [
            "deskflow-render",
            "hammerspoon-annotations",
            "hammerspoon-brightness-ac-semantic",
            "hammerspoon-caffeinate-semantic",
            "hammerspoon-config-semantic",
            "hammerspoon-config-semantic-rejects-bogus",
            "hammerspoon-deskflow-watchdog-render",
            "hammerspoon-deskflow-watchdog-semantic",
            "hammerspoon-deskflow-watchdog-tests",
            "hammerspoon-keybindings",
            "hammerspoon-package",
            "hammerspoon-timezone-menubar-semantic",
            "hammerspoon-timezone-menubar-tests",
        ]
        macos_desktop_linux = ["deskflow-render", "hammerspoon-keybindings"]
        sqlite_backup_darwin = ["litestream-runtime-pin", "sqlite-backup-cli", "sqlite-backup-tests"]
        sqlite_backup_x86 = ["sqlite-backup-cli", "sqlite-backup-tests"]
        sqlite_backup_linux = ["litestream-runtime-pin", "sqlite-backup-cli"]
        mcp_darwin = [
            "github-mcp-server",
            "mcp-packages",
            "git-mcp-fixture",
            "gh-stack-mcp-fixture",
            "grep-app-mcp-fixture",
            "ast-grep-mcp-fixture",
            "mcp-sops-bridge-fixture",
        ]
        mcp_x86 = [
            "github-mcp-server",
            "mcp-packages",
            "git-mcp-fixture",
            "grep-app-mcp-fixture",
            "ast-grep-mcp-fixture",
            "mcp-sops-bridge-fixture",
        ]
        mcp_linux = [
            "github-mcp-server",
            "mcp-packages",
            "grep-app-mcp-fixture",
            "ast-grep-mcp-fixture",
        ]
        sdd_checks = ["kiro-spec-cli", "sdd-packages"]
        pi_checks = ["pi-module-fixture", "pi-packages-fixture"]
        builders_checks = ["nixtest-builder-roles", "nixtest-lima-vm"]
        fabro_checks = ["fabro-tailscale-reconcile", "nixtest-fabro-service"]
        fabro_vm_checks = [
            "boot-image-fixture",
            "fabro-service-fixture",
            "iii-packages",
            "sandbox-loader-fixture",
            "sandbox-pin-fixture",
            "sandbox-rules-fixture",
        ]
        opencode_darwin = [
            "opencode-cost-diagnosis-tests",
            "opencode-nono-audit-tests",
            "opencode-nono-audit-validate-check",
            "opencode-nono-fixture",
            "opencode-nono-validate-check",
            "opencode-turn-timestamps-package",
            "opencode-turn-timestamps-tests",
            "opencode-web-fixture",
            "rtk-opencode-fixture",
            "rtk-opencode-validate-check",
            "session-compaction-tests",
            "subagent-context-budget-tests",
        ]
        opencode_x86 = [
            "opencode-cost-diagnosis-tests",
            "opencode-nono-audit-tests",
            "opencode-nono-audit-validate-check",
            "opencode-turn-timestamps-tests",
            "opencode-web-fixture",
            "rtk-opencode-fixture",
            "rtk-opencode-validate-check",
            "session-compaction-tests",
            "subagent-context-budget-tests",
        ]
        opencode_linux = [
            "opencode-cost-diagnosis-tests",
            "opencode-nono-audit-tests",
            "opencode-nono-audit-validate-check",
            "opencode-turn-timestamps-package",
            "opencode-turn-timestamps-tests",
            "opencode-web-fixture",
            "rtk-opencode-fixture",
            "rtk-opencode-validate-check",
            "session-compaction-tests",
            "subagent-context-budget-tests",
        ]
        litellm_darwin = [
            "litellm-affinity-bridge-fixture",
            "litellm-catalog-fixture",
            "litellm-gateway-fixture",
            "litellm-home-manager-fixture",
        ]
        litellm_x86 = litellm_darwin[:3]
        litellm_linux = litellm_darwin + ["litellm-package-provenance"]
        agentmemory_checks = [
            "agentmemory-importer-fixture",
            "agentmemory-module-fixture",
            "agentmemory-package-fixture",
        ]
        inventories = {
            "checks": {
                "agentmemory": {
                    "aarch64-darwin": agentmemory_checks,
                    "x86_64-darwin": agentmemory_checks,
                },
                "audiomxd-governor": {"aarch64-darwin": ["audiomxd-governor"]},
                "builders": {
                    "aarch64-darwin": builders_checks,
                    "aarch64-linux": builders_checks,
                },
                "fabro": {
                    "aarch64-darwin": fabro_checks,
                    "aarch64-linux": fabro_checks,
                    "x86_64-darwin": fabro_checks,
                },
                "fabro-vm": {
                    "aarch64-darwin": fabro_vm_checks,
                    "aarch64-linux": fabro_vm_checks,
                },
                "opencode": {
                    "aarch64-darwin": opencode_darwin,
                    "aarch64-linux": opencode_linux,
                    "x86_64-darwin": opencode_x86,
                },
                "fly": {"aarch64-linux": ["fly-app-image", "fly-app-module"]},
                "home-base": {
                    "aarch64-darwin": home_base,
                    "aarch64-linux": home_base,
                    "x86_64-darwin": home_base,
                },
                "nixvim": {
                    "aarch64-darwin": nixvim,
                    "aarch64-linux": nixvim,
                    "x86_64-darwin": nixvim,
                },
                "macos-desktop": {
                    "aarch64-darwin": macos_desktop_darwin,
                    "aarch64-linux": macos_desktop_linux,
                    "x86_64-darwin": macos_desktop_darwin,
                },
                "sqlite-backup": {
                    "aarch64-darwin": sqlite_backup_darwin,
                    "aarch64-linux": sqlite_backup_linux,
                    "x86_64-darwin": sqlite_backup_x86,
                },
                "mcp": {
                    "aarch64-darwin": mcp_darwin,
                    "aarch64-linux": mcp_linux,
                    "x86_64-darwin": mcp_x86,
                },
                "sdd": {
                    "aarch64-darwin": sdd_checks,
                    "aarch64-linux": sdd_checks,
                    "x86_64-darwin": sdd_checks,
                },
                "pi": {
                    "aarch64-darwin": pi_checks,
                    "aarch64-linux": pi_checks,
                    "x86_64-darwin": pi_checks,
                },
                "litellm": {
                    "aarch64-darwin": litellm_darwin,
                    "aarch64-linux": litellm_linux,
                    "x86_64-darwin": litellm_x86,
                },
                "packages": {
                    "aarch64-darwin": packages,
                    "aarch64-linux": packages,
                    "x86_64-darwin": packages,
                },
                "rex": {
                    "aarch64-darwin": ["rex-app", "rex-skill"],
                    "aarch64-linux": ["rex-skill"],
                },
            },
            "dag": {
                "agentmemory": ["packages"],
                "audiomxd-governor": [],
                "builders": ["packages"],
                "fabro": ["packages"],
                "fabro-vm": ["packages"],
                "fly": [],
                "home-base": ["packages"],
                "litellm": ["packages"],
                "macos-desktop": [],
                "nixvim": ["packages"],
                "mcp": ["packages"],
                "opencode": ["packages"],
                "packages": [],
                "pi": ["packages", "sdd"],
                "rex": [],
                "sdd": ["packages"],
                "sqlite-backup": ["packages"],
            },
        }
        with tempfile.TemporaryDirectory() as workdir:
            paths = {}
            for name, payload in inventories.items():
                paths[name] = pathlib.Path(workdir) / (name + ".json")
                paths[name].write_text(json.dumps(payload))
            result = subprocess.run(
                [sys.executable, str(SCRIPT), "validate", "--root", str(REPO),
                 "--checks", str(paths["checks"]), "--dag", str(paths["dag"]), "--json"],
                capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        self.assertEqual(report["status"], "pass", report["failures"])
        self.assertEqual([area["id"] for area in report["areas"]], list(FINAL_AREAS))
        self.assertEqual(report["checked"]["locks"], len(FINAL_AREAS))
        self.assertEqual(report["checked"]["manifests"], len(FINAL_AREAS))
        self.assertEqual(report["failures"], [])

    def test_cli_validate_fixture_fails_by_name_with_json_report(self):
        lock = self.area_lock("packages")
        lock["nodes"]["nixpkgs"]["locked"]["rev"] = "cli-drift-rev"
        self.save_area_lock("packages", lock)
        result = subprocess.run([sys.executable, str(SCRIPT), "validate", "--root", str(self.repo),
                                 "--checks", str(FIXTURES / "checks.json"),
                                 "--dag", str(FIXTURES / "dag.json"), "--json"],
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, 1, result.stderr)
        report = json.loads(result.stdout)
        self.assertEqual(report["status"], "fail")
        self.assertTrue(any("packages" in failure and "nixpkgs" in failure
                            for failure in report["failures"]))

    def test_x86_64_darwin_exception_names_the_missing_lane_without_a_pass(self):
        report = SCOPE.matrix_rows(self.repo, checks=self.checks, dag=self.dag)
        self.assertEqual(report["status"], "pass", self.failures(report))
        self.assertEqual([note["system"] for note in report["exceptions"]], ["x86_64-darwin"])
        reason = report["exceptions"][0]["reason"]
        self.assertIn("no x86_64-darwin lane", reason)
        self.assertIn("not built or reported as passed", reason)
        self.assertNotIn("root evaluation lane covers", reason)
        self.assertNotIn("area pass", reason)

    def test_matrix_area_filter_keeps_full_inventory_validation(self):
        report = SCOPE.matrix_rows(self.repo, checks=self.checks, dag=self.dag)
        filtered = SCOPE.filter_matrix_report(report, ["home-base"])
        self.assertEqual({row["area"] for row in filtered["include"]}, {"home-base"})
        self.assertEqual(filtered["selection"], {"areas": ["home-base"], "rows": 2})
        with self.assertRaises(ValueError):
            SCOPE.filter_matrix_report(report, ["ghost"])

        lock = self.area_lock("home-base")
        lock["nodes"]["nixpkgs"]["locked"]["rev"] = "unselected-drift-rev"
        self.save_area_lock("home-base", lock)
        result = subprocess.run(
            [sys.executable, str(SCRIPT), "matrix", "--root", str(self.repo),
             "--checks", str(FIXTURES / "checks.json"),
             "--dag", str(FIXTURES / "dag.json"), "--areas", "packages", "--json"],
            capture_output=True, text=True)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("home-base", result.stderr)
        self.assertEqual(json.loads(result.stdout)["include"], [])

    def test_policy_omits_a_declared_system_row(self):
        policy = {
            "schemaVersion": 1,
            "areas": {
                "home-base": {
                    "systems": {
                        "aarch64-darwin": {
                            "run": False,
                            "coverage": "root home-base checks cover the Darwin host",
                        }
                    }
                }
            },
        }
        report = SCOPE.matrix_rows(self.repo, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(report["status"], "pass", self.failures(report))
        rows = {(row["area"], row["system"]) for row in report["include"]}
        self.assertNotIn(("home-base", "aarch64-darwin"), rows)
        self.assertIn(("home-base", "aarch64-linux"), rows)
        self.assertIn(("packages", "aarch64-darwin"), rows)
        self.assertEqual(report["policy"]["omissions"][0]["kind"], "system")
        self.assertEqual(report["policy"]["omissions"][0]["area"], "home-base")
        self.assertIn("Darwin host", report["policy"]["omissions"][0]["coverage"])

    def test_policy_restricts_a_row_to_a_named_subset(self):
        checks = json.loads(json.dumps(self.checks))
        checks["home-base"]["aarch64-darwin"].append("extra-check")
        policy = {
            "schemaVersion": 1,
            "areas": {
                "home-base": {
                    "checks": {
                        "aarch64-darwin": {
                            "extra-check": {
                                "run": False,
                                "coverage": "the root shell-render check covers this path",
                            }
                        }
                    }
                }
            },
        }
        report = SCOPE.matrix_rows(self.repo, checks=checks, dag=self.dag, policy=policy)
        self.assertEqual(report["status"], "pass", self.failures(report))
        row = next(row for row in report["include"]
                   if row["area"] == "home-base" and row["system"] == "aarch64-darwin")
        self.assertEqual(row["checks"], ["shell-render"])
        self.assertEqual(report["policy"]["omissions"][0]["kind"], "check")
        self.assertEqual(report["policy"]["omissions"][0]["checks"], ["extra-check"])

    def test_policy_conditional_check_stays_in_the_matrix(self):
        checks = json.loads(json.dumps(self.checks))
        checks["home-base"]["aarch64-darwin"].append("extra-check")
        policy = {
            "schemaVersion": 1,
            "areas": {
                "home-base": {
                    "checks": {
                        "aarch64-darwin": {
                            "extra-check": {
                                "run": False,
                                "triggers": ["flakes/home-base/native/**"],
                                "coverage": "native dependency changes and full plans",
                            }
                        }
                    }
                }
            },
        }
        report = SCOPE.matrix_rows(self.repo, checks=checks, dag=self.dag, policy=policy)
        self.assertEqual(report["status"], "pass", self.failures(report))
        row = next(row for row in report["include"]
                   if row["area"] == "home-base" and row["system"] == "aarch64-darwin")
        self.assertIn("extra-check", row["checks"])
        self.assertEqual(report["policy"]["conditional"][0]["check"], "extra-check")
        self.assertEqual(report["policy"]["conditional"][0]["triggers"],
                         ["flakes/home-base/native/**"])

    def test_policy_rejects_unknown_and_incomplete_entries(self):
        cases = [
            ({"schemaVersion": 1, "areas": {"ghost": {}}}, "not a registered area"),
            ({"schemaVersion": 1, "areas": {"home-base": {"systems": {
                "riscv64-linux": {"run": False, "reason": "unsupported"}}}}},
             "not a supported root system"),
            ({"schemaVersion": 1, "areas": {"home-base": {"systems": {
                "x86_64-darwin": {"run": False, "reason": "not declared"}}}}},
             "not declared by the area"),
            ({"schemaVersion": 1, "areas": {"home-base": {"checks": {
                "aarch64-darwin": {"ghost": {"run": False, "coverage": "root"}}}}}},
             "not in the checks inventory"),
            ({"schemaVersion": 1, "areas": {"home-base": {"systems": {
                "aarch64-darwin": {"run": False}}}}},
             "requires a coverage destination or reason"),
            ({"schemaVersion": 1, "areas": {"home-base": {"checks": {
                "aarch64-darwin": {"shell-render": {"run": False, "coverage": "root"}}}}}},
             "has no scheduled checks after policy"),
            ({"schemaVersion": 1, "areas": {"home-base": {"checks": {
                "aarch64-darwin": {"shell-render": {"run": True, "triggers": ["x"]}}}}}},
             "triggers are only allowed for an omitted check"),
            ({"schemaVersion": 1, "areas": {"home-base": {"checks": {
                "aarch64-darwin": {"shell-render": {"run": False, "triggers": 5,
                                                     "coverage": "root"}}}}}},
             "triggers must be a nonempty list"),
            ({"schemaVersion": 1, "areas": {"home-base": {
                "systems": {"aarch64-darwin": {"run": False, "coverage": "root"}},
                "checks": {"aarch64-darwin": {
                    "shell-render": {"run": False, "coverage": "root"}}}}}},
             "omitted at the system level"),
        ]
        for policy, needle in cases:
            with self.subTest(needle=needle):
                report = SCOPE.matrix_rows(self.repo, checks=self.checks, dag=self.dag,
                                           policy=policy)
                self.assertEqual(report["status"], "fail")
                self.assertIn(needle, self.failures(report))

    def test_validate_accepts_a_policy(self):
        policy = {
            "schemaVersion": 1,
            "areas": {
                "home-base": {
                    "systems": {
                        "aarch64-darwin": {"run": False, "coverage": "root checks"}
                    }
                }
            },
        }
        report = self.validate(policy=policy)
        self.assertEqual(report["status"], "pass", self.failures(report))
        bad = {"schemaVersion": 1, "areas": {"ghost": {}}}
        report = self.validate(policy=bad)
        self.assertEqual(report["status"], "fail")
        self.assertIn("ghost", self.failures(report))

    def test_cli_matrix_applies_a_policy(self):
        policy = {
            "schemaVersion": 1,
            "areas": {
                "home-base": {
                    "systems": {
                        "aarch64-darwin": {"run": False, "coverage": "root checks"}
                    }
                }
            },
        }
        with tempfile.TemporaryDirectory() as workdir:
            policy_path = pathlib.Path(workdir) / "policy.json"
            save(policy_path, policy)
            result = subprocess.run(
                [sys.executable, str(SCRIPT), "matrix", "--root", str(self.repo),
                 "--checks", str(FIXTURES / "checks.json"),
                 "--dag", str(FIXTURES / "dag.json"), "--policy", str(policy_path), "--json"],
                capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        rows = {(row["area"], row["system"]) for row in report["include"]}
        self.assertNotIn(("home-base", "aarch64-darwin"), rows)
        self.assertIn(("home-base", "aarch64-linux"), rows)
        self.assertIn("policy omission home-base/aarch64-darwin", result.stderr)

    def test_manifest_coverage_rule_names_every_uncovered_area(self):
        uncovered = ("version: 2\nupdates:\n  - package-ecosystem: nix\n    directory: /\n"
                     "    cooldown:\n      default-days: 7\n")
        errors = SCOPE.manifest_coverage_errors(["fly", "packages"], uncovered)
        self.assertEqual(len(errors), 2)
        self.assertTrue(all("Dependabot" in error for error in errors))
        self.assertTrue(any("fly" in error for error in errors))
        self.assertTrue(any("packages" in error for error in errors))

    def test_nested_lock_manifest_pair_requires_dependabot_coverage(self):
        consumer = self.repo / "flakes" / "packages" / "tests" / "consumer"
        consumer.mkdir(parents=True)
        (consumer / "flake.nix").write_text("{}\n")
        (consumer / "flake.lock").write_text("{}\n")
        self.assert_failure_names(
            self.validate(),
            "lock fixture '/flakes/packages/tests/consumer'",
            "not covered",
        )
        dependabot = self.repo / ".github" / "dependabot.yml"
        dependabot.write_text(dependabot.read_text().replace(
            "      - /flakes/packages\n",
            "      - /flakes/packages\n      - /flakes/packages/tests/consumer\n",
        ))
        report = self.validate()
        self.assertEqual(report["status"], "pass", self.failures(report))


def workflow_area_inventory():
    """Return the reviewed ``AREA_CHECKS``/``AREA_DAG`` inventory from CI."""
    text = (REPO / ".github" / "workflows" / "ci.yml").read_text()
    checks = json.loads(text.split("      AREA_CHECKS: |\n", 1)[1].split("      AREA_DAG: |", 1)[0])
    dag = json.loads(text.split("      AREA_DAG: |\n", 1)[1].split("\n    steps:", 1)[0])
    return checks, dag


def docs_area_rows():
    """Return ``area -> [area, systems, checks, command]`` from the runbook."""
    text = (REPO / "docs" / "flake-layout.md").read_text()
    section = text.split("## Area commands", 1)[1].split("\n## ", 1)[0]
    rows = {}
    for line in section.splitlines():
        if not line.startswith("| `"):
            continue
        cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
        if len(cells) != 4:
            continue
        rows[cells[0].strip("`")] = cells
    return rows


class FinalRepositoryLayoutTests(unittest.TestCase):
    """Enforce the scoped area layout against the live checkout."""

    @classmethod
    def setUpClass(cls):
        cls.checks, cls.dag = workflow_area_inventory()
        cls.areas = list(FINAL_AREAS)
        cls.manifests = {
            area: load(REPO / "flakes" / area / "area.json") for area in cls.areas
        }
        cls.root_lock = load(REPO / "flake.lock")
        cls.docs = (REPO / "docs" / "flake-layout.md").read_text()
        cls.rows = docs_area_rows()
        cls.baseline = load(REPO / "tests" / "flake-layout" / "baseline.json")

    def test_all_flakes_directories_are_registered_areas(self):
        directories = sorted(path.name for path in (REPO / "flakes").iterdir() if path.is_dir())
        self.assertEqual(directories, self.areas)
        registered, errors = SCOPE.registered_area_inputs(self.root_lock)
        self.assertEqual(errors, [])
        self.assertEqual(sorted(registered), self.areas)
        root_inputs = SCOPE.direct_inputs(self.root_lock)
        self.assertEqual(
            {name for name in root_inputs if name.startswith(SCOPE.AREA_PREFIX)},
            {"area-" + area for area in self.areas},
        )
        for area in self.areas:
            with self.subTest(area=area):
                info = registered[area]
                self.assertEqual(info["input"], "area-" + area)
                self.assertEqual(info["path"], "flakes/" + area)
                self.assertEqual(self.manifests[area]["id"], area)
                for name in ("area.json", "flake.nix", "flake.lock"):
                    self.assertTrue((REPO / "flakes" / area / name).is_file(), name)

    def test_manifest_systems_match_the_reviewed_check_inventory(self):
        self.assertEqual(sorted(self.checks), self.areas)
        self.assertEqual(sorted(self.dag), self.areas)
        for area in self.areas:
            manifest = self.manifests[area]
            with self.subTest(area=area):
                self.assertEqual(sorted(manifest["systems"]), sorted(self.checks[area]))
                self.assertTrue(manifest["systems"])
                for system in manifest["systems"]:
                    self.assertTrue(self.checks[area][system], f"{area} {system}")
        report = SCOPE.validate_repo(REPO, checks=self.checks, dag=self.dag)
        self.assertEqual(report["status"], "pass", "\n".join(report["failures"]))
        self.assertEqual(
            (
                report["checked"]["areas"],
                report["checked"]["registered"],
                report["checked"]["manifests"],
                report["checked"]["locks"],
            ),
            (len(FINAL_AREAS),) * 4,
        )

    def test_area_policy_omits_the_sdd_darwin_row(self):
        policy = load(REPO / ".github" / "ci-area-policy.json")
        self.assertEqual(policy["schemaVersion"], 1)
        self.assertFalse(policy["areas"]["sdd"]["systems"]["aarch64-darwin"]["run"])
        self.assertTrue(policy["areas"]["sdd"]["systems"]["aarch64-darwin"]["coverage"])
        report = SCOPE.validate_repo(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(report["status"], "pass", "\n".join(report["failures"]))
        matrix = SCOPE.matrix_rows(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(matrix["status"], "pass", "\n".join(matrix["failures"]))
        rows = {(row["area"], row["system"]) for row in matrix["include"]}
        self.assertNotIn(("sdd", "aarch64-darwin"), rows)
        self.assertIn(("sdd", "aarch64-linux"), rows)
        self.assertNotIn(("pi", "aarch64-darwin"), rows)
        self.assertIn(("pi", "aarch64-linux"), rows)

    def test_area_policy_omits_the_fabro_darwin_row(self):
        policy = load(REPO / ".github" / "ci-area-policy.json")
        self.assertFalse(policy["areas"]["fabro"]["systems"]["aarch64-darwin"]["run"])
        self.assertTrue(policy["areas"]["fabro"]["systems"]["aarch64-darwin"]["coverage"])
        report = SCOPE.validate_repo(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(report["status"], "pass", "\n".join(report["failures"]))
        matrix = SCOPE.matrix_rows(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(matrix["status"], "pass", "\n".join(matrix["failures"]))
        rows = {(row["area"], row["system"]) for row in matrix["include"]}
        self.assertNotIn(("fabro", "aarch64-darwin"), rows)
        self.assertIn(("fabro", "aarch64-linux"), rows)

    def test_area_policy_omits_the_fabro_vm_darwin_row(self):
        policy = load(REPO / ".github" / "ci-area-policy.json")
        self.assertFalse(policy["areas"]["fabro-vm"]["systems"]["aarch64-darwin"]["run"])
        self.assertTrue(policy["areas"]["fabro-vm"]["systems"]["aarch64-darwin"]["coverage"])
        report = SCOPE.validate_repo(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(report["status"], "pass", "\n".join(report["failures"]))
        matrix = SCOPE.matrix_rows(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(matrix["status"], "pass", "\n".join(matrix["failures"]))
        rows = {(row["area"], row["system"]) for row in matrix["include"]}
        self.assertNotIn(("fabro-vm", "aarch64-darwin"), rows)
        self.assertIn(("fabro-vm", "aarch64-linux"), rows)

    def test_area_policy_omits_the_litellm_darwin_row(self):
        policy = load(REPO / ".github" / "ci-area-policy.json")
        self.assertFalse(policy["areas"]["litellm"]["systems"]["aarch64-darwin"]["run"])
        self.assertTrue(policy["areas"]["litellm"]["systems"]["aarch64-darwin"]["coverage"])
        report = SCOPE.validate_repo(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(report["status"], "pass", "\n".join(report["failures"]))
        matrix = SCOPE.matrix_rows(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(matrix["status"], "pass", "\n".join(matrix["failures"]))
        rows = {(row["area"], row["system"]) for row in matrix["include"]}
        self.assertNotIn(("litellm", "aarch64-darwin"), rows)
        self.assertIn(("litellm", "aarch64-linux"), rows)

    def test_area_policy_omits_the_home_base_darwin_row(self):
        policy = load(REPO / ".github" / "ci-area-policy.json")
        self.assertFalse(policy["areas"]["home-base"]["systems"]["aarch64-darwin"]["run"])
        self.assertTrue(policy["areas"]["home-base"]["systems"]["aarch64-darwin"]["coverage"])
        report = SCOPE.validate_repo(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(report["status"], "pass", "\n".join(report["failures"]))
        matrix = SCOPE.matrix_rows(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(matrix["status"], "pass", "\n".join(matrix["failures"]))
        rows = {(row["area"], row["system"]) for row in matrix["include"]}
        self.assertNotIn(("home-base", "aarch64-darwin"), rows)
        self.assertIn(("home-base", "aarch64-linux"), rows)

    def test_area_policy_omits_the_nixvim_darwin_row(self):
        policy = load(REPO / ".github" / "ci-area-policy.json")
        self.assertFalse(policy["areas"]["nixvim"]["systems"]["aarch64-darwin"]["run"])
        self.assertTrue(policy["areas"]["nixvim"]["systems"]["aarch64-darwin"]["coverage"])
        report = SCOPE.validate_repo(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(report["status"], "pass", "\n".join(report["failures"]))
        matrix = SCOPE.matrix_rows(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(matrix["status"], "pass", "\n".join(matrix["failures"]))
        rows = {(row["area"], row["system"]) for row in matrix["include"]}
        self.assertNotIn(("nixvim", "aarch64-darwin"), rows)
        self.assertIn(("nixvim", "aarch64-linux"), rows)

    def test_area_policy_omits_the_packages_darwin_row(self):
        policy = load(REPO / ".github" / "ci-area-policy.json")
        self.assertFalse(policy["areas"]["packages"]["systems"]["aarch64-darwin"]["run"])
        self.assertTrue(policy["areas"]["packages"]["systems"]["aarch64-darwin"]["coverage"])
        report = SCOPE.validate_repo(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(report["status"], "pass", "\n".join(report["failures"]))
        matrix = SCOPE.matrix_rows(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(matrix["status"], "pass", "\n".join(matrix["failures"]))
        rows = {(row["area"], row["system"]) for row in matrix["include"]}
        self.assertNotIn(("packages", "aarch64-darwin"), rows)
        self.assertIn(("packages", "aarch64-linux"), rows)

    def test_area_policy_omits_the_pi_darwin_row(self):
        policy = load(REPO / ".github" / "ci-area-policy.json")
        self.assertFalse(policy["areas"]["pi"]["systems"]["aarch64-darwin"]["run"])
        self.assertTrue(policy["areas"]["pi"]["systems"]["aarch64-darwin"]["coverage"])
        report = SCOPE.validate_repo(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(report["status"], "pass", "\n".join(report["failures"]))
        matrix = SCOPE.matrix_rows(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(matrix["status"], "pass", "\n".join(matrix["failures"]))
        rows = {(row["area"], row["system"]) for row in matrix["include"]}
        self.assertNotIn(("pi", "aarch64-darwin"), rows)
        self.assertIn(("pi", "aarch64-linux"), rows)

    def test_area_policy_routes_portable_opencode_checks(self):
        policy = load(REPO / ".github" / "ci-area-policy.json")
        darwin = policy["areas"]["opencode"]["checks"]["aarch64-darwin"]
        for name in (
            "opencode-cost-diagnosis-tests",
            "opencode-nono-audit-validate-check",
            "opencode-turn-timestamps-tests",
            "opencode-web-fixture",
            "rtk-opencode-fixture",
            "rtk-opencode-validate-check",
            "session-compaction-tests",
            "subagent-context-budget-tests",
        ):
            with self.subTest(check=name):
                self.assertFalse(darwin[name]["run"])
                self.assertTrue(darwin[name]["coverage"])
        self.assertFalse(darwin["opencode-turn-timestamps-package"]["run"])
        self.assertTrue(darwin["opencode-turn-timestamps-package"]["triggers"])
        report = SCOPE.validate_repo(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(report["status"], "pass", "\n".join(report["failures"]))

    def test_area_policy_routes_portable_mcp_checks(self):
        policy = load(REPO / ".github" / "ci-area-policy.json")
        darwin = policy["areas"]["mcp"]["checks"]["aarch64-darwin"]
        for name in ("mcp-packages", "grep-app-mcp-fixture", "ast-grep-mcp-fixture"):
            with self.subTest(check=name):
                self.assertFalse(darwin[name]["run"])
                self.assertTrue(darwin[name]["coverage"])
        for name in ("github-mcp-server", "git-mcp-fixture", "gh-stack-mcp-fixture",
                     "mcp-sops-bridge-fixture"):
            with self.subTest(check=name):
                self.assertFalse(darwin[name]["run"])
                self.assertTrue(darwin[name]["triggers"])
        report = SCOPE.validate_repo(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(report["status"], "pass", "\n".join(report["failures"]))

    def test_area_policy_keeps_the_full_builder_inventory(self):
        # The migrated builder checks replace the retired fixture checks, so the
        # area keeps every remaining check on both declared systems.
        policy = load(REPO / ".github" / "ci-area-policy.json")
        self.assertNotIn("builders", policy["areas"])
        report = SCOPE.validate_repo(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(report["status"], "pass", "\n".join(report["failures"]))
        for system in ("aarch64-darwin", "aarch64-linux"):
            self.assertEqual(self.checks["builders"][system],
                             ["nixtest-builder-roles", "nixtest-lima-vm"])

    def test_area_policy_routes_sqlite_backup_cli_to_linux(self):
        policy = load(REPO / ".github" / "ci-area-policy.json")
        darwin = policy["areas"]["sqlite-backup"]["checks"]["aarch64-darwin"]
        self.assertFalse(darwin["sqlite-backup-cli"]["run"])
        self.assertTrue(darwin["sqlite-backup-cli"]["coverage"])
        self.assertFalse(darwin["sqlite-backup-tests"]["run"])
        self.assertTrue(darwin["sqlite-backup-tests"]["triggers"])
        report = SCOPE.validate_repo(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(report["status"], "pass", "\n".join(report["failures"]))

    def test_area_policy_routes_desktop_renderers_to_linux(self):
        policy = load(REPO / ".github" / "ci-area-policy.json")
        darwin = policy["areas"]["macos-desktop"]["checks"]["aarch64-darwin"]
        for name in ("deskflow-render", "hammerspoon-keybindings"):
            with self.subTest(check=name):
                self.assertFalse(darwin[name]["run"])
                self.assertTrue(darwin[name]["coverage"])
        for name in ("hammerspoon-package", "hammerspoon-annotations",
                     "hammerspoon-deskflow-watchdog-tests"):
            with self.subTest(check=name):
                self.assertFalse(darwin[name]["run"])
                self.assertTrue(darwin[name]["triggers"])
        report = SCOPE.validate_repo(REPO, checks=self.checks, dag=self.dag, policy=policy)
        self.assertEqual(report["status"], "pass", "\n".join(report["failures"]))

    def test_shared_pins_match_root_and_distinct_leaves_stay_exempt(self):
        root_names = set(SCOPE.direct_inputs(self.root_lock))
        self.assertEqual(set(DISTINCT_PINS), set(SCOPE.DISTINCT_PINS))
        for area in self.areas:
            area_lock = load(REPO / "flakes" / area / "flake.lock")
            with self.subTest(area=area):
                self.assertEqual(SCOPE.shared_pin_errors(area, area_lock, self.root_lock), [])
                self.assertEqual(
                    SCOPE.composed_shared_pin_errors(area, self.root_lock, "area-" + area), []
                )
                for name in SCOPE.direct_inputs(area_lock):
                    if (
                        not isinstance(name, str)
                        or name.startswith(SCOPE.AREA_PREFIX)
                        or name in SCOPE.DISTINCT_PINS
                        or name not in root_names
                    ):
                        continue
                    standalone = SCOPE.resolve_input(
                        area_lock, area_lock.get("root", "root"), name
                    )
                    root_pin = SCOPE.resolve_input(
                        self.root_lock, self.root_lock.get("root", "root"), name
                    )
                    if standalone.get("identity") and root_pin.get("identity"):
                        self.assertEqual(standalone["identity"], root_pin["identity"], name)

    def test_nixtest_pin_matches_standalone_composed_and_fly_capture_identity(self):
        root = self.root_lock
        root_pin = SCOPE.resolve_input(root, root.get("root", "root"), "nixtest")
        self.assertNotIn("error", root_pin)
        self.assertEqual(root_pin["identity"].get("dir"), "lib")
        self.assertTrue(root_pin["identity"].get("narHash"))
        areas = [
            area for area in self.areas
            if "nixtest" in SCOPE.direct_inputs(load(REPO / "flakes" / area / "flake.lock"))
        ]
        self.assertEqual(areas, [
            "agentmemory", "builders", "fabro", "fabro-vm", "home-base",
            "macos-desktop", "mcp", "opencode", "pi",
        ])
        for area in areas:
            area_lock = load(REPO / "flakes" / area / "flake.lock")
            with self.subTest(area=area):
                standalone = SCOPE.resolve_input(
                    area_lock, area_lock.get("root", "root"), "nixtest")
                composed = SCOPE.resolve_input(root, "area-" + area, "nixtest")
                self.assertNotIn("error", standalone)
                self.assertNotIn("error", composed)
                self.assertEqual(standalone["identity"], root_pin["identity"])
                self.assertEqual(composed["identity"], root_pin["identity"])
                self.assertEqual(root["nodes"]["area-" + area]["inputs"]["nixtest"],
                                 ["nixtest"])
        report = SCOPE.validate_repo(REPO, checks=self.checks, dag=self.dag)
        self.assertEqual(report["status"], "pass", "\n".join(report["failures"]))
        by_area = {entry["id"]: entry for entry in report["areas"]}
        for area in areas:
            self.assertEqual(by_area[area]["nixtest"], root_pin["identity"], area)
        for area in ("fly", "packages", "sdd"):
            self.assertIsNone(by_area[area]["nixtest"], area)
        self.assertEqual(report["flyFixture"]["identity"], root_pin["identity"])
        self.assertEqual(report["flyFixture"]["capture"], "../../..")

    def test_root_entrypoint_stays_within_the_line_cap_without_inline_suites(self):
        root = (REPO / "flake.nix").read_text()
        self.assertLessEqual(len(root.splitlines()), 1000)
        self.assertIn("import ./flake/outputs.nix", root)
        uncommented = re.sub(r"/\*.*?\*/", "", root, flags=re.DOTALL)
        uncommented = re.sub(r"(?m)#.*$", "", uncommented)
        for marker in (
            "runCommand",
            "writeShellApplication",
            "stdenv.mkDerivation",
            "builtins.derivation",
        ):
            self.assertNotIn(marker, uncommented, marker)
        assembly = re.search(
            r"(?m)^[ \t]*(?:apps|checks|darwinConfigurations|devShells|"
            r"homeConfigurations|nixosConfigurations|overlays|packages)[ \t]*=",
            uncommented,
        )
        self.assertIsNone(assembly)

    def test_documented_area_command_map_matches_the_registered_areas(self):
        self.assertEqual(sorted(self.rows), self.areas)
        self.assertIn("nix flake check --no-build 'path:.?dir=flakes/<area>'", self.docs)
        self.assertIn("nix flake check --no-build 'path:.'", self.docs)
        for area in self.areas:
            cells = self.rows[area]
            systems_cell, checks_cell, command_cell = cells[1], cells[2], cells[3]
            with self.subTest(area=area):
                for system in self.manifests[area]["systems"]:
                    self.assertIn(f"`{system}`", systems_cell)
                    if system == "x86_64-darwin":
                        self.assertIn("evaluate-only", systems_cell)
                        self.assertIn("Intel builder", systems_cell)
                self.assertEqual(
                    set(re.findall(r"`([^`]+)`", checks_cell)),
                    {name for names in self.checks[area].values() for name in names},
                )
                self.assertIn(
                    f"nix build --no-link 'path:.?dir=flakes/{area}#checks.<system>.<check>'",
                    command_cell,
                )

    def test_docs_record_known_builder_blockers_without_claiming_passes(self):
        for needle in (
            "Known builder blockers",
            "no Intel builder",
            "evaluate-only",
            "ubuntu-24.04-arm",
            "linux-builder",
            "agentmemory-opencode-matrix",
            "fly-app-deploy",
            "recursive-nix",
            "native-arm-linux-runner",
        ):
            self.assertIn(needle, self.docs)

    def test_baseline_records_representative_host_and_root_consumers(self):
        hosts = self.baseline["hosts"]
        for name in ("Brandons-MacBook-Pro", "mac-builder"):
            self.assertIn(name, hosts["darwinConfigurations"])
        for name in ("fabro-vm", "linux-builder"):
            self.assertIn(name, hosts["nixosConfigurations"])
        checks = self.baseline["selectors"]["checks"]
        for name in (
            "fabro-vm-guest-eval",
            "linux-nix-remote-builder",
            "mac-nix-remote-builder",
            "fabro-darwin-builds",
            "fly-app-generator",
            "fly-app-deploy",
        ):
            with self.subTest(check=name):
                self.assertTrue(any(name in names for names in checks.values()), name)
        self.assertIn("deploy-moodist", self.baseline["selectors"]["apps"]["aarch64-linux"])
        for name in (
            "fabro-vm-image",
            "fabro-sandbox-image",
            "fabro-sandbox-image-digest",
            "fabro-sandbox-smoke",
            "fabro-sandbox-verify",
        ):
            self.assertIn(name, self.baseline["selectors"]["packages"]["aarch64-linux"])
        for needle in (
            "Brandons-MacBook-Pro",
            "nixosConfigurations.fabro-vm",
            "darwinConfigurations.mac-builder",
            "nixosConfigurations.linux-builder",
            "fly-app-generator",
            "deploy-moodist",
            "fabro-vm-image",
        ):
            self.assertIn(needle, self.docs)


if __name__ == "__main__":
    unittest.main()
