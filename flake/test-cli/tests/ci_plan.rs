mod support;

use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use support::*;

struct PlanFixture {
    repo: PathBuf,
    temp: TempDir,
    report: Value,
    dag: PathBuf,
}

impl PlanFixture {
    fn new() -> Option<Self> {
        let repo = live_repo()?;
        let temp = TempDir::new("plan");
        let (report, dag) = full_matrix_report(&repo, &temp.path, None, false, None);
        Some(Self {
            repo,
            temp,
            report,
            dag,
        })
    }

    fn plan_raw(
        &self,
        paths: &[&str],
        mode: &str,
        report: Option<&Value>,
        summary_path: Option<&Path>,
    ) -> (Output, Value) {
        let plan_path = self.temp.path.join("dispatch-plan.json");
        let report_path = self.temp.path.join("plan-matrix.json");
        save_json(
            &plan_path,
            &json!({
                "schemaVersion": 1,
                "mode": mode,
                "reason": "fixture",
                "paths": paths,
            }),
        );
        save_json(&report_path, report.unwrap_or(&self.report));
        let mut command = Command::new(env!("CARGO_BIN_EXE_nix-config"));
        command.args([
            "ci-plan",
            "plan",
            "--root-checks",
            self.repo
                .join(".github/ci-root-checks.json")
                .to_str()
                .unwrap(),
            "--plan",
            plan_path.to_str().unwrap(),
            "--matrix",
            report_path.to_str().unwrap(),
            "--dag",
            self.dag.to_str().unwrap(),
        ]);
        if let Some(summary) = summary_path {
            command.env("GITHUB_STEP_SUMMARY", summary);
        }
        let output = command.output().expect("ci-plan plan runs");
        let plan = if output.stdout.iter().any(|byte| !byte.is_ascii_whitespace()) {
            serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
                panic!(
                    "plan stdout is not json: {error}\n{}",
                    String::from_utf8_lossy(&output.stdout)
                )
            })
        } else {
            json!({})
        };
        (output, plan)
    }

    fn plan(&self, paths: &[&str], mode: &str, report: Option<&Value>) -> (Output, Value) {
        self.plan_raw(paths, mode, report, None)
    }

    fn plan_with_outputs(
        &self,
        paths: &[&str],
        mode: &str,
        inventory: Option<&Path>,
    ) -> (Output, Value, BTreeMap<String, String>) {
        let plan_path = self.temp.path.join("dispatch-plan.json");
        let report_path = self.temp.path.join("plan-matrix.json");
        let output_path = self.temp.path.join("github-output");
        save_json(
            &plan_path,
            &json!({
                "schemaVersion": 1,
                "mode": mode,
                "reason": "fixture",
                "paths": paths,
            }),
        );
        save_json(&report_path, &self.report);
        let _ = std::fs::remove_file(&output_path);
        let inventory_path = inventory
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.repo.join(".github/ci-root-checks.json"));
        let output = Command::new(env!("CARGO_BIN_EXE_nix-config"))
            .args([
                "ci-plan",
                "plan",
                "--root-checks",
                inventory_path.to_str().unwrap(),
                "--plan",
                plan_path.to_str().unwrap(),
                "--matrix",
                report_path.to_str().unwrap(),
                "--dag",
                self.dag.to_str().unwrap(),
                "--github-output",
                output_path.to_str().unwrap(),
            ])
            .output()
            .expect("ci-plan plan runs");
        let mut outputs = BTreeMap::new();
        if let Ok(text) = std::fs::read_to_string(&output_path) {
            for line in text.lines() {
                if let Some((key, value)) = line.split_once('=') {
                    outputs.insert(key.to_string(), value.to_string());
                }
            }
        }
        let plan = if output.stdout.iter().any(|byte| !byte.is_ascii_whitespace()) {
            serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
                panic!(
                    "plan stdout is not json: {error}\n{}",
                    String::from_utf8_lossy(&output.stdout)
                )
            })
        } else {
            json!({})
        };
        (output, plan, outputs)
    }
}

fn rows_by_key(plan: &Value) -> BTreeMap<(String, String), Vec<String>> {
    plan["matrix"]["include"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .map(|row| {
                    (
                        (
                            row["area"].as_str().unwrap().to_string(),
                            row["system"].as_str().unwrap().to_string(),
                        ),
                        row["checks"]
                            .as_array()
                            .map(|checks| {
                                checks
                                    .iter()
                                    .map(|name| name.as_str().unwrap().to_string())
                                    .collect()
                            })
                            .unwrap_or_default(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

fn row_checks(plan: &Value, area: &str, system: &str) -> Vec<String> {
    rows_by_key(plan)
        .get(&(area.to_string(), system.to_string()))
        .unwrap_or_else(|| panic!("missing row {area}/{system}"))
        .clone()
}

fn has_row(plan: &Value, area: &str, system: &str) -> bool {
    rows_by_key(plan).contains_key(&(area.to_string(), system.to_string()))
}

fn row_areas(plan: &Value) -> BTreeSet<String> {
    rows_by_key(plan)
        .keys()
        .map(|(area, _)| area.clone())
        .collect()
}

fn has_omission(plan: &Value, area: &str, system: &str) -> bool {
    plan["omissions"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .any(|entry| entry["area"] == json!(area) && entry["system"] == json!(system))
        })
        .unwrap_or(false)
}

fn sorted_strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            let mut names: Vec<String> = items
                .iter()
                .map(|item| item.as_str().unwrap().to_string())
                .collect();
            names.sort();
            names
        })
        .unwrap_or_default()
}

fn string_list(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|item| item.as_str().unwrap().to_string())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn plan_full_plan_publishes_each_declared_companion_once() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan, outputs) = fx.plan_with_outputs(&[], "full", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    let expected = vec![
        "nixtest-eval-root-registration",
        "nixtest-eval-root-git-mcp-signing",
        "nixtest-eval-root-litellm-catalog",
    ];
    assert_eq!(sorted_strings(&plan["rootCompanions"]), {
        let mut e = expected.clone();
        e.sort();
        e
    });
    assert_eq!(plan["rootCompanionsLinux"], json!([]));
    let darwin: Vec<String> =
        serde_json::from_str(outputs.get("darwin-companions").unwrap()).unwrap();
    let mut sorted = darwin.clone();
    sorted.sort();
    assert_eq!(sorted, {
        let mut e = expected.clone();
        e.sort();
        e
    });
    let linux: Vec<String> =
        serde_json::from_str(outputs.get("linux-companions").unwrap()).unwrap();
    assert!(linux.is_empty());
}

#[test]
fn plan_linux_selector_companion_routes_to_the_linux_job_only() {
    let Some(fx) = PlanFixture::new() else { return };
    let inventory = load_json(&fx.repo.join(".github/ci-root-checks.json"));
    let linux_selector = inventory["selectors"]
        .as_object()
        .unwrap()
        .iter()
        .find(|(_, entry)| {
            entry["lane"] == json!("root") && entry["system"] == json!("aarch64-linux")
        })
        .map(|(name, _)| name.clone())
        .unwrap();
    let mut mutated = inventory.clone();
    mutated["selectors"][&linux_selector]["companions"] = json!(["nixtest-eval-fixture-linux"]);
    let path = fx.temp.path.join("linux-companion-catalog.json");
    save_json(&path, &mutated);
    let (result, plan, outputs) = fx.plan_with_outputs(&[], "full", Some(&path));
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert!(string_list(&plan["rootSelectorsLinux"]).contains(&linux_selector));
    let linux: Vec<String> =
        serde_json::from_str(outputs.get("linux-companions").unwrap()).unwrap();
    assert_eq!(linux, vec!["nixtest-eval-fixture-linux"]);
    assert!(
        !string_list(&plan["rootCompanions"]).contains(&"nixtest-eval-fixture-linux".to_string())
    );
    assert!(string_list(&plan["rootCompanions"])
        .contains(&"nixtest-eval-root-registration".to_string()));
}

#[test]
fn plan_scoped_plan_selects_only_changed_selectors_companions() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan, outputs) = fx.plan_with_outputs(
        &["checks/integration/root-litellm-catalog.nix"],
        "scoped",
        None,
    );
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert_eq!(
        string_list(&plan["rootSelectors"]),
        vec!["nixtest-root-litellm-catalog"]
    );
    assert_eq!(
        string_list(&plan["rootCompanions"]),
        vec!["nixtest-eval-root-litellm-catalog"]
    );
    let darwin: Vec<String> =
        serde_json::from_str(outputs.get("darwin-companions").unwrap()).unwrap();
    assert_eq!(darwin, vec!["nixtest-eval-root-litellm-catalog"]);
    let (result, unrelated) = fx.plan(&["flakes/nixvim/plugins/example.nix"], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert_eq!(unrelated["rootCompanions"], json!([]));
    assert_eq!(unrelated["rootCompanionsLinux"], json!([]));
}

#[test]
fn plan_full_and_scoped_plans_agree_on_companions_for_one_input() {
    let Some(fx) = PlanFixture::new() else { return };
    let path = "tests/nixtest-migration/root/litellm-service.nix";
    let (result, scoped) = fx.plan(&[path], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert_eq!(
        string_list(&scoped["rootCompanions"]),
        vec!["nixtest-eval-root-registration"]
    );
    let (result, full) = fx.plan(&[path], "full", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    let inventory = load_json(&fx.repo.join(".github/ci-root-checks.json"));
    let selectors = inventory["selectors"].as_object().unwrap();
    let mut expected: Vec<String> = Vec::new();
    let mut names = string_list(&full["rootSelectors"]);
    names.sort();
    for name in names {
        let entry = &selectors[&name];
        if entry["lane"] != json!("root") {
            continue;
        }
        for companion in entry
            .get("companions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
        {
            let companion = companion.as_str().unwrap().to_string();
            if !expected.contains(&companion) {
                expected.push(companion);
            }
        }
    }
    let expected_values: Vec<Value> = expected.into_iter().map(Value::String).collect();
    assert_eq!(full["rootCompanions"], Value::Array(expected_values));
    for companion in string_list(&scoped["rootCompanions"]) {
        assert!(string_list(&full["rootCompanions"]).contains(&companion));
    }
}

#[test]
fn plan_nixvim_only_keeps_one_area_row_four_root_checks_and_no_lanes() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(&["flakes/nixvim/plugins/example.nix"], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert_eq!(plan["rowCount"], 1);
    assert_eq!(row_areas(&plan), BTreeSet::from(["nixvim".to_string()]));
    assert_eq!(
        string_list(&plan["rootSelectors"]),
        vec![
            "nixvim-config",
            "nixvim-integration",
            "nixvim-smoke",
            "nixvim-textobjects-keymaps"
        ]
    );
    assert_eq!(plan["limaConfig"], json!(false));
    assert_eq!(plan["flyShell"], json!(false));
}

#[test]
fn plan_agents_sdd_and_packages_select_their_dependents() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(&["flakes/agents/instructions/pi.md"], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert_eq!(
        sorted_strings(&plan["areas"]["selected"]),
        vec!["agents", "pi"]
    );
    assert_eq!(
        rows_by_key(&plan).keys().cloned().collect::<BTreeSet<_>>(),
        BTreeSet::from([
            ("agents".to_string(), "aarch64-linux".to_string()),
            ("pi".to_string(), "aarch64-linux".to_string()),
        ])
    );
    assert_eq!(plan["rowCount"], 2);
    let (result, plan) = fx.plan(
        &["flakes/sdd/scripts/kiro-spec/src/main.rs"],
        "scoped",
        None,
    );
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert_eq!(sorted_strings(&plan["areas"]["selected"]), vec!["sdd"]);
    assert_eq!(plan["rowCount"], 1);
    let (result, plan) = fx.plan(&["flakes/packages/pkgs/example.nix"], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    let selected = string_list(&plan["areas"]["selected"]);
    assert_eq!(selected.len(), 12);
    assert!(!selected.contains(&"fly".to_string()));
    assert!(!selected.contains(&"macos-desktop".to_string()));
    assert_eq!(plan["rowCount"], 15);
}

#[test]
fn plan_dependency_cooldown_plans_only_the_linux_root_job() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(
        &["tests/dependency-cooldown/cooldown.test.py"],
        "scoped",
        None,
    );
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert_eq!(plan["rootMode"], "scoped");
    assert_eq!(plan["rootSelectors"], json!([]));
    assert!(string_list(&plan["rootSelectorsLinux"]).contains(&"dependency-cooldown".to_string()));
    assert_eq!(plan["rootDarwin"], json!(false));
    assert_eq!(plan["rootLinux"], json!(true));
}

#[test]
fn plan_area_local_lock_edit_selects_the_area_closure() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(&["flakes/nixvim/flake.lock"], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert_eq!(row_areas(&plan), BTreeSet::from(["nixvim".to_string()]));
    assert_eq!(plan["rowCount"], 1);
    assert!(string_list(&plan["rootSelectorsLinux"]).contains(&"dependency-cooldown".to_string()));
}

#[test]
fn plan_sdd_omits_the_darwin_area_row_and_keeps_root_checks() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(
        &["flakes/sdd/scripts/kiro-spec/src/main.rs"],
        "scoped",
        None,
    );
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert!(has_row(&plan, "sdd", "aarch64-linux"));
    assert!(!has_row(&plan, "sdd", "aarch64-darwin"));
    assert_eq!(plan["rowCount"], 1);
    for name in ["kiro-spec", "kiro-spec-corpus", "kiro-spec-wiring"] {
        assert!(string_list(&plan["rootSelectors"]).contains(&name.to_string()));
    }
    assert!(has_omission(&plan, "sdd", "aarch64-darwin"));
    let (result, full) = fx.plan(&[], "full", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert!(!has_row(&full, "sdd", "aarch64-darwin"));
    assert!(!has_row(&full, "fabro", "aarch64-darwin"));
    assert_eq!(full["rowCount"], 26);
}

#[test]
fn plan_fabro_omits_the_darwin_area_row() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(&["flakes/fabro/checks/default.nix"], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert!(has_row(&plan, "fabro", "aarch64-linux"));
    assert!(!has_row(&plan, "fabro", "aarch64-darwin"));
    assert!(has_omission(&plan, "fabro", "aarch64-darwin"));
}

#[test]
fn plan_fabro_vm_omits_the_darwin_area_row() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(&["flakes/fabro-vm/checks/default.nix"], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert!(has_row(&plan, "fabro-vm", "aarch64-linux"));
    assert!(!has_row(&plan, "fabro-vm", "aarch64-darwin"));
    assert!(has_omission(&plan, "fabro-vm", "aarch64-darwin"));
}

#[test]
fn plan_litellm_omits_the_darwin_area_row() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(&["flakes/litellm/catalog.nix"], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert!(has_row(&plan, "litellm", "aarch64-linux"));
    assert!(!has_row(&plan, "litellm", "aarch64-darwin"));
    assert!(has_omission(&plan, "litellm", "aarch64-darwin"));
}

#[test]
fn plan_home_base_omits_the_darwin_area_row() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(
        &["flakes/home-base/checks/shell-render.nix"],
        "scoped",
        None,
    );
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert!(has_row(&plan, "home-base", "aarch64-linux"));
    assert!(!has_row(&plan, "home-base", "aarch64-darwin"));
    assert!(has_omission(&plan, "home-base", "aarch64-darwin"));
}

#[test]
fn plan_nixvim_omits_the_darwin_area_row() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(&["flakes/nixvim/checks/default.nix"], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert!(has_row(&plan, "nixvim", "aarch64-linux"));
    assert!(!has_row(&plan, "nixvim", "aarch64-darwin"));
    assert!(has_omission(&plan, "nixvim", "aarch64-darwin"));
}

#[test]
fn plan_packages_omits_the_darwin_area_row() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(&["flakes/packages/pkgs/example.nix"], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert!(has_row(&plan, "packages", "aarch64-linux"));
    assert!(!has_row(&plan, "packages", "aarch64-darwin"));
    assert!(has_omission(&plan, "packages", "aarch64-darwin"));
}

#[test]
fn plan_pi_omits_the_darwin_area_row() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(&["flakes/pi/checks/default.nix"], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert!(has_row(&plan, "pi", "aarch64-linux"));
    assert!(!has_row(&plan, "pi", "aarch64-darwin"));
    assert!(has_omission(&plan, "pi", "aarch64-darwin"));
}

#[test]
fn plan_mcp_splits_portable_checks_from_native() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(
        &["flakes/mcp/pkgs/storage-mcp/package.json"],
        "scoped",
        None,
    );
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert!(has_row(&plan, "mcp", "aarch64-linux"));
    assert!(!has_row(&plan, "mcp", "aarch64-darwin"));
    assert_eq!(
        row_checks(&plan, "mcp", "aarch64-linux"),
        vec![
            "github-mcp-server",
            "nixtest-module-render",
            "nixtest-packages"
        ]
    );
    let (result, plan) = fx.plan(
        &["flakes/mcp/scripts/git-mcp-secure-enclave-signer/cmd/main.go"],
        "scoped",
        None,
    );
    assert!(result.status.success(), "{}", stderr_text(&result));
    let darwin = row_checks(&plan, "mcp", "aarch64-darwin");
    assert!(darwin.contains(&"git-mcp-fixture".to_string()));
    for retired in [
        "mcp-packages",
        "grep-app-mcp-fixture",
        "ast-grep-mcp-fixture",
        "mcp-sops-bridge-fixture",
    ] {
        assert!(!darwin.contains(&retired.to_string()), "{retired}");
    }
}

#[test]
fn plan_builders_runs_both_nixtest_checks_on_every_system() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(
        &["flakes/builders/modules/linux-builder.nix"],
        "scoped",
        None,
    );
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert!(has_row(&plan, "builders", "aarch64-linux"));
    assert!(has_row(&plan, "builders", "aarch64-darwin"));
    let (checks, _) = workflow_area_inventory(&fx.repo);
    for system in ["aarch64-linux", "aarch64-darwin"] {
        let expected: Vec<String> = checks["builders"][system]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        assert_eq!(row_checks(&plan, "builders", system), expected, "{system}");
    }
    let (result, plan) = fx.plan(&["flakes/builders/modules/lima-vm.nix"], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    let expected: Vec<String> = checks["builders"]["aarch64-darwin"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert_eq!(row_checks(&plan, "builders", "aarch64-darwin"), expected);
    assert_eq!(plan["limaConfig"], json!(true));
}

#[test]
fn plan_sqlite_backup_splits_cli_from_native_pipeline() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(
        &["flakes/sqlite-backup/checks/sqlite-backup-cli.nix"],
        "scoped",
        None,
    );
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert!(row_checks(&plan, "sqlite-backup", "aarch64-linux")
        .contains(&"sqlite-backup-cli".to_string()));
    assert_eq!(
        row_checks(&plan, "sqlite-backup", "aarch64-darwin"),
        vec!["litestream-runtime-pin"]
    );
    let (result, plan) = fx.plan(
        &["flakes/sqlite-backup/modules/sqlite-backup.nix"],
        "scoped",
        None,
    );
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert!(row_checks(&plan, "sqlite-backup", "aarch64-darwin")
        .contains(&"sqlite-backup-tests".to_string()));
}

#[test]
fn plan_macos_desktop_splits_renderers_from_native_artifacts() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(
        &["flakes/macos-desktop/tests/hammerspoon-keybindings/validation.test.js"],
        "scoped",
        None,
    );
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert!(has_row(&plan, "macos-desktop", "aarch64-linux"));
    assert!(!has_row(&plan, "macos-desktop", "aarch64-darwin"));
    assert_eq!(
        row_checks(&plan, "macos-desktop", "aarch64-linux"),
        vec![
            "deskflow-render",
            "hammerspoon-keybindings",
            "nixtest-hammerspoon-keybindings"
        ]
    );
    let (result, plan) = fx.plan(
        &["flakes/macos-desktop/pkgs/hammerspoon/default.nix"],
        "scoped",
        None,
    );
    assert!(result.status.success(), "{}", stderr_text(&result));
    let darwin = row_checks(&plan, "macos-desktop", "aarch64-darwin");
    assert!(darwin.contains(&"hammerspoon-package".to_string()));
    assert!(darwin.contains(&"hammerspoon-annotations".to_string()));
    assert!(!darwin.contains(&"deskflow-render".to_string()));
}

#[test]
fn plan_scoped_native_subset_uses_policy_triggers() {
    let Some(fx) = PlanFixture::new() else { return };
    let workdir = TempDir::new("policy-triggers");
    let policy_path = workdir.path.join("policy.json");
    save_json(
        &policy_path,
        &json!({
            "schemaVersion": 1,
            "areas": {
                "mcp": {
                    "checks": {
                        "aarch64-darwin": {
                            "nixtest-packages": {
                                "run": false,
                                "triggers": ["flakes/mcp/pkgs/**"],
                                "coverage": "native dependency changes and full plans",
                            }
                        }
                    }
                }
            }
        }),
    );
    let (report, _) = full_matrix_report(&fx.repo, &workdir.path, None, false, Some(&policy_path));
    let (result, plan) = fx.plan(
        &["flakes/mcp/tests/git-mcp/example.test.js"],
        "scoped",
        Some(&report),
    );
    assert!(result.status.success(), "{}", stderr_text(&result));
    let darwin = row_checks(&plan, "mcp", "aarch64-darwin");
    assert!(!darwin.contains(&"nixtest-packages".to_string()));
    assert!(plan["omissions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["checks"] == json!(["nixtest-packages"])));
    let (result, plan) = fx.plan(
        &["flakes/mcp/pkgs/storage-mcp/package.json"],
        "scoped",
        Some(&report),
    );
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert!(row_checks(&plan, "mcp", "aarch64-darwin").contains(&"nixtest-packages".to_string()));
    let (result, plan) = fx.plan(
        &["flakes/mcp/pkgs/storage-mcp/package.json"],
        "full",
        Some(&report),
    );
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert!(row_checks(&plan, "mcp", "aarch64-darwin").contains(&"nixtest-packages".to_string()));
}

#[test]
fn plan_bad_policy_for_an_unselected_area_fails_planning() {
    let Some(fx) = PlanFixture::new() else { return };
    let workdir = TempDir::new("bad-policy");
    let policy_path = workdir.path.join("policy.json");
    save_json(
        &policy_path,
        &json!({
            "schemaVersion": 1,
            "areas": {"ghost": {"systems": {"aarch64-linux": {
                "run": false, "reason": "unknown area"}}}},
        }),
    );
    let (report, _) = full_matrix_report(&fx.repo, &workdir.path, None, true, Some(&policy_path));
    assert_eq!(report["status"], "fail");
    assert!(failures_text(&report).contains("ghost"));
    let (result, _) = fx.plan(
        &["flakes/nixvim/plugins/example.nix"],
        "scoped",
        Some(&report),
    );
    assert!(!result.status.success());
    assert!(stderr_text(&result).contains("ghost"));
}

#[test]
fn plan_policy_omission_appears_in_the_plan_summary() {
    let Some(fx) = PlanFixture::new() else { return };
    let summary_path = fx.temp.path.join("step-summary.md");
    let (result, plan) = fx.plan_raw(
        &["flakes/sdd/scripts/kiro-spec/src/main.rs"],
        "scoped",
        None,
        Some(&summary_path),
    );
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert_eq!(plan["fallback"], Value::Null);
    let summary = std::fs::read_to_string(&summary_path).expect("step summary written");
    assert!(summary.contains("Policy omissions"), "{summary}");
    assert!(summary.contains("sdd/aarch64-darwin"), "{summary}");
}

#[test]
fn plan_root_lock_and_flake_edits_fall_back_to_full() {
    let Some(fx) = PlanFixture::new() else { return };
    let inventory = load_json(&fx.repo.join(".github/ci-root-checks.json"));
    let catalog = inventory["selectors"].as_object().unwrap();
    let darwin = catalog
        .iter()
        .filter(|(_, entry)| {
            entry["lane"] == json!("root")
                && entry
                    .get("system")
                    .and_then(Value::as_str)
                    .unwrap_or("aarch64-darwin")
                    == "aarch64-darwin"
        })
        .count();
    let linux = catalog
        .iter()
        .filter(|(_, entry)| {
            entry["lane"] == json!("root") && entry["system"] == json!("aarch64-linux")
        })
        .count();
    for path in ["flake.lock", "flake.nix", "flake/outputs.nix"] {
        let (result, plan) = fx.plan(&[path], "scoped", None);
        assert!(result.status.success(), "{}", stderr_text(&result));
        assert_eq!(plan["rowCount"], 26, "{path}");
        assert_eq!(plan["rootMode"], "full", "{path}");
        assert_eq!(string_list(&plan["rootSelectors"]).len(), darwin, "{path}");
        assert_eq!(
            string_list(&plan["rootSelectorsLinux"]).len(),
            linux,
            "{path}"
        );
        for name in [
            "nixtest-root-fly-source",
            "nixtest-root-gh-stack",
            "nixtest-root-grep-app",
            "nixtest-root-ast-grep",
        ] {
            assert!(
                string_list(&plan["rootSelectors"]).contains(&name.to_string()),
                "{path} {name}"
            );
        }
        assert_eq!(plan["limaConfig"], json!(true), "{path}");
        assert_eq!(plan["flyShell"], json!(true), "{path}");
    }
}

#[test]
fn plan_unknown_path_and_broken_matrix_are_explicit() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(&["unclassified/blob.bin"], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert_eq!(plan["rowCount"], 26);
    assert_eq!(plan["fallback"], "unclassified path");
    let mut broken = fx.report.clone();
    broken["status"] = json!("fail");
    broken["failures"] = json!(["area 'ghost': missing lock"]);
    let (result, _) = fx.plan(
        &["flakes/nixvim/plugins/example.nix"],
        "scoped",
        Some(&broken),
    );
    assert!(!result.status.success());
    assert!(stderr_text(&result).contains("missing lock"));
}

#[test]
fn plan_fly_and_lima_lanes_do_not_select_area_rows() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(&["tests/fly-app/deploy.test.js"], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert_eq!(plan["rowCount"], 0);
    assert_eq!(plan["flyShell"], json!(true));
    assert!(string_list(&plan["rootSelectors"]).contains(&"fly-app-generator".to_string()));
    assert_eq!(plan["limaConfig"], json!(false));
    let (result, plan) = fx.plan(&["checks/integration/lima.nix"], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert_eq!(plan["rowCount"], 0);
    assert_eq!(plan["limaConfig"], json!(true));
    assert_eq!(plan["rootSelectors"], json!([]));
    let (result, plan) = fx.plan(&["flakes/fly/modules/fly-app.nix"], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert_eq!(row_areas(&plan), BTreeSet::from(["fly".to_string()]));
    assert_eq!(plan["flyShell"], json!(true));
}

#[test]
fn plan_sops_store_closure_triggers_on_check_fixtures_and_secrets() {
    let Some(fx) = PlanFixture::new() else { return };
    for path in [
        "checks/integration/sops-store-closure.nix",
        "tests/sops-store-closure/scanner.py",
        "secrets/remote-builder.linux-builder.yaml",
    ] {
        let (result, plan) = fx.plan(&[path], "scoped", None);
        assert!(result.status.success(), "{}", stderr_text(&result));
        assert!(
            string_list(&plan["rootSelectors"]).contains(&"sops-store-closure".to_string()),
            "{path}"
        );
    }
}

#[test]
fn plan_sops_single_file_check_triggers_on_config_and_store_changes() {
    let Some(fx) = PlanFixture::new() else { return };
    for path in [
        "checks/integration/sops-single-file-per-config.nix",
        "flake/outputs.nix",
        ".sops.yaml",
        "configurations/personal/default.nix",
        "secrets/Brandons-MacBook-Pro.yaml",
    ] {
        let (result, plan) = fx.plan(&[path], "scoped", None);
        assert!(result.status.success(), "{}", stderr_text(&result));
        assert!(
            string_list(&plan["rootSelectors"])
                .contains(&"sops-single-file-per-config".to_string()),
            "{path}"
        );
    }
}

#[test]
fn plan_sysupdate_rsync_ingress_host_wiring_triggers_on_feature_check_and_fixtures() {
    let Some(fx) = PlanFixture::new() else { return };
    for path in [
        "checks/integration/sysupdate-rsync-ingress.nix",
        "tests/sysupdate-rsync/selected.nix",
        "flake/features/sysupdate-rsync-ingress.nix",
        "configurations/hephaestus/default.nix",
    ] {
        let (result, plan) = fx.plan(&[path], "scoped", None);
        assert!(result.status.success(), "{}", stderr_text(&result));
        assert!(
            string_list(&plan["rootSelectors"])
                .contains(&"sysupdate-rsync-ingress-host-wiring".to_string()),
            "{path}"
        );
    }
}

#[test]
fn plan_invalid_inventory_in_an_unselected_area_still_fails_planning() {
    let Some(fx) = PlanFixture::new() else { return };
    let workdir = TempDir::new("fixture-invalid");
    let repo = workdir.path.join("repo");
    copy_dir_all(&fixtures_scope().join("repo"), &repo);
    std::fs::write(repo.join("flakes/home-base/flake.lock"), "{not json\n").unwrap();
    let (report, _) = full_matrix_report(&fx.repo, &workdir.path, Some(&repo), true, None);
    assert_eq!(report["status"], "fail");
    let (result, _) = fx.plan(&["flakes/packages/example.nix"], "scoped", Some(&report));
    assert!(!result.status.success());
    assert!(stderr_text(&result).contains("home-base"));
}

struct ParityCase {
    label: &'static str,
    path: &'static str,
    areas: Vec<&'static str>,
    checks: Vec<&'static str>,
    root_names: Vec<&'static str>,
    unrelated: Vec<&'static str>,
}

fn parity_cases() -> Vec<ParityCase> {
    vec![
        ParityCase {
            label: "area contract case input",
            path: "flakes/builders/checks/nixtest-builder-roles.nix",
            areas: vec!["builders"],
            checks: vec!["nixtest-builder-roles", "nixtest-lima-vm"],
            root_names: vec!["nixtest-root-lima"],
            unrelated: vec!["nixtest-root-pi", "nixtest-root-gh-stack"],
        },
        ParityCase {
            label: "area lock",
            path: "flakes/pi/flake.lock",
            areas: vec!["pi"],
            checks: vec!["nixtest-module-render"],
            root_names: vec!["nixtest-root-pi"],
            unrelated: vec!["nixtest-root-fly-source", "nixtest-root-gh-stack"],
        },
        ParityCase {
            label: "area flake",
            path: "flakes/pi/flake.nix",
            areas: vec!["pi"],
            checks: vec!["nixtest-module-render"],
            root_names: vec!["nixtest-root-pi"],
            unrelated: vec!["nixtest-root-gh-stack"],
        },
        ParityCase {
            label: "root case module",
            path: "tests/nixtest-migration/root/litellm-service.nix",
            areas: vec![],
            checks: vec![],
            root_names: vec!["nixtest-conformance"],
            unrelated: vec!["nixtest-root-gh-stack"],
        },
        ParityCase {
            label: "root fixture",
            path: "tests/nixtest-migration/root/fixtures/litellm-service/control.nix",
            areas: vec![],
            checks: vec![],
            root_names: vec!["nixtest-conformance"],
            unrelated: vec!["nixtest-root-gh-stack"],
        },
        ParityCase {
            label: "root evaluator driver",
            path: "tests/nixtest-migration/root/litellm-service-app.test.py",
            areas: vec![],
            checks: vec![],
            root_names: vec!["nixtest-conformance"],
            unrelated: vec!["nixtest-root-gh-stack"],
        },
        ParityCase {
            label: "Fly consumer fixture",
            path: "tests/fly-app/fixture/flake.lock",
            areas: vec![],
            checks: vec![],
            root_names: vec!["nixtest-root-fly-source"],
            unrelated: vec!["nixtest-root-gh-stack", "nixtest-root-grep-app"],
        },
    ]
}

fn coverage(
    plan: &Value,
) -> (
    BTreeMap<(String, String), Vec<String>>,
    BTreeMap<(String, String), Vec<String>>,
) {
    let rows = rows_by_key(plan);
    let migrated = rows
        .iter()
        .map(|(key, checks)| {
            let mut names: Vec<String> = checks
                .iter()
                .filter(|name| name.starts_with("nixtest"))
                .cloned()
                .collect();
            names.sort();
            (key.clone(), names)
        })
        .collect();
    (rows, migrated)
}

#[test]
fn plan_full_and_scoped_plans_select_the_same_migrated_coverage() {
    let Some(fx) = PlanFixture::new() else { return };
    let inventory = load_json(&fx.repo.join(".github/ci-root-checks.json"));
    let catalog = inventory["selectors"].as_object().unwrap();
    for case in parity_cases() {
        let (result, scoped) = fx.plan(&[case.path], "scoped", None);
        assert!(
            result.status.success(),
            "{}: {}",
            case.label,
            stderr_text(&result)
        );
        let (result, full) = fx.plan(&[case.path], "full", None);
        assert!(
            result.status.success(),
            "{}: {}",
            case.label,
            stderr_text(&result)
        );
        assert_eq!(scoped["fallback"], Value::Null, "{}", case.label);
        let (scoped_rows, scoped_migrated) = coverage(&scoped);
        let (full_rows, full_migrated) = coverage(&full);
        for (key, row_checks) in &scoped_rows {
            assert!(full_rows.contains_key(key), "{}", case.label);
            assert_eq!(row_checks, &full_rows[key], "{} {:?}", case.label, key);
        }
        let selected: BTreeSet<String> = string_list(&scoped["areas"]["selected"])
            .into_iter()
            .collect();
        let expected_keys: BTreeSet<(String, String)> = full_rows
            .keys()
            .filter(|(area, _)| selected.contains(area))
            .cloned()
            .collect();
        assert_eq!(
            scoped_rows.keys().cloned().collect::<BTreeSet<_>>(),
            expected_keys,
            "{}",
            case.label
        );
        for area in &case.areas {
            assert!(selected.contains(*area), "{} {area}", case.label);
            assert!(string_list(&full["areas"]["selected"]).contains(&area.to_string()));
        }
        let scoped_migrated_names: Vec<String> =
            scoped_migrated.values().flatten().cloned().collect();
        let full_migrated_names: Vec<String> = full_migrated.values().flatten().cloned().collect();
        for name in &case.checks {
            assert!(
                scoped_migrated_names.contains(&name.to_string()),
                "{} {name}",
                case.label
            );
            assert!(
                full_migrated_names.contains(&name.to_string()),
                "{} {name}",
                case.label
            );
        }
        for key in [
            "rootSelectors",
            "rootSelectorsLinux",
            "rootCompanions",
            "rootCompanionsLinux",
        ] {
            let scoped_set: BTreeSet<String> = string_list(&scoped[key]).into_iter().collect();
            let full_set: BTreeSet<String> = string_list(&full[key]).into_iter().collect();
            assert!(scoped_set.is_subset(&full_set), "{} {key}", case.label);
        }
        let mut scoped_root = string_list(&scoped["rootSelectors"]);
        scoped_root.extend(string_list(&scoped["rootSelectorsLinux"]));
        let mut full_root = string_list(&full["rootSelectors"]);
        full_root.extend(string_list(&full["rootSelectorsLinux"]));
        for name in &case.root_names {
            assert!(
                scoped_root.contains(&name.to_string()),
                "{} {name}",
                case.label
            );
            assert!(
                full_root.contains(&name.to_string()),
                "{} {name}",
                case.label
            );
        }
        for name in &case.unrelated {
            assert!(
                !scoped_root.contains(&name.to_string()),
                "{} {name}",
                case.label
            );
        }
        let mut expected: BTreeSet<String> = BTreeSet::new();
        for name in &scoped_root {
            if let Some(entry) = catalog.get(name) {
                for companion in entry
                    .get("companions")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
                {
                    expected.insert(companion.as_str().unwrap().to_string());
                }
            }
        }
        let mut published: BTreeSet<String> =
            string_list(&scoped["rootCompanions"]).into_iter().collect();
        published.extend(string_list(&scoped["rootCompanionsLinux"]));
        assert_eq!(published, expected, "{}", case.label);
        let darwin_companions = string_list(&scoped["rootCompanions"]);
        assert_eq!(
            darwin_companions.len(),
            darwin_companions.iter().collect::<BTreeSet<_>>().len(),
            "{}",
            case.label
        );
        if case.label == "Fly consumer fixture" {
            assert_eq!(scoped["flyShell"], json!(true), "{}", case.label);
        }
    }
}

#[test]
fn plan_full_suite_trigger_fallback_covers_every_migrated_owner() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, scoped) = fx.plan(&["flake.lock"], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    let (result, full) = fx.plan(&["flake.lock"], "full", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert_eq!(scoped["fallback"], "full-suite path");
    let reason = scoped["reason"].as_str().unwrap();
    assert!(reason.contains("full-suite trigger"), "{reason}");
    assert!(reason.contains("flake.lock"), "{reason}");
    assert_eq!(scoped["matrix"], full["matrix"]);
    assert_eq!(scoped["rootSelectors"], full["rootSelectors"]);
    assert_eq!(scoped["rootCompanions"], full["rootCompanions"]);
    let (_, migrated) = coverage(&scoped);
    for key in [
        ("builders", "aarch64-linux"),
        ("fabro", "aarch64-linux"),
        ("home-base", "aarch64-linux"),
        ("pi", "aarch64-linux"),
        ("mcp", "aarch64-linux"),
    ] {
        assert!(
            migrated
                .get(&(key.0.to_string(), key.1.to_string()))
                .map(|names| !names.is_empty())
                .unwrap_or(false),
            "{:?}",
            key
        );
    }
}

#[test]
fn plan_excluded_and_blocked_evidence_is_never_planned_as_a_pass() {
    let Some(fx) = PlanFixture::new() else { return };
    let catalog = load_json(&fx.repo.join(".github/ci-root-checks.json"));
    let (result, full) = fx.plan(&[], "full", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    let mut planned: BTreeSet<String> = string_list(&full["rootSelectors"]).into_iter().collect();
    planned.extend(string_list(&full["rootSelectorsLinux"]));
    for (name, entry) in catalog["selectors"].as_object().unwrap() {
        let lane = entry["lane"].as_str().unwrap();
        if ["excluded", "lima-config", "fly-shell"].contains(&lane) {
            assert!(!planned.contains(name), "{name}");
            assert!(!entry["reason"].as_str().unwrap().is_empty(), "{name}");
        }
    }
    for (name, reason) in catalog["linuxIgnored"].as_object().unwrap() {
        assert!(
            !string_list(&full["rootSelectorsLinux"]).contains(name),
            "{name}"
        );
        assert!(!reason.as_str().unwrap().is_empty(), "{name}");
    }
    let selectors = catalog["selectors"].as_object().unwrap();
    for name in string_list(&full["rootSelectors"]) {
        let system = selectors[&name]
            .get("system")
            .and_then(Value::as_str)
            .unwrap_or("aarch64-darwin");
        assert_eq!(system, "aarch64-darwin", "{name}");
    }
    for name in string_list(&full["rootSelectorsLinux"]) {
        assert_eq!(selectors[&name]["system"], json!("aarch64-linux"), "{name}");
    }
    let row_systems: BTreeSet<String> = rows_by_key(&full)
        .keys()
        .map(|(_, system)| system.clone())
        .collect();
    assert_eq!(
        row_systems,
        BTreeSet::from(["aarch64-darwin".to_string(), "aarch64-linux".to_string()])
    );
    let included = rows_by_key(&full);
    for omission in full["omissions"].as_array().unwrap() {
        let coverage_or_reason = omission
            .get("coverage")
            .filter(|value| value.as_str().map(|text| !text.is_empty()).unwrap_or(false))
            .is_some()
            || omission
                .get("reason")
                .filter(|value| value.as_str().map(|text| !text.is_empty()).unwrap_or(false))
                .is_some();
        assert!(coverage_or_reason, "{omission}");
        let key = (
            omission["area"].as_str().unwrap().to_string(),
            omission["system"].as_str().unwrap().to_string(),
        );
        if omission["kind"] == json!("system") {
            assert!(!included.contains_key(&key), "{omission}");
            continue;
        }
        let names = included.get(&key).unwrap_or_else(|| panic!("{omission}"));
        for name in omission
            .get("checks")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
        {
            let name = name.as_str().unwrap().to_string();
            assert!(!names.contains(&name), "{omission}");
        }
    }
}

#[test]
fn plan_changed_path_without_an_applicable_suite_reports_its_reason() {
    let Some(fx) = PlanFixture::new() else { return };
    let (result, plan) = fx.plan(&["docs/flake-layout.md"], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert_eq!(plan["fallback"], "unclassified path");
    assert!(plan["reason"].as_str().unwrap().contains("not classified"));
    let (result, plan) = fx.plan(&[], "scoped", None);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert_eq!(plan["rowCount"], 0);
    assert_eq!(plan["rootMode"], "none");
    assert_eq!(plan["areaChecks"], json!(false));
    assert_eq!(plan["flyShell"], json!(false));
    assert_eq!(plan["limaConfig"], json!(false));
}

// ---------------------------------------------------------------------------
// Real git history dispatch behavior.
// ---------------------------------------------------------------------------

struct GitFixture {
    repo_root: PathBuf,
    temp: TempDir,
    repo: PathBuf,
    base: String,
    head: String,
    main: String,
    advanced: String,
    report: Value,
    report_dag: PathBuf,
}

impl GitFixture {
    fn new() -> Option<Self> {
        let live = live_repo()?;
        let temp = TempDir::new("git-history");
        let repo_root = temp.path.clone();
        let repo = repo_root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let fixture = Self {
            repo_root: repo_root.clone(),
            temp,
            repo,
            base: String::new(),
            head: String::new(),
            main: String::new(),
            advanced: String::new(),
            report: json!({}),
            report_dag: PathBuf::new(),
        };
        fixture.git(&["init", "-q"]);
        fixture.git(&["config", "user.email", "ci@example.invalid"]);
        fixture.git(&["config", "user.name", "ci"]);
        for area in area_directories(&live) {
            let directory = fixture.repo.join("flakes").join(&area);
            std::fs::create_dir_all(&directory).unwrap();
            std::fs::write(
                directory.join("area.json"),
                format!("{{\"id\": \"{area}\"}}\n"),
            )
            .unwrap();
        }
        std::fs::create_dir_all(fixture.repo.join("flake")).unwrap();
        std::fs::write(fixture.repo.join("flake/outputs.nix"), "{}\n").unwrap();
        std::fs::write(fixture.repo.join("flake.nix"), "{}\n").unwrap();
        std::fs::write(fixture.repo.join("flakes/nixvim/old.nix"), "{}\n").unwrap();
        fixture.commit("base");
        let base = fixture.rev("HEAD");
        let main = fixture
            .git(&["rev-parse", "--abbrev-ref", "HEAD"])
            .trim()
            .to_string();
        fixture.git(&["checkout", "-q", "-b", "feature"]);
        std::fs::write(fixture.repo.join("flakes/nixvim/new.nix"), "{}\n").unwrap();
        fixture.commit("nixvim");
        let head = fixture.rev("HEAD");
        fixture.git(&["checkout", "-q", &main]);
        std::fs::write(fixture.repo.join("flake/outputs.nix"), "{ root = true; }\n").unwrap();
        fixture.commit("advance main");
        let advanced = fixture.rev("HEAD");
        let (report, report_dag) = full_matrix_report(&live, &repo_root, None, false, None);
        Some(Self {
            base,
            head,
            main,
            advanced,
            report,
            report_dag,
            ..fixture
        })
    }

    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
            .args(args)
            .current_dir(&self.repo)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "ci")
            .env("GIT_AUTHOR_EMAIL", "ci@example.invalid")
            .env("GIT_COMMITTER_NAME", "ci")
            .env("GIT_COMMITTER_EMAIL", "ci@example.invalid")
            .output()
            .expect("git runs");
        assert!(
            output.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).to_string()
    }

    fn rev(&self, revision: &str) -> String {
        self.git(&["rev-parse", revision]).trim().to_string()
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--no-verify", "-m", message]);
    }

    fn dispatch(
        &self,
        base: &str,
        head: &str,
        merge: &str,
        stack_position: &str,
        stack_size: &str,
    ) -> Value {
        let output_path = self.repo_root.join("github-output");
        let _ = std::fs::remove_file(&output_path);
        let mut command = Command::new(env!("CARGO_BIN_EXE_nix-config"));
        command
            .args([
                "ci-plan",
                "dispatch",
                "--repo",
                self.repo.to_str().unwrap(),
                "--root-checks",
                live_repo()
                    .unwrap()
                    .join(".github/ci-root-checks.json")
                    .to_str()
                    .unwrap()
                    .to_string()
                    .as_str(),
                "--lockfile-hashes",
                live_repo()
                    .unwrap()
                    .join(".github/ci-lockfile-hashes.json")
                    .to_str()
                    .unwrap()
                    .to_string()
                    .as_str(),
                "--event",
                "pull_request",
                "--action",
                "opened",
                "--base-sha",
                base,
                "--head-sha",
                head,
                "--merge-sha",
                merge,
                "--github-output",
                output_path.to_str().unwrap(),
            ])
            .current_dir(&self.repo)
            .env("GITHUB_OUTPUT", &output_path);
        if !stack_position.is_empty() {
            command.args([
                "--stack-position",
                stack_position,
                "--stack-size",
                stack_size,
                "--stack-present",
            ]);
        }
        let output = command.output().expect("dispatch runs");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let mut outputs = BTreeMap::new();
        for line in std::fs::read_to_string(&output_path).unwrap().lines() {
            if let Some((key, value)) = line.split_once('=') {
                outputs.insert(key.to_string(), value.to_string());
            }
        }
        serde_json::from_str(outputs.get("plan").expect("plan output")).expect("plan payload json")
    }
}

#[test]
fn git_merge_base_not_pr_base_is_diffed() {
    let Some(fx) = GitFixture::new() else { return };
    let payload = fx.dispatch(&fx.advanced, &fx.head, "", "", "");
    assert_eq!(payload["mode"], "scoped");
    assert_eq!(payload["paths"], json!(["flakes/nixvim/new.nix"]));
    let plan_path = fx.repo_root.join("dispatch-plan.json");
    let matrix_path = fx.repo_root.join("matrix.json");
    save_json(&plan_path, &payload);
    save_json(&matrix_path, &fx.report);
    let root_checks = fx.repo_root.join("root-checks.json");
    let live = live_repo().unwrap();
    std::fs::copy(live.join(".github/ci-root-checks.json"), &root_checks).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_nix-config"))
        .args([
            "ci-plan",
            "plan",
            "--root-checks",
            root_checks.to_str().unwrap(),
            "--plan",
            plan_path.to_str().unwrap(),
            "--matrix",
            matrix_path.to_str().unwrap(),
            "--dag",
            fx.report_dag.to_str().unwrap(),
        ])
        .output()
        .expect("plan runs");
    assert!(output.status.success(), "{}", stderr_text(&output));
    let plan: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(plan["rowCount"], 1);
    assert_eq!(row_areas(&plan), BTreeSet::from(["nixvim".to_string()]));
    assert_eq!(string_list(&plan["rootSelectors"]).len(), 4);
    assert_eq!(plan["flyShell"], json!(false));
    assert_eq!(plan["limaConfig"], json!(false));
}

#[test]
fn git_rename_deletion_and_whitespace_paths_select_every_owner() {
    let Some(fx) = GitFixture::new() else { return };
    fx.git(&["checkout", "-q", "-b", "rename", &fx.base]);
    fx.git(&["mv", "flakes/nixvim/old.nix", "flakes/sdd/moved.nix"]);
    fx.commit("rename");
    let plan = fx.dispatch(&fx.base, &fx.rev("HEAD"), "", "", "");
    assert_eq!(
        sorted_strings(&plan["paths"]),
        vec!["flakes/nixvim/old.nix", "flakes/sdd/moved.nix"]
    );
    fx.git(&["checkout", "-q", "-b", "odd", &fx.base]);
    let space_path = fx.repo.join("flakes/nixvim/asset with space.md");
    let newline_path = fx.repo.join("flakes/nixvim/line\nbreak.md");
    if std::fs::write(&space_path, "x\n").is_err() || std::fs::write(&newline_path, "x\n").is_err()
    {
        return;
    }
    fx.commit("odd names");
    let plan = fx.dispatch(&fx.base, &fx.rev("HEAD"), "", "", "");
    let paths = string_list(&plan["paths"]);
    assert!(paths.contains(&"flakes/nixvim/asset with space.md".to_string()));
    assert!(paths.contains(&"flakes/nixvim/line\nbreak.md".to_string()));
}

#[test]
fn git_synthetic_merge_only_change_is_included() {
    let Some(fx) = GitFixture::new() else { return };
    fx.git(&["checkout", "-q", &fx.main]);
    fx.git(&["merge", "--no-ff", "--no-commit", "feature"]);
    std::fs::write(fx.repo.join("flake/merge-only.nix"), "{}\n").unwrap();
    fx.git(&["add", "-A"]);
    fx.git(&["commit", "-q", "-m", "merge"]);
    let merge = fx.rev("HEAD");
    let plan = fx.dispatch(&fx.advanced, &fx.head, &merge, "", "");
    assert!(string_list(&plan["paths"]).contains(&"flake/merge-only.nix".to_string()));
    assert_eq!(plan["mode"], "full");
}

impl GitFixture {
    fn stack_merge(&self) -> String {
        self.git(&["checkout", "-q", &self.main]);
        self.git(&["merge", "--no-ff", "--no-commit", "feature"]);
        std::fs::write(self.repo.join("flakes/nixvim/merge-only.nix"), "{}\n").unwrap();
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", "stack merge"]);
        self.rev("HEAD")
    }
}

#[test]
fn git_stacked_synthetic_merge_uses_its_first_parent() {
    let Some(fx) = GitFixture::new() else { return };
    let merge = fx.stack_merge();
    let plan = fx.dispatch(&fx.base, &fx.head, &merge, "2", "3");
    assert_eq!(
        sorted_strings(&plan["paths"]),
        vec!["flakes/nixvim/merge-only.nix", "flakes/nixvim/new.nix"]
    );
    assert_eq!(plan["mode"], "scoped");
}

#[test]
fn git_unstacked_synthetic_merge_requires_the_pr_base() {
    let Some(fx) = GitFixture::new() else { return };
    let merge = fx.stack_merge();
    let plan = fx.dispatch(&fx.base, &fx.head, &merge, "", "");
    assert_eq!(plan["mode"], "full");
    assert_eq!(plan["paths"], json!([]));
    assert!(plan["reason"]
        .as_str()
        .unwrap()
        .contains("synthetic merge base parent"));
}

// Silence unused warnings for helpers kept for parity with the Python suite.
#[allow(dead_code)]
fn _unused(_harness: &ShellHarness, text: &str) {
    let _ = step_run(text, "noop");
    let _ = workflow_step_block(text, "noop");
    let _ = flake_scope_inventory(Path::new("."), "x");
}
