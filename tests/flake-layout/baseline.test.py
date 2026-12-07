"""Offline tests for the flake-layout compatibility baseline checker."""

import copy
import json
import pathlib
import subprocess
import sys
import tempfile
import unittest

import baseline_check

HERE = pathlib.Path(__file__).resolve().parent
FIXTURES = HERE / "fixtures"
BASELINE = HERE / "baseline.json"


def load(path):
    return json.loads(path.read_text())


class BaselineCheckTests(unittest.TestCase):
    def setUp(self):
        self.baseline = load(FIXTURES / "baseline.json")
        self.inventory = load(FIXTURES / "inventory.json")

    def test_matching_inventory_passes_and_blockers_stay_separate(self):
        report = baseline_check.compare(self.baseline, self.inventory)
        self.assertEqual(report["status"], "pass")
        self.assertEqual(report["failures"], [])
        self.assertEqual([blocker["id"] for blocker in report["runnerBlockers"]], ["fixture-cold-build"])

    def test_missing_selector_fails_by_exact_name(self):
        inventory = copy.deepcopy(self.inventory)
        inventory["selectors"]["checks"].remove("expected-check")
        report = baseline_check.compare(self.baseline, inventory)
        self.assertEqual(report["status"], "fail")
        self.assertIn("selectors.checks.aarch64-darwin.expected-check", report["failures"])
        self.assertEqual([blocker["id"] for blocker in report["runnerBlockers"]], ["fixture-cold-build"])

    def test_missing_app_and_devshell_fail_by_name(self):
        inventory = copy.deepcopy(self.inventory)
        inventory["selectors"]["apps"] = []
        inventory["selectors"]["devShells"] = []
        report = baseline_check.compare(self.baseline, inventory)
        self.assertIn("selectors.apps.aarch64-darwin.expected-app", report["failures"])
        self.assertIn("selectors.devShells.aarch64-darwin.default", report["failures"])

    def test_missing_package_fails_by_name(self):
        inventory = copy.deepcopy(self.inventory)
        inventory["system"] = "aarch64-linux"
        inventory["selectors"]["packages"] = []
        inventory.pop("hostWiring")
        report = baseline_check.compare(self.baseline, inventory)
        self.assertIn("selectors.packages.aarch64-linux.expected-package", report["failures"])

    def test_engine_version_or_package_change_fails_by_name(self):
        inventory = copy.deepcopy(self.inventory)
        inventory["engine"]["packageName"] = "lix-2.95.4"
        inventory["engine"]["packageVersion"] = "2.95.4"
        inventory["engine"]["packageIsLix"] = True
        report = baseline_check.compare(self.baseline, inventory)
        self.assertEqual(report["status"], "fail")
        self.assertIn("engine.packageName", report["failures"])
        self.assertIn("engine.packageVersion", report["failures"])
        self.assertIn("engine.packageIsLix", report["failures"])

    def test_engine_source_mismatch_fails_by_name(self):
        inventory = copy.deepcopy(self.inventory)
        inventory["engine"]["packageMatchesPinnedSource"] = False
        inventory["engine"]["lockedSourceRev"] = "0" * 40
        report = baseline_check.compare(self.baseline, inventory)
        self.assertIn("engine.packageMatchesPinnedSource", report["failures"])
        self.assertIn("engine.lockedSourceRev", report["failures"])

    def test_missing_engine_fails_when_baseline_records_it(self):
        inventory = copy.deepcopy(self.inventory)
        del inventory["engine"]
        report = baseline_check.compare(self.baseline, inventory)
        self.assertIn("engine", report["failures"])

    def test_missing_registry_and_search_path_aliases_fail_by_name(self):
        inventory = copy.deepcopy(self.inventory)
        inventory["hostWiring"]["registryAliases"] = []
        inventory["hostWiring"]["searchPathAliases"] = []
        report = baseline_check.compare(self.baseline, inventory)
        self.assertIn("hostWiring.registryAliases.nixpkgs", report["failures"])
        self.assertIn("hostWiring.searchPathAliases.nix/path/nixpkgs", report["failures"])

    def test_changed_host_wiring_value_fails_by_name(self):
        inventory = copy.deepcopy(self.inventory)
        inventory["hostWiring"]["stateVersion"] = 8
        inventory["hostWiring"]["nixSettings"]["experimentalFeatures"] = ["flakes"]
        inventory["hostWiring"]["nixSettings"]["sandbox"] = True
        inventory["hostWiring"]["nixSettings"]["buildUsersGroup"] = "nixbld-extra"
        report = baseline_check.compare(self.baseline, inventory)
        self.assertIn("hostWiring.stateVersion", report["failures"])
        self.assertIn("hostWiring.nixSettings.experimentalFeatures", report["failures"])
        self.assertIn("hostWiring.nixSettings.sandbox", report["failures"])
        self.assertIn("hostWiring.nixSettings.buildUsersGroup", report["failures"])

    def test_extra_selectors_and_aliases_are_allowed(self):
        inventory = copy.deepcopy(self.inventory)
        inventory["selectors"]["apps"].append("new-app")
        inventory["selectors"]["overlays"].append("new-overlay")
        inventory["hostWiring"]["registryAliases"].append("area-fly")
        report = baseline_check.compare(self.baseline, inventory)
        self.assertEqual(report["failures"], [])

    def test_cli_exits_one_for_missing_selector_and_writes_report(self):
        inventory = copy.deepcopy(self.inventory)
        inventory["selectors"]["checks"].remove("expected-check")
        with tempfile.TemporaryDirectory() as workdir:
            inventory_path = pathlib.Path(workdir) / "inventory.json"
            report_path = pathlib.Path(workdir) / "report.json"
            inventory_path.write_text(json.dumps(inventory))
            result = subprocess.run(
                [
                    sys.executable,
                    str(HERE / "baseline_check.py"),
                    "check",
                    "--baseline",
                    str(FIXTURES / "baseline.json"),
                    "--inventory",
                    str(inventory_path),
                    "--output",
                    str(report_path),
                ],
                capture_output=True,
                text=True,
            )
            report = load(report_path)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("selectors.checks.aarch64-darwin.expected-check", report["failures"])
        self.assertEqual([blocker["id"] for blocker in report["runnerBlockers"]], ["fixture-cold-build"])

    def test_cli_exits_zero_when_only_blockers_remain(self):
        with tempfile.TemporaryDirectory() as workdir:
            report_path = pathlib.Path(workdir) / "report.json"
            result = subprocess.run(
                [
                    sys.executable,
                    str(HERE / "baseline_check.py"),
                    "check",
                    "--baseline",
                    str(FIXTURES / "baseline.json"),
                    "--inventory",
                    str(FIXTURES / "inventory.json"),
                    "--output",
                    str(report_path),
                ],
                capture_output=True,
                text=True,
            )
            report = load(report_path)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(report["status"], "pass")
        self.assertEqual(report["failures"], [])


class CommittedBaselineTests(unittest.TestCase):
    def setUp(self):
        self.baseline = load(BASELINE)

    def test_baseline_records_sorted_selectors(self):
        self.assertEqual(self.baseline["schemaVersion"], 1)
        selectors = self.baseline["selectors"]
        for kind in ("checks", "apps", "devShells", "packages"):
            for system, names in selectors[kind].items():
                with self.subTest(kind=kind, system=system):
                    self.assertEqual(names, sorted(names))
        for kind in ("formatter", "overlays", "lib"):
            self.assertEqual(selectors[kind], sorted(selectors[kind]))

    def test_baseline_records_named_runner_blockers(self):
        blockers = self.baseline["runnerBlockers"]
        self.assertTrue(blockers)
        for blocker in blockers:
            self.assertTrue(blocker["id"])
            self.assertTrue(blocker["reason"])
            self.assertTrue(blocker["command"])
            self.assertTrue(blocker["systems"])
            self.assertIn(blocker["scope"], ("all", "named"))
            if blocker["scope"] == "named":
                self.assertTrue(blocker["checks"])

    def test_baseline_records_pins_and_ci_reasons(self):
        self.assertTrue(self.baseline["pins"]["flakeInputs"])
        for exclusion in self.baseline["ci"]["exclusions"]:
            self.assertTrue(exclusion["reason"])
        self.assertTrue(self.baseline["ci"]["lanes"])

    def test_baseline_records_the_area_ci_lanes_and_native_blockers(self):
        ci = self.baseline["ci"]
        dispatch = next(lane for lane in ci["lanes"] if lane["id"] == "dispatch")
        for output in ("area", "nix-mode", "nix-reason", "plan"):
            self.assertIn(output, dispatch["outputs"])
        self.assertIn("ci-plan.py", dispatch["planner"])
        lanes = {lane["id"]: lane for lane in ci["lanes"]}
        self.assertTrue({"scope-matrix", "area-checks", "fly-shell", "result"} <= set(lanes))
        self.assertEqual(lanes["area-checks"]["runner"], "${{ matrix.runner }}")
        self.assertIn("--impure", lanes["area-checks"]["platformGuard"])
        self.assertIn("scope-matrix area-checks", lanes["area-checks"]["condition"])
        self.assertEqual(lanes["fly-shell"]["runner"], "ubuntu-24.04-arm")
        self.assertEqual(lanes["prek"]["runner"], "ubuntu-24.04-arm")
        self.assertIn("fly-app-generator", lanes["fly-shell"]["command"])
        self.assertIn("deploy-*", lanes["fly-shell"]["command"])
        self.assertIn("flake-scope.py matrix", lanes["scope-matrix"]["command"])
        self.assertIn("ci-plan.py plan", lanes["scope-matrix"]["command"])
        self.assertEqual(lanes["scope-matrix"]["policy"], ".github/ci-area-policy.json")
        self.assertIn("--policy .github/ci-area-policy.json", lanes["scope-matrix"]["command"])
        for output in ("matrix", "area-checks", "root-mode", "root-selectors",
                       "root-selectors-linux", "root-darwin", "root-linux",
                       "lima-config", "fly-shell"):
            self.assertIn(output, lanes["scope-matrix"]["outputs"])
        self.assertIn("root-darwin", lanes["flake-check"]["condition"])
        self.assertIn("check-inventory", lanes["flake-check"]["inventoryCheck"])
        self.assertIn("root-selectors", lanes["flake-check"]["scopedBuild"])
        self.assertEqual(lanes["flake-check-linux"]["runner"], "ubuntu-24.04-arm")
        self.assertIn("root-linux", lanes["flake-check-linux"]["condition"])
        self.assertIn("--system aarch64-linux",
                      lanes["flake-check-linux"]["inventoryCheck"])
        self.assertIn("scope-matrix lima-config", lanes["lima-config"]["condition"])
        self.assertIn("scope-matrix fly-shell", lanes["fly-shell"]["condition"])
        self.assertIn("scope-matrix", lanes["result"]["condition"])
        self.assertTrue(any("merge base" in gate for gate in ci["gates"]))
        self.assertTrue(any("root check" in gate or "ci-root-checks" in gate
                            for gate in ci["gates"]))
        blockers = {blocker["id"]: blocker for blocker in self.baseline["runnerBlockers"]}
        self.assertIn("x86_64-darwin-native-runner", blockers)
        self.assertIn("aarch64-linux-native-runner", blockers)
        self.assertIn("ci-rollout-evidence", blockers)
        self.assertIn("ci-required-result-ruleset", blockers)
        self.assertIn("Required result", blockers["ci-required-result-ruleset"]["reason"])
        self.assertIn("no x86_64-darwin lane", blockers["x86_64-darwin-native-runner"]["reason"])
        self.assertIn("ubuntu-24.04-arm", blockers["aarch64-linux-native-runner"]["reason"])

    def test_baseline_records_engine_rollout(self):
        engine = self.baseline["engine"]
        self.assertEqual(engine["packageVersion"], "2.36.0")
        self.assertEqual(engine["pinnedSourceVersion"], "2.36.0")
        self.assertFalse(engine["packageIsLix"])
        self.assertTrue(engine["packageMatchesPinnedSource"])
        self.assertTrue(engine["reason"])
        self.assertEqual(engine["pinnedSourceAttr"], "nixVersions.nix_2_36")
        self.assertEqual(
            engine["lockedSourceRev"],
            self.baseline["pins"]["flakeInputs"]["nix-stock"]["rev"],
        )

    def test_named_blockers_reference_recorded_selectors(self):
        checks = self.baseline["selectors"]["checks"]
        for blocker in self.baseline["runnerBlockers"]:
            for system in blocker["systems"]:
                for check in blocker["checks"]:
                    with self.subTest(blocker=blocker["id"], system=system, check=check):
                        self.assertIn(check, checks.get(system, []))


if __name__ == "__main__":
    unittest.main()
