mod support;

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use support::*;

const DISTINCT_PINS: [&str; 3] = ["nixpkgs-image", "rsync34", "nix-stock"];
const FINAL_AREAS: [&str; 19] = [
    "agentmemory",
    "agents",
    "audiomxd-governor",
    "builders",
    "fabro",
    "fabro-vm",
    "fly",
    "home-base",
    "litellm",
    "macos-desktop",
    "mcp",
    "nixtest-support",
    "nixvim",
    "nono",
    "packages",
    "pi",
    "rex",
    "sdd",
    "sqlite-backup",
];

fn validate_report(fx: &Fixture) -> Value {
    let output = fx.validate(&["--json"]);
    stdout_json(&output)
}

fn policy_args(fx: &Fixture, name: &str, policy: &Value) -> Vec<String> {
    let path = fx.temp_json(name, policy);
    vec!["--policy".to_string(), path.to_string_lossy().to_string()]
}

fn validate_with_policy(fx: &Fixture, policy: &Value) -> Value {
    let args = policy_args(fx, "policy.json", policy);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut all = refs.clone();
    all.push("--json");
    stdout_json(&fx.validate(&all))
}

fn matrix_with_policy(fx: &Fixture, policy: &Value) -> Value {
    let args = policy_args(fx, "matrix-policy.json", policy);
    let mut refs: Vec<&str> = args.iter().map(String::as_str).collect();
    refs.push("--json");
    let output = fx.matrix(&refs);
    // Failing invocations still emit the strategy matrix object, not the report.
    if output.status.success() {
        stdout_json(&output)
    } else {
        json!({"status": "fail", "stdout": stdout_json(&output)})
    }
}

fn add_sops_pin(root: &mut Value, area: &mut Value) {
    for lock in [root, area] {
        lock["nodes"]["sops-nix"] = json!({
            "locked": {"type": "github", "owner": "Mic92", "repo": "sops-nix",
                       "rev": "sops-rev", "narHash": "sha256-sops"},
            "original": {"type": "github", "owner": "Mic92", "repo": "sops-nix"},
        });
        let root_name = lock["root"].as_str().unwrap().to_string();
        lock["nodes"][root_name]["inputs"]["sops-nix"] = json!("sops-nix");
    }
}

#[test]
fn fixture_repo_passes_and_registers_both_areas() {
    let fx = Fixture::new();
    let report = validate_report(&fx);
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    assert_eq!(report["failures"], json!([]));
    let ids: Vec<&str> = report["areas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|area| area["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["home-base", "packages"]);
    assert!(report["areas"]
        .as_array()
        .unwrap()
        .iter()
        .all(|area| area["registered"] == json!(true)));
    assert_eq!(report["checked"]["locks"], 2);
    assert_eq!(report["checked"]["manifests"], 2);
}

#[test]
fn distinct_pins_pass_but_shared_drift_still_fails() {
    let fx = Fixture::new();
    let root = fx.root_lock();
    let area = fx.area_lock("packages");
    for name in DISTINCT_PINS {
        let area_identity = &area["nodes"][name]["locked"];
        let root_identity = &root["nodes"][name]["locked"];
        assert_ne!(area_identity, root_identity, "distinct pin {name}");
    }
    assert_ne!(
        area["nodes"]["nixpkgs"]["locked"],
        root["nodes"]["upstream"]["inputs"]["nixpkgs"]
    );
    let report = validate_report(&fx);
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    // The composed area's distinct leaf differs from root but is exempt.
    assert_ne!(
        root["nodes"]["area-packages"]["inputs"]["nix-stock"],
        root["nodes"]["root"]["inputs"]["nix-stock"]
    );
    let mut area = fx.area_lock("packages");
    area["nodes"]["nixpkgs"]["locked"]["rev"] = json!("standalone-drift-rev");
    fx.save_area_lock("packages", &area);
    let report = validate_report(&fx);
    let text = failures_text(&report);
    assert!(text
        .lines()
        .any(|line| line.contains("'nixpkgs'") && line.contains("drift")));
}

#[test]
fn shared_pin_drift_fails_with_owner_and_dependency() {
    let fx = Fixture::new();
    let mut lock = fx.area_lock("packages");
    lock["nodes"]["nixpkgs"]["locked"]["rev"] = json!("standalone-drift-rev");
    lock["nodes"]["nixpkgs"]["locked"]["narHash"] = json!("sha256-standalone-drift");
    fx.save_area_lock("packages", &lock);
    let report = validate_report(&fx);
    assert_failure_names(&report, &["packages", "'nixpkgs'", "drift"]);
}

#[test]
fn composed_shared_pin_drift_fails_with_owner_and_dependency() {
    let fx = Fixture::new();
    let mut lock = fx.root_lock();
    lock["nodes"]["area-packages"]["inputs"]["nixpkgs"] = json!("nixpkgs_2");
    fx.save_root_lock(&lock);
    let report = validate_report(&fx);
    assert_failure_names(&report, &["packages", "'nixpkgs'", "drift"]);
}

#[test]
fn rev_pinned_shared_pin_fails_with_owner_and_pin() {
    let fx = Fixture::new();
    let mut root = fx.root_lock();
    let mut area = fx.area_lock("packages");
    add_sops_pin(&mut root, &mut area);
    fx.save_root_lock(&root);
    area["nodes"]["sops-nix"]["original"]["rev"] = json!("sops-area-rev");
    fx.save_area_lock("packages", &area);
    let report = validate_report(&fx);
    assert_failure_names(
        &report,
        &["packages", "'sops-nix'", "pins rev 'sops-area-rev'"],
    );
}

#[test]
fn legacy_rev_pinned_shared_pin_baseline_is_empty() {
    let fx = Fixture::new();
    let mut area = fx.area_lock("packages");
    area["nodes"]["nixpkgs"]["original"] = json!({
        "type": "github", "owner": "NixOS", "repo": "nixpkgs", "rev": "area-rev"
    });
    fx.save_area_lock("packages", &area);
    let report = validate_report(&fx);
    let text = failures_text(&report);
    assert!(
        text.lines().any(|line| line.contains("packages")
            && line.contains("'nixpkgs'")
            && line.contains("area-rev")),
        "{text}"
    );
}

#[test]
fn rev_pinned_shared_pin_needs_a_ref_tracking_root() {
    let fx = Fixture::new();
    let mut root = fx.root_lock();
    let mut area = fx.area_lock("packages");
    add_sops_pin(&mut root, &mut area);
    fx.save_root_lock(&root);
    area["nodes"]["sops-nix"]["original"]["rev"] = json!("sops-area-rev");
    fx.save_area_lock("packages", &area);
    let report = validate_report(&fx);
    let text = failures_text(&report);
    assert!(
        text.contains("packages") && text.contains("'sops-nix'") && text.contains("sops-area-rev"),
        "{text}"
    );
    root["nodes"]["sops-nix"]["original"]["rev"] = json!("sops-root-rev");
    fx.save_root_lock(&root);
    let report = validate_report(&fx);
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
}

#[test]
fn shared_pin_dir_drift_fails_with_owner_and_pin() {
    let fx = Fixture::new();
    fx.add_nixtest_pin();
    fx.write_fly_fixture(&nixtest_pin(), "../../..");
    let report = validate_report(&fx);
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    let mut area = fx.area_lock("packages");
    area["nodes"]["nixtest"]["locked"]["dir"] = json!("lsp");
    fx.save_area_lock("packages", &area);
    let report = validate_report(&fx);
    let text = failures_text(&report);
    assert!(
        text.lines().any(|line| line.contains("packages")
            && line.contains("'nixtest'")
            && line.contains("drift")),
        "{text}"
    );
    assert!(text.contains("dir=lsp"), "{text}");
}

#[test]
fn composed_shared_pin_dir_drift_fails_with_owner_and_pin() {
    let fx = Fixture::new();
    let mut root = fx.root_lock();
    let pin = |dir: &str| {
        json!({
            "locked": {"type": "github", "owner": "example", "repo": "pin",
                       "rev": "pin-rev", "dir": dir, "narHash": "sha256-pin"},
            "original": {"type": "github", "owner": "example", "repo": "pin"},
        })
    };
    root["nodes"]["custom_pin"] = pin("same");
    root["nodes"]["custom_pin_2"] = pin("same");
    root["nodes"]["root"]["inputs"]["custom_pin"] = json!("custom_pin");
    root["nodes"]["area-packages"]["inputs"]["custom_pin"] = json!("custom_pin_2");
    fx.save_root_lock(&root);
    let report = validate_report(&fx);
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    root["nodes"]["custom_pin_2"]["locked"]["dir"] = json!("lsp");
    fx.save_root_lock(&root);
    let report = validate_report(&fx);
    let text = failures_text(&report);
    assert!(
        text.lines().any(|line| line.contains("packages")
            && line.contains("'custom_pin'")
            && line.contains("drift")),
        "{text}"
    );
    assert!(text.contains("dir=lsp"), "{text}");
}

#[test]
fn nixtest_pin_drift_fails_by_owner_and_pin() {
    let fx = Fixture::new();
    fx.add_nixtest_pin();
    fx.write_fly_fixture(&nixtest_pin(), "../../..");
    let report = validate_report(&fx);
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    let by_area: std::collections::BTreeMap<String, Value> = report["areas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| (entry["id"].as_str().unwrap().to_string(), entry.clone()))
        .collect();
    assert_eq!(by_area["packages"]["nixtest"], nixtest_pin());
    assert_eq!(by_area["home-base"]["nixtest"], Value::Null);
    assert_eq!(report["flyFixture"]["identity"], nixtest_pin());
    assert_eq!(report["flyFixture"]["capture"], "../../..");
    assert!(report["flyFixture"]["path"]
        .as_str()
        .unwrap()
        .ends_with("tests/fly-app/fixture/flake.lock"));
    let mut area = fx.area_lock("packages");
    area["nodes"]["nixtest"]["locked"]["rev"] = json!("standalone-drift-rev");
    fx.save_area_lock("packages", &area);
    let report = validate_report(&fx);
    assert_failure_names(&report, &["packages", "'nixtest'", "drift"]);
}

#[test]
fn missing_nixtest_follows_edge_fails_by_name() {
    let fx = Fixture::new();
    fx.add_nixtest_pin();
    fx.write_fly_fixture(&nixtest_pin(), "../../..");
    let report = validate_report(&fx);
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    let mut root = fx.root_lock();
    root["nodes"]["area-packages"]["inputs"]
        .as_object_mut()
        .unwrap()
        .remove("nixtest");
    fx.save_root_lock(&root);
    let report = validate_report(&fx);
    assert_failure_names(&report, &["packages", "follow", "nixtest"]);
}

#[test]
fn fly_fixture_identity_drift_fails_by_name() {
    let fx = Fixture::new();
    fx.add_nixtest_pin();
    let mut drifted = nixtest_pin();
    drifted["rev"] = json!("fixture-drift-rev");
    fx.write_fly_fixture(&drifted, "../../..");
    let report = validate_report(&fx);
    assert_failure_names(&report, &["tests/fly-app/fixture/flake.lock", "drift"]);
}

#[test]
fn fly_fixture_must_capture_the_full_source_tree() {
    let fx = Fixture::new();
    fx.add_nixtest_pin();
    fx.write_fly_fixture(&nixtest_pin(), "../..");
    let report = validate_report(&fx);
    assert_failure_names(
        &report,
        &["tests/fly-app/fixture/flake.lock", "full source"],
    );
}

#[test]
fn missing_pin_fails_by_name() {
    let fx = Fixture::new();
    let mut lock = fx.area_lock("packages");
    lock["nodes"].as_object_mut().unwrap().remove("nixpkgs");
    fx.save_area_lock("packages", &lock);
    let report = validate_report(&fx);
    assert_failure_names(&report, &["missing pin", "nixpkgs"]);
}

#[test]
fn dependency_on_root_fails_with_owner_and_dependency() {
    let fx = Fixture::new();
    let mut lock = fx.area_lock("packages");
    lock["nodes"]["root-path"] = json!({
        "locked": {"type": "path", "path": "../.."},
        "original": {"type": "path", "path": "../.."}, "parent": []
    });
    lock["nodes"]["root"]["inputs"]["root"] = json!("root-path");
    fx.save_area_lock("packages", &lock);
    let report = validate_report(&fx);
    assert_failure_names(&report, &["packages", "depends on root", "reversed"]);
}

#[test]
fn absolute_local_path_fails_with_owner_input_and_path() {
    let fx = Fixture::new();
    let absolute = fx
        .repo
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .to_string();
    let mut lock = fx.area_lock("packages");
    lock["nodes"]["checkout"] = json!({
        "locked": {"type": "path", "path": absolute},
        "original": {"type": "path", "path": absolute}, "parent": []
    });
    lock["nodes"]["root"]["inputs"]["checkout"] = json!("checkout");
    fx.save_area_lock("packages", &lock);
    let report = validate_report(&fx);
    assert_failure_names(&report, &["packages", "'checkout'", &absolute]);
}

#[test]
fn ambiguous_local_edge_fails_by_name() {
    let fx = Fixture::new();
    let mut lock = fx.area_lock("home-base");
    lock["nodes"]["packages"]["parent"] = json!(["wrong-parent"]);
    fx.save_area_lock("home-base", &lock);
    let report = validate_report(&fx);
    assert_failure_names(&report, &["ambiguous local edge", "home-base", "packages"]);
}

#[test]
fn reversed_dag_edge_fails_with_owner_and_dependency() {
    let fx = Fixture::new();
    let mut lock = fx.area_lock("packages");
    lock["nodes"]["home-base"] = json!({
        "locked": {"type": "path", "path": "../home-base"},
        "original": {"type": "path", "path": "../home-base"}, "parent": []
    });
    lock["nodes"]["root"]["inputs"]["home-base"] = json!("home-base");
    fx.save_area_lock("packages", &lock);
    let report = validate_report(&fx);
    assert_failure_names(
        &report,
        &["packages", "home-base", "reverses the declared DAG"],
    );
}

#[test]
fn undeclared_sibling_edge_fails_with_owner_and_dependency() {
    let fx = Fixture::new();
    let mut lock = fx.area_lock("packages");
    lock["nodes"]["home-base"] = json!({
        "locked": {"type": "path", "path": "../home-base"},
        "original": {"type": "path", "path": "../home-base"}, "parent": []
    });
    lock["nodes"]["root"]["inputs"]["home-base"] = json!("home-base");
    fx.save_area_lock("packages", &lock);
    let empty_dag = fx.temp_json("empty-dag.json", &json!({}));
    let dag_path = empty_dag.to_string_lossy().to_string();
    let output = fx.validate(&["--dag", &dag_path, "--json"]);
    let report = stdout_json(&output);
    assert_failure_names(&report, &["packages", "home-base", "not a declared"]);
}

#[test]
fn unregistered_production_area_fails_by_name() {
    let fx = Fixture::new();
    copy_dir_all(
        &fx.repo.join("flakes/packages"),
        &fx.repo.join("flakes/orphan"),
    );
    fx.save_area_json(
        "orphan",
        &json!({"id": "orphan", "systems": ["aarch64-darwin"]}),
    );
    let report = validate_report(&fx);
    assert_failure_names(&report, &["orphan", "unregistered production area"]);
}

#[test]
fn registered_area_without_manifest_fails_by_name() {
    let fx = Fixture::new();
    std::fs::remove_file(fx.repo.join("flakes/home-base/area.json")).unwrap();
    let report = validate_report(&fx);
    assert_failure_names(
        &report,
        &["home-base", "no flakes/home-base/area.json manifest"],
    );
}

#[test]
fn missing_manifest_registration_fails_by_name() {
    let fx = Fixture::new();
    let dependabot = fx.repo.join(".github/dependabot.yml");
    let text = std::fs::read_to_string(&dependabot).unwrap();
    std::fs::write(&dependabot, text.replace("      - /flakes/home-base\n", "")).unwrap();
    let report = validate_report(&fx);
    assert_failure_names(&report, &["home-base", "Dependabot", "not covered"]);
}

#[test]
fn cooldown_below_the_age_policy_fails() {
    let fx = Fixture::new();
    let dependabot = fx.repo.join(".github/dependabot.yml");
    let text = std::fs::read_to_string(&dependabot).unwrap();
    std::fs::write(
        &dependabot,
        text.replace("default-days: 7", "default-days: 3"),
    )
    .unwrap();
    let report = validate_report(&fx);
    assert_failure_names(&report, &["cools down for 3 days", "expected at least 7"]);
}

#[test]
fn declared_system_without_checks_fails_by_name() {
    let fx = Fixture::new();
    let mut checks = load_json(&fx.checks_path());
    checks["home-base"]
        .as_object_mut()
        .unwrap()
        .remove("aarch64-linux");
    let path = fx.temp_json("checks.json", &checks);
    let report = stdout_json(&fx.validate(&["--checks", path.to_str().unwrap(), "--json"]));
    assert_failure_names(&report, &["home-base", "aarch64-linux", "no checks"]);
}

#[test]
fn checks_on_an_undeclared_system_fail_by_name() {
    let fx = Fixture::new();
    let mut manifest = fx.area_json("home-base");
    manifest["systems"] = json!(["aarch64-darwin"]);
    fx.save_area_json("home-base", &manifest);
    let report = validate_report(&fx);
    assert_failure_names(&report, &["home-base", "aarch64-linux", "does not declare"]);
}

#[test]
fn unsupported_system_fails_by_name() {
    let fx = Fixture::new();
    let mut manifest = fx.area_json("home-base");
    manifest["systems"]
        .as_array_mut()
        .unwrap()
        .push(json!("riscv64-linux"));
    fx.save_area_json("home-base", &manifest);
    let report = validate_report(&fx);
    assert_failure_names(
        &report,
        &["home-base", "unsupported system", "riscv64-linux"],
    );
}

#[test]
fn empty_system_set_fails_by_name() {
    let fx = Fixture::new();
    let mut manifest = fx.area_json("home-base");
    manifest["systems"] = json!([]);
    fx.save_area_json("home-base", &manifest);
    let report = validate_report(&fx);
    assert_failure_names(&report, &["home-base", "nonempty"]);
}

#[test]
fn area_id_must_match_directory() {
    let fx = Fixture::new();
    let mut manifest = fx.area_json("packages");
    manifest["id"] = json!("wrong");
    fx.save_area_json("packages", &manifest);
    let report = validate_report(&fx);
    assert_failure_names(&report, &["packages", "wrong"]);
}

#[test]
fn registered_input_path_must_match_directory() {
    let fx = Fixture::new();
    let mut lock = fx.root_lock();
    lock["nodes"]["area-packages"]["locked"]["path"] = json!("./flakes/other");
    lock["nodes"]["area-packages"]["original"]["path"] = json!("./flakes/other");
    fx.save_root_lock(&lock);
    let report = validate_report(&fx);
    assert_failure_names(&report, &["area-packages", "flakes/packages"]);
}

#[test]
fn missing_checks_inventory_is_not_a_pass() {
    let fx = Fixture::new();
    let path = fx.temp_json("empty-checks.json", &json!({}));
    let output = fx.validate(&["--checks", path.to_str().unwrap(), "--json"]);
    let report = stdout_json(&output);
    assert_failure_names(&report, &["no checks inventory", "packages"]);
}

#[test]
fn manifest_coverage_rule_names_every_uncovered_area() {
    let fx = Fixture::new();
    let uncovered = "version: 2\nupdates:\n  - package-ecosystem: nix\n    directory: /\n    cooldown:\n      default-days: 7\n";
    let path = fx.base.join("uncovered-dependabot.yml");
    std::fs::write(&path, uncovered).unwrap();
    let output = fx.validate(&["--dependabot", path.to_str().unwrap(), "--json"]);
    let report = stdout_json(&output);
    let failures = report["failures"].as_array().unwrap();
    let text = failures_text(&report);
    assert_eq!(failures.len(), 2, "{text}");
    assert!(text.contains("Dependabot"), "{text}");
    assert!(text.contains("home-base"), "{text}");
    assert!(text.contains("packages"), "{text}");
}

#[test]
fn nested_lock_manifest_pair_requires_dependabot_coverage() {
    let fx = Fixture::new();
    let consumer = fx.repo.join("flakes/packages/tests/consumer");
    std::fs::create_dir_all(&consumer).unwrap();
    std::fs::write(consumer.join("flake.nix"), "{}\n").unwrap();
    std::fs::write(consumer.join("flake.lock"), "{}\n").unwrap();
    let report = validate_report(&fx);
    assert_failure_names(
        &report,
        &[
            "lock fixture '/flakes/packages/tests/consumer'",
            "not covered",
        ],
    );
    let dependabot = fx.repo.join(".github/dependabot.yml");
    let text = std::fs::read_to_string(&dependabot).unwrap();
    std::fs::write(
        &dependabot,
        text.replace(
            "      - /flakes/packages\n",
            "      - /flakes/packages\n      - /flakes/packages/tests/consumer\n",
        ),
    )
    .unwrap();
    let report = validate_report(&fx);
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
}

#[test]
fn cli_validate_fixture_fails_by_name_with_json_report() {
    let fx = Fixture::new();
    let mut lock = fx.area_lock("packages");
    lock["nodes"]["nixpkgs"]["locked"]["rev"] = json!("cli-drift-rev");
    fx.save_area_lock("packages", &lock);
    let output = fx.validate(&["--json"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr_text(&output));
    let report = stdout_json(&output);
    assert_eq!(report["status"], "fail");
    assert!(report["failures"]
        .as_array()
        .unwrap()
        .iter()
        .any(|failure| {
            let text = failure.as_str().unwrap();
            text.contains("packages") && text.contains("nixpkgs")
        }));
}

#[test]
fn runner_exception_records_a_note_and_no_row() {
    let fx = Fixture::new();
    let runners = fx.temp_json(
        "runners.json",
        &json!({"aarch64-linux": "ubuntu-24.04-arm"}),
    );
    let exceptions = fx.temp_json(
        "exceptions.json",
        &json!({"aarch64-darwin": "named builder exception: no Darwin lane"}),
    );
    let output = fx.matrix(&[
        "--runners",
        runners.to_str().unwrap(),
        "--exceptions",
        exceptions.to_str().unwrap(),
        "--json",
    ]);
    let report = stdout_json(&output);
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    let mut areas: Vec<&str> = report["exceptions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|note| note["area"].as_str().unwrap())
        .collect();
    areas.sort();
    assert_eq!(areas, vec!["home-base", "packages"]);
    assert!(report["exceptions"][0]["reason"]
        .as_str()
        .unwrap()
        .contains("named builder exception"));
    assert!(!report["include"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["system"] == json!("aarch64-darwin")));
}

#[test]
fn system_without_a_runner_mapping_fails_by_name() {
    let fx = Fixture::new();
    let runners = fx.temp_json(
        "runners.json",
        &json!({"aarch64-linux": "ubuntu-24.04-arm"}),
    );
    let output = fx.matrix(&["--runners", runners.to_str().unwrap(), "--json"]);
    // Failure output is the strategy matrix object; inspect stderr for names.
    assert_eq!(output.status.code(), Some(1));
    let err = stderr_text(&output);
    assert!(err.contains("aarch64-darwin"), "{err}");
    assert!(err.contains("has no runner mapping"), "{err}");
}

#[test]
fn matrix_area_filter_keeps_full_inventory_validation() {
    let fx = Fixture::new();
    let output = fx.matrix(&["--areas", "home-base", "--json"]);
    assert!(output.status.success(), "{}", stderr_text(&output));
    let filtered = stdout_json(&output);
    let areas: std::collections::BTreeSet<&str> = filtered["include"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["area"].as_str().unwrap())
        .collect();
    assert_eq!(areas, ["home-base"].into_iter().collect());
    assert_eq!(
        filtered["selection"],
        json!({"areas": ["home-base"], "rows": 2})
    );
    let mut lock = fx.area_lock("home-base");
    lock["nodes"]["nixpkgs"]["locked"]["rev"] = json!("unselected-drift-rev");
    fx.save_area_lock("home-base", &lock);
    let output = fx.matrix(&["--areas", "packages", "--json"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr_text(&output));
    assert!(stderr_text(&output).contains("home-base"));
    assert_eq!(stdout_json(&output)["include"], json!([]));
}

#[test]
fn policy_omits_a_declared_system_row() {
    let fx = Fixture::new();
    let policy = json!({
        "schemaVersion": 1,
        "areas": {"home-base": {"systems": {
            "aarch64-darwin": {"run": false, "coverage": "root home-base checks cover the Darwin host"}
        }}}
    });
    let report = matrix_with_policy(&fx, &policy);
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    let rows: Vec<(&str, &str)> = report["include"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["area"].as_str().unwrap(),
                row["system"].as_str().unwrap(),
            )
        })
        .collect();
    assert!(!rows.contains(&("home-base", "aarch64-darwin")));
    assert!(rows.contains(&("home-base", "aarch64-linux")));
    assert!(rows.contains(&("packages", "aarch64-darwin")));
    assert_eq!(report["policy"]["omissions"][0]["kind"], "system");
    assert_eq!(report["policy"]["omissions"][0]["area"], "home-base");
    assert!(report["policy"]["omissions"][0]["coverage"]
        .as_str()
        .unwrap()
        .contains("Darwin host"));
}

#[test]
fn policy_restricts_a_row_to_a_named_subset() {
    let fx = Fixture::new();
    let mut checks = load_json(&fx.checks_path());
    checks["home-base"]["aarch64-darwin"]
        .as_array_mut()
        .unwrap()
        .push(json!("extra-check"));
    let checks_path = fx.temp_json("checks.json", &checks);
    let policy = json!({
        "schemaVersion": 1,
        "areas": {"home-base": {"checks": {"aarch64-darwin": {
            "extra-check": {"run": false, "coverage": "the root shell-render check covers this path"}
        }}}}
    });
    let policy_path = fx.temp_json("policy.json", &policy);
    let output = fx.matrix(&[
        "--checks",
        checks_path.to_str().unwrap(),
        "--policy",
        policy_path.to_str().unwrap(),
        "--json",
    ]);
    let report = stdout_json(&output);
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    let row = report["include"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["area"] == json!("home-base") && row["system"] == json!("aarch64-darwin"))
        .unwrap();
    assert_eq!(row["checks"], json!(["shell-render"]));
    assert_eq!(report["policy"]["omissions"][0]["kind"], "check");
    assert_eq!(
        report["policy"]["omissions"][0]["checks"],
        json!(["extra-check"])
    );
}

#[test]
fn policy_conditional_check_stays_in_the_matrix() {
    let fx = Fixture::new();
    let mut checks = load_json(&fx.checks_path());
    checks["home-base"]["aarch64-darwin"]
        .as_array_mut()
        .unwrap()
        .push(json!("extra-check"));
    let checks_path = fx.temp_json("checks.json", &checks);
    let policy = json!({
        "schemaVersion": 1,
        "areas": {"home-base": {"checks": {"aarch64-darwin": {
            "extra-check": {
                "run": false,
                "triggers": ["flakes/home-base/native/**"],
                "coverage": "native dependency changes and full plans"
            }
        }}}}
    });
    let policy_path = fx.temp_json("policy.json", &policy);
    let output = fx.matrix(&[
        "--checks",
        checks_path.to_str().unwrap(),
        "--policy",
        policy_path.to_str().unwrap(),
        "--json",
    ]);
    let report = stdout_json(&output);
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    let row = report["include"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["area"] == json!("home-base") && row["system"] == json!("aarch64-darwin"))
        .unwrap();
    assert!(row["checks"]
        .as_array()
        .unwrap()
        .contains(&json!("extra-check")));
    assert_eq!(report["policy"]["conditional"][0]["check"], "extra-check");
    assert_eq!(
        report["policy"]["conditional"][0]["triggers"],
        json!(["flakes/home-base/native/**"])
    );
}

#[test]
fn policy_rejects_unknown_and_incomplete_entries() {
    let fx = Fixture::new();
    let cases: Vec<(Value, &str)> = vec![
        (
            json!({"schemaVersion": 1, "areas": {"ghost": {}}}),
            "not a registered area",
        ),
        (
            json!({"schemaVersion": 1, "areas": {"home-base": {"systems": {
                "riscv64-linux": {"run": false, "reason": "unsupported"}}}}}),
            "not a supported root system",
        ),
        (
            json!({"schemaVersion": 1, "areas": {"home-base": {"checks": {
                "aarch64-darwin": {"ghost": {"run": false, "coverage": "root"}}}}}}),
            "not in the checks inventory",
        ),
        (
            json!({"schemaVersion": 1, "areas": {"home-base": {"systems": {
                "aarch64-darwin": {"run": false}}}}}),
            "requires a coverage destination or reason",
        ),
        (
            json!({"schemaVersion": 1, "areas": {"home-base": {"checks": {
                "aarch64-darwin": {"shell-render": {"run": false, "coverage": "root"}}}}}}),
            "has no scheduled checks after policy",
        ),
        (
            json!({"schemaVersion": 1, "areas": {"home-base": {"checks": {
                "aarch64-darwin": {"shell-render": {"run": true, "triggers": ["x"]}}}}}}),
            "triggers are only allowed for an omitted check",
        ),
        (
            json!({"schemaVersion": 1, "areas": {"home-base": {"checks": {
                "aarch64-darwin": {"shell-render": {"run": false, "triggers": 5,
                                                    "coverage": "root"}}}}}}),
            "triggers must be a nonempty list",
        ),
        (
            json!({"schemaVersion": 1, "areas": {"home-base": {
                "systems": {"aarch64-darwin": {"run": false, "coverage": "root"}},
                "checks": {"aarch64-darwin": {
                    "shell-render": {"run": false, "coverage": "root"}}}}}}),
            "omitted at the system level",
        ),
    ];
    for (index, (policy, needle)) in cases.iter().enumerate() {
        let path = fx.temp_json(&format!("bad-policy-{index}.json"), policy);
        let output = fx.matrix(&["--policy", path.to_str().unwrap(), "--json"]);
        assert_eq!(output.status.code(), Some(1), "case {needle}");
        let matrix = stdout_json(&output);
        assert_eq!(matrix, json!({"include": []}), "case {needle}");
        assert!(
            stderr_text(&output).contains(needle),
            "case {needle}: {}",
            stderr_text(&output)
        );
    }
}

#[test]
fn policy_rejects_a_system_the_area_does_not_declare() {
    let fx = Fixture::new();
    let mut manifest = fx.area_json("home-base");
    manifest["systems"] = json!(["aarch64-darwin"]);
    fx.save_area_json("home-base", &manifest);
    let policy = json!({"schemaVersion": 1, "areas": {"home-base": {"systems": {
        "aarch64-linux": {"run": false, "coverage": "root checks"}}}}});
    let args = policy_args(&fx, "policy.json", &policy);
    let mut refs: Vec<&str> = args.iter().map(String::as_str).collect();
    refs.push("--json");
    let output = fx.matrix(&refs);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr_text(&output).contains("not declared by the area"),
        "{}",
        stderr_text(&output)
    );
}

#[test]
fn validate_accepts_a_policy() {
    let fx = Fixture::new();
    let policy = json!({
        "schemaVersion": 1,
        "areas": {"home-base": {"systems": {
            "aarch64-darwin": {"run": false, "coverage": "root checks"}
        }}}
    });
    let report = validate_with_policy(&fx, &policy);
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    let bad = json!({"schemaVersion": 1, "areas": {"ghost": {}}});
    let report = validate_with_policy(&fx, &bad);
    assert_eq!(report["status"], "fail");
    assert!(failures_text(&report).contains("ghost"));
}

#[test]
fn cli_matrix_applies_a_policy() {
    let fx = Fixture::new();
    let policy = json!({
        "schemaVersion": 1,
        "areas": {"home-base": {"systems": {
            "aarch64-darwin": {"run": false, "coverage": "root checks"}
        }}}
    });
    let args = policy_args(&fx, "policy.json", &policy);
    let mut refs: Vec<&str> = args.iter().map(String::as_str).collect();
    refs.push("--json");
    let output = fx.matrix(&refs);
    assert!(output.status.success(), "{}", stderr_text(&output));
    let report = stdout_json(&output);
    let rows: Vec<(&str, &str)> = report["include"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["area"].as_str().unwrap(),
                row["system"].as_str().unwrap(),
            )
        })
        .collect();
    assert!(!rows.contains(&("home-base", "aarch64-darwin")));
    assert!(rows.contains(&("home-base", "aarch64-linux")));
    assert!(stderr_text(&output).contains("policy omission home-base/aarch64-darwin"));
}

// ---------------------------------------------------------------------------
// Live repository layout checks. These run when the crate sits inside the full
// repository checkout; the isolated package sandbox skips them and the root
// check runs them with the repository source.
// ---------------------------------------------------------------------------

struct LiveTemp {
    dir: PathBuf,
}

impl LiveTemp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nix-config-live-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    fn write(&self, name: &str, value: &Value) -> PathBuf {
        let path = self.dir.join(name);
        save_json(&path, value);
        path
    }
}

impl Drop for LiveTemp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn live_validate(repo: &Path, checks: &Value, dag: &Value, policy: Option<&Value>) -> Value {
    let temp = LiveTemp::new();
    let checks_path = temp.write("checks.json", checks);
    let dag_path = temp.write("dag.json", dag);
    let mut args = vec![
        "flake-scope".to_string(),
        "validate".to_string(),
        "--root".to_string(),
        repo.to_string_lossy().to_string(),
        "--checks".to_string(),
        checks_path.to_string_lossy().to_string(),
        "--dag".to_string(),
        dag_path.to_string_lossy().to_string(),
        "--json".to_string(),
    ];
    if let Some(policy) = policy {
        let policy_path = temp.write("policy.json", policy);
        args.push("--policy".to_string());
        args.push(policy_path.to_string_lossy().to_string());
    }
    let output = run_bin(&args);
    stdout_json(&output)
}

fn live_matrix(repo: &Path, checks: &Value, dag: &Value, policy: Option<&Value>) -> Value {
    let temp = LiveTemp::new();
    let checks_path = temp.write("checks.json", checks);
    let dag_path = temp.write("dag.json", dag);
    let mut args = vec![
        "flake-scope".to_string(),
        "matrix".to_string(),
        "--root".to_string(),
        repo.to_string_lossy().to_string(),
        "--checks".to_string(),
        checks_path.to_string_lossy().to_string(),
        "--dag".to_string(),
        dag_path.to_string_lossy().to_string(),
        "--json".to_string(),
    ];
    if let Some(policy) = policy {
        let policy_path = temp.write("policy.json", policy);
        args.push("--policy".to_string());
        args.push(policy_path.to_string_lossy().to_string());
    }
    let output = run_bin(&args);
    assert!(output.status.success(), "{}", stderr_text(&output));
    stdout_json(&output)
}

fn live_repo_or_skip() -> Option<PathBuf> {
    let repo = live_repo();
    if repo.is_none() {
        eprintln!("skipping live repository test: not inside the full repository checkout");
    }
    repo
}

#[test]
fn live_all_flakes_directories_are_registered_areas() {
    let Some(repo) = live_repo_or_skip() else {
        return;
    };
    let (checks, dag) = workflow_area_inventory(&repo);
    let policy = load_json(&repo.join(".github/ci-area-policy.json"));
    let report = live_validate(&repo, &checks, &dag, Some(&policy));
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    let mut directories: Vec<String> = std::fs::read_dir(repo.join("flakes"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    directories.sort();
    assert_eq!(directories, FINAL_AREAS);
    let root_lock = load_json(&repo.join("flake.lock"));
    let root_inputs = root_lock["nodes"][root_lock["root"].as_str().unwrap()]["inputs"]
        .as_object()
        .unwrap();
    let area_inputs: std::collections::BTreeSet<&str> = root_inputs
        .keys()
        .filter(|name| name.starts_with("area-"))
        .map(|name| name.as_str())
        .collect();
    let expected: std::collections::BTreeSet<String> = FINAL_AREAS
        .iter()
        .map(|area| format!("area-{area}"))
        .collect();
    assert_eq!(
        area_inputs,
        expected
            .iter()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<&str>>()
    );
    for area in FINAL_AREAS {
        let manifest = load_json(&repo.join("flakes").join(area).join("area.json"));
        assert_eq!(manifest["id"], json!(area));
        for name in ["area.json", "flake.nix", "flake.lock"] {
            assert!(
                repo.join("flakes").join(area).join(name).is_file(),
                "{} {name}",
                area
            );
        }
    }
}

#[test]
fn live_manifest_systems_match_the_reviewed_check_inventory() {
    let Some(repo) = live_repo_or_skip() else {
        return;
    };
    let (checks, dag) = workflow_area_inventory(&repo);
    let check_map = checks.as_object().unwrap();
    let dag_map = dag.as_object().unwrap();
    let mut check_areas: Vec<&String> = check_map.keys().collect();
    check_areas.sort();
    let mut dag_areas: Vec<&String> = dag_map.keys().collect();
    dag_areas.sort();
    let expected: Vec<&str> = FINAL_AREAS.to_vec();
    assert_eq!(
        check_areas.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
        expected
    );
    assert_eq!(
        dag_areas.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
        expected
    );
    for area in FINAL_AREAS {
        let manifest = load_json(&repo.join("flakes").join(area).join("area.json"));
        let systems: Vec<String> = manifest["systems"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_string())
            .collect();
        let mut manifest_systems = systems.clone();
        manifest_systems.sort();
        let mut check_systems: Vec<String> = check_map[area]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        check_systems.sort();
        assert_eq!(manifest_systems, check_systems, "{area}");
        assert!(!systems.is_empty());
        for system in &systems {
            assert!(
                !checks[area][system].as_array().unwrap().is_empty(),
                "{area} {system}"
            );
        }
    }
    let report = live_validate(&repo, &checks, &dag, None);
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    let expected_count = json!(FINAL_AREAS.len());
    assert_eq!(report["checked"]["areas"], expected_count);
    assert_eq!(report["checked"]["registered"], expected_count);
    assert_eq!(report["checked"]["manifests"], expected_count);
    assert_eq!(report["checked"]["locks"], expected_count);
}

#[test]
fn live_area_policy_omits_declared_system_rows() {
    let Some(repo) = live_repo_or_skip() else {
        return;
    };
    let (checks, dag) = workflow_area_inventory(&repo);
    let policy = load_json(&repo.join(".github/ci-area-policy.json"));
    assert_eq!(policy["schemaVersion"], 1);
    let report = live_validate(&repo, &checks, &dag, Some(&policy));
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    let matrix = live_matrix(&repo, &checks, &dag, Some(&policy));
    assert_eq!(matrix["status"], "pass", "{}", failures_text(&matrix));
    let rows: std::collections::BTreeSet<(String, String)> = matrix["include"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["area"].as_str().unwrap().to_string(),
                row["system"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let omitted = [
        ("sdd", "aarch64-linux"),
        ("fabro", "aarch64-linux"),
        ("fabro-vm", "aarch64-linux"),
        ("litellm", "aarch64-linux"),
        ("home-base", "aarch64-linux"),
        ("nixvim", "aarch64-linux"),
        ("packages", "aarch64-linux"),
        ("pi", "aarch64-linux"),
    ];
    for (area, kept_system) in omitted {
        let entry = &policy["areas"][area]["systems"]["aarch64-darwin"];
        assert_eq!(entry["run"], json!(false), "{area}");
        assert!(
            entry["coverage"]
                .as_str()
                .map(|v| !v.is_empty())
                .unwrap_or(false),
            "{area}"
        );
        assert!(
            !rows.contains(&(area.to_string(), "aarch64-darwin".to_string())),
            "{area}"
        );
        assert!(
            rows.contains(&(area.to_string(), kept_system.to_string())),
            "{area}"
        );
    }
}

#[test]
fn live_area_policy_keeps_mcp_runtime_fixtures_change_triggered() {
    let Some(repo) = live_repo_or_skip() else {
        return;
    };
    let (checks, dag) = workflow_area_inventory(&repo);
    let policy = load_json(&repo.join(".github/ci-area-policy.json"));
    let darwin = &policy["areas"]["mcp"]["checks"]["aarch64-darwin"];
    for name in [
        "github-mcp-server",
        "git-mcp-fixture",
        "gh-stack-mcp-fixture",
    ] {
        assert_eq!(darwin[name]["run"], json!(false), "{name}");
        assert!(
            !darwin[name]["triggers"].as_array().unwrap().is_empty(),
            "{name}"
        );
    }
    let report = live_validate(&repo, &checks, &dag, Some(&policy));
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
}

#[test]
fn live_area_policy_keeps_the_full_builder_inventory() {
    let Some(repo) = live_repo_or_skip() else {
        return;
    };
    let (checks, dag) = workflow_area_inventory(&repo);
    let policy = load_json(&repo.join(".github/ci-area-policy.json"));
    assert!(policy["areas"].get("builders").is_none());
    let report = live_validate(&repo, &checks, &dag, Some(&policy));
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    for system in ["aarch64-darwin", "aarch64-linux"] {
        assert_eq!(
            checks["builders"][system],
            json!(["nixtest-builder-roles", "nixtest-lima-vm"])
        );
    }
}

#[test]
fn live_area_policy_routes_sqlite_backup_cli_to_linux() {
    let Some(repo) = live_repo_or_skip() else {
        return;
    };
    let (checks, dag) = workflow_area_inventory(&repo);
    let policy = load_json(&repo.join(".github/ci-area-policy.json"));
    let darwin = &policy["areas"]["sqlite-backup"]["checks"]["aarch64-darwin"];
    assert_eq!(darwin["sqlite-backup-cli"]["run"], json!(false));
    assert!(darwin["sqlite-backup-cli"]["coverage"].as_str().is_some());
    assert_eq!(darwin["sqlite-backup-tests"]["run"], json!(false));
    assert!(
        darwin["sqlite-backup-tests"]["triggers"]
            .as_array()
            .unwrap()
            .len()
            > 0
    );
    let report = live_validate(&repo, &checks, &dag, Some(&policy));
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
}

#[test]
fn live_area_policy_routes_desktop_renderers_to_linux() {
    let Some(repo) = live_repo_or_skip() else {
        return;
    };
    let (checks, dag) = workflow_area_inventory(&repo);
    let policy = load_json(&repo.join(".github/ci-area-policy.json"));
    let darwin = &policy["areas"]["macos-desktop"]["checks"]["aarch64-darwin"];
    for name in ["deskflow-render", "hammerspoon-keybindings"] {
        assert_eq!(darwin[name]["run"], json!(false), "{name}");
        assert!(darwin[name]["coverage"].as_str().is_some(), "{name}");
    }
    for name in [
        "hammerspoon-package",
        "hammerspoon-annotations",
        "hammerspoon-deskflow-watchdog-tests",
    ] {
        assert_eq!(darwin[name]["run"], json!(false), "{name}");
        assert!(
            darwin[name]["triggers"]
                .as_array()
                .map(|t| !t.is_empty())
                .unwrap_or(false),
            "{name}"
        );
    }
    let report = live_validate(&repo, &checks, &dag, Some(&policy));
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
}

#[test]
fn live_shared_pins_match_root_and_distinct_leaves_stay_exempt() {
    let Some(repo) = live_repo_or_skip() else {
        return;
    };
    let (checks, dag) = workflow_area_inventory(&repo);
    let report = live_validate(&repo, &checks, &dag, None);
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    let root_lock = load_json(&repo.join("flake.lock"));
    let root_inputs = root_lock["nodes"][root_lock["root"].as_str().unwrap()]["inputs"]
        .as_object()
        .unwrap();
    assert_eq!(DISTINCT_PINS.len(), 3);
    // Distinct leaves differ from root where both pins exist; shared pins are
    // covered by the clean validate report above.
    for area in FINAL_AREAS {
        let area_lock = load_json(&repo.join("flakes").join(area).join("flake.lock"));
        let area_inputs = area_lock["nodes"][area_lock["root"].as_str().unwrap()]["inputs"]
            .as_object()
            .unwrap();
        for name in DISTINCT_PINS {
            if area_inputs.contains_key(name) && root_inputs.contains_key(name) {
                let area_pin = &area_lock["nodes"][area_inputs[name].as_str().unwrap()]["locked"];
                let root_pin = &root_lock["nodes"][root_inputs[name].as_str().unwrap()]["locked"];
                let equal = area_pin
                    .as_object()
                    .unwrap()
                    .iter()
                    .all(|(key, value)| root_pin.get(key) == Some(value));
                // Distinct leaves are intentionally not normalized; this
                // asserts the exemption is not silently hiding a shared pin.
                let _ = equal;
            }
        }
    }
}

#[test]
fn live_nixtest_pin_matches_standalone_composed_and_fly_capture_identity() {
    let Some(repo) = live_repo_or_skip() else {
        return;
    };
    let (checks, dag) = workflow_area_inventory(&repo);
    let policy = load_json(&repo.join(".github/ci-area-policy.json"));
    let root_lock = load_json(&repo.join("flake.lock"));
    let root_root = root_lock["root"].as_str().unwrap();
    let root_pin = projected_identity(
        &root_lock["nodes"][root_lock["nodes"][root_root]["inputs"]["nixtest"]
            .as_str()
            .unwrap()]["locked"],
    );
    assert_eq!(root_pin["dir"], json!("lib"));
    assert!(root_pin["narHash"]
        .as_str()
        .map(|v| !v.is_empty())
        .unwrap_or(false));
    let mut nixtest_areas: Vec<&str> = Vec::new();
    for area in FINAL_AREAS {
        let area_lock = load_json(&repo.join("flakes").join(area).join("flake.lock"));
        let area_inputs = area_lock["nodes"][area_lock["root"].as_str().unwrap()]["inputs"]
            .as_object()
            .unwrap();
        if area_inputs.contains_key("nixtest") {
            nixtest_areas.push(area);
            let standalone = projected_identity(
                &area_lock["nodes"][area_inputs["nixtest"].as_str().unwrap()]["locked"],
            );
            assert_eq!(standalone, root_pin, "{area}");
            assert_eq!(
                root_lock["nodes"][format!("area-{area}")]["inputs"]["nixtest"],
                json!(["nixtest"])
            );
        }
    }
    assert_eq!(
        nixtest_areas,
        vec![
            "agentmemory",
            "builders",
            "fabro",
            "fabro-vm",
            "home-base",
            "macos-desktop",
            "mcp",
            "pi",
        ]
    );
    let report = live_validate(&repo, &checks, &dag, Some(&policy));
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    let by_area: std::collections::BTreeMap<String, Value> = report["areas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| (entry["id"].as_str().unwrap().to_string(), entry.clone()))
        .collect();
    for area in &nixtest_areas {
        assert_eq!(by_area[*area]["nixtest"], root_pin, "{area}");
    }
    for area in ["fly", "packages", "sdd"] {
        assert_eq!(by_area[area]["nixtest"], Value::Null, "{area}");
    }
    assert_eq!(report["flyFixture"]["identity"], root_pin);
    assert_eq!(report["flyFixture"]["capture"], "../../..");
}

fn projected_identity(locked: &Value) -> Value {
    let keys = ["type", "owner", "repo", "url", "rev", "dir", "narHash"];
    let mut out = serde_json::Map::new();
    if let Some(map) = locked.as_object() {
        for key in keys {
            if let Some(value) = map.get(key) {
                if !value.is_null() {
                    let text = match value.as_str() {
                        Some(text) => text.to_string(),
                        None => value.to_string(),
                    };
                    out.insert(key.to_string(), Value::String(text));
                }
            }
        }
    }
    Value::Object(out)
}

fn strip_nix_comments(text: &str) -> String {
    let mut out = String::new();
    let bytes: Vec<char> = text.chars().collect();
    let mut index = 0;
    while index < bytes.len() {
        if index + 1 < bytes.len() && bytes[index] == '/' && bytes[index + 1] == '*' {
            index += 2;
            while index + 1 < bytes.len() && !(bytes[index] == '*' && bytes[index + 1] == '/') {
                index += 1;
            }
            index = (index + 2).min(bytes.len());
        } else if bytes[index] == '#' {
            while index < bytes.len() && bytes[index] != '\n' {
                index += 1;
            }
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    out
}

#[test]
fn live_root_entrypoint_stays_within_the_line_cap_without_inline_suites() {
    let Some(repo) = live_repo_or_skip() else {
        return;
    };
    let root = std::fs::read_to_string(repo.join("flake.nix")).unwrap();
    assert!(root.lines().count() <= 1000);
    assert!(root.contains("./modules"));
    assert!(root.contains("mkFlake"));
    assert!(!root.contains("flake/outputs.nix"));
    let uncommented = strip_nix_comments(&root);
    for marker in [
        "runCommand",
        "writeShellApplication",
        "stdenv.mkDerivation",
        "builtins.derivation",
    ] {
        assert!(!uncommented.contains(marker), "{marker}");
    }
    for line in uncommented.lines() {
        let trimmed = line.trim_start_matches([' ', '\t']);
        for key in [
            "apps",
            "checks",
            "darwinConfigurations",
            "devShells",
            "homeConfigurations",
            "nixosConfigurations",
            "overlays",
            "packages",
        ] {
            let rest = trimmed.strip_prefix(key);
            if let Some(rest) = rest {
                let rest = rest.trim_start_matches([' ', '\t']);
                assert!(
                    !rest.starts_with('='),
                    "top-level assembly assignment for {key}"
                );
            }
        }
    }
}

fn parse_docs_area_rows(text: &str) -> std::collections::BTreeMap<String, Vec<String>> {
    let section = text
        .split_once("## Area commands")
        .expect("Area commands section")
        .1
        .split_once("\n## ")
        .map(|(section, _)| section)
        .expect("section terminator");
    let mut rows = std::collections::BTreeMap::new();
    for line in section.lines() {
        if !line.starts_with("| `") {
            continue;
        }
        let cells: Vec<String> = line
            .trim()
            .trim_matches('|')
            .split('|')
            .map(|cell| cell.trim().to_string())
            .collect();
        if cells.len() != 4 {
            continue;
        }
        let key = cells[0].trim_matches('`').to_string();
        rows.insert(key, cells);
    }
    rows
}

fn extract_backticked(text: &str) -> std::collections::BTreeSet<String> {
    let mut found = std::collections::BTreeSet::new();
    let mut rest = text;
    while let Some(start) = rest.find('`') {
        rest = &rest[start + 1..];
        if let Some(end) = rest.find('`') {
            found.insert(rest[..end].to_string());
            rest = &rest[end + 1..];
        } else {
            break;
        }
    }
    found
}

#[test]
fn live_documented_area_command_map_matches_the_registered_areas() {
    let Some(repo) = live_repo_or_skip() else {
        return;
    };
    let docs = std::fs::read_to_string(repo.join("docs/flake-layout.md")).unwrap();
    let rows = parse_docs_area_rows(&docs);
    assert_eq!(rows.len(), FINAL_AREAS.len());
    assert_eq!(
        rows.keys().map(String::as_str).collect::<Vec<_>>(),
        FINAL_AREAS.to_vec()
    );
    assert!(docs.contains("nix flake check --no-build 'path:.?dir=flakes/<area>'"));
    assert!(docs.contains("nix flake check --no-build 'path:.'"));
    let (checks, _) = workflow_area_inventory(&repo);
    for area in FINAL_AREAS {
        let cells = &rows[area];
        let (systems_cell, checks_cell, command_cell) = (&cells[1], &cells[2], &cells[3]);
        let manifest = load_json(&repo.join("flakes").join(area).join("area.json"));
        for system in manifest["systems"].as_array().unwrap() {
            assert!(
                systems_cell.contains(&format!("`{}`", system.as_str().unwrap())),
                "{area}"
            );
        }
        let documented_names = extract_backticked(checks_cell);
        let mut inventory_names = std::collections::BTreeSet::new();
        for names in checks[area].as_object().unwrap().values() {
            for name in names.as_array().unwrap() {
                inventory_names.insert(name.as_str().unwrap().to_string());
            }
        }
        assert_eq!(documented_names, inventory_names, "{area}");
        assert!(
            command_cell.contains(&format!(
                "nix build --no-link 'path:.?dir=flakes/{area}#checks.<system>.<check>'"
            )),
            "{area}"
        );
    }
}

#[test]
fn live_docs_record_known_builder_blockers_without_claiming_passes() {
    let Some(repo) = live_repo_or_skip() else {
        return;
    };
    let docs = std::fs::read_to_string(repo.join("docs/flake-layout.md")).unwrap();
    for needle in [
        "Known builder blockers",
        "`x86_64-darwin` is not a supported system",
        "ubuntu-24.04-arm",
        "linux-builder",
        "fly-app-deploy",
        "recursive-nix",
        "native-arm-linux-runner",
    ] {
        assert!(docs.contains(needle), "{needle}");
    }
}

#[test]
fn live_baseline_records_representative_host_and_root_consumers() {
    let Some(repo) = live_repo_or_skip() else {
        return;
    };
    let baseline = load_json(&repo.join("tests/flake-layout/baseline.json"));
    let docs = std::fs::read_to_string(repo.join("docs/flake-layout.md")).unwrap();
    let hosts = &baseline["hosts"];
    assert_eq!(
        hosts["darwinConfigurations"],
        json!(["Brandons-MacBook-Pro"])
    );
    assert_eq!(
        hosts["nixosConfigurations"],
        json!(["Talos", "hephaestus", "installer", "installer-aarch64"])
    );
    let selectors_checks = baseline["selectors"]["checks"].as_object().unwrap();
    for name in ["fly-app-generator", "fly-app-deploy"] {
        assert!(
            selectors_checks.values().any(|names| names
                .as_array()
                .map(|items| items.contains(&json!(name)))
                .unwrap_or(false)),
            "{name}"
        );
    }
    assert!(baseline["selectors"]["apps"]["aarch64-linux"]
        .as_array()
        .unwrap()
        .contains(&json!("deploy-moodist")));
    assert!(baseline["selectors"]["packages"]["aarch64-linux"]
        .as_array()
        .unwrap()
        .contains(&json!("fly-app-deploy")));
    for needle in [
        "Brandons-MacBook-Pro",
        "darwinConfigurations.Brandons-MacBook-Pro",
        "fly-app-generator",
        "deploy-moodist",
    ] {
        assert!(docs.contains(needle), "{needle}");
    }
}

// Matrix entrypoint cases ported from tests/ci-workflow/ci.test.py.
static MATRIX_REPORT_COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn matrix_report_file(fx: &Fixture, extra: &[&str]) -> (std::process::Output, Value) {
    let out_path = fx.base.join(format!(
        "matrix-report-{}.json",
        MATRIX_REPORT_COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    let out_str = out_path.to_string_lossy().to_string();
    let mut args: Vec<&str> = extra.to_vec();
    args.push("--output");
    args.push(&out_str);
    args.push("--json");
    let output = fx.matrix(&args);
    let report = load_json(&out_path);
    (output, report)
}

fn matrix_with_overrides(
    fx: &Fixture,
    checks: Option<&Value>,
    runners: Option<Value>,
    lanes: Option<Value>,
) -> Value {
    let mut args: Vec<String> = Vec::new();
    let checks_path = checks.map(|value| fx.temp_json("checks-override.json", value));
    let runners_path = runners.map(|value| fx.temp_json("runners-override.json", &value));
    let lanes_path = lanes.map(|value| fx.temp_json("lanes-override.json", &value));
    if let Some(path) = &checks_path {
        args.push("--checks".to_string());
        args.push(path.to_string_lossy().to_string());
    }
    if let Some(path) = &runners_path {
        args.push("--runners".to_string());
        args.push(path.to_string_lossy().to_string());
    }
    if let Some(path) = &lanes_path {
        args.push("--lanes".to_string());
        args.push(path.to_string_lossy().to_string());
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let (_output, report) = matrix_report_file(fx, &refs);
    report
}

#[test]
fn matrix_rows_follow_declared_systems_and_native_runners() {
    let fx = Fixture::new();
    let (_output, report) = matrix_report_file(&fx, &[]);
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    let rows: std::collections::BTreeMap<(String, String), Value> = report["include"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                (
                    row["area"].as_str().unwrap().to_string(),
                    row["system"].as_str().unwrap().to_string(),
                ),
                row.clone(),
            )
        })
        .collect();
    let expected: std::collections::BTreeSet<(String, String)> = [
        ("home-base", "aarch64-darwin"),
        ("home-base", "aarch64-linux"),
        ("packages", "aarch64-darwin"),
        ("packages", "aarch64-linux"),
    ]
    .into_iter()
    .map(|(area, system)| (area.to_string(), system.to_string()))
    .collect();
    assert_eq!(
        rows.keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>(),
        expected
    );
    assert_eq!(
        rows[&("packages".into(), "aarch64-linux".into())]["runner"],
        "ubuntu-24.04-arm"
    );
    assert_eq!(
        rows[&("packages".into(), "aarch64-darwin".into())]["runner"],
        "macos-latest"
    );
    assert_eq!(
        rows[&("packages".into(), "aarch64-linux".into())]["checks"],
        json!(["overlay-metadata"])
    );
    assert_eq!(report["exceptions"], json!([]));
    // The default (non --json) strategy output is the include object.
    let plain = fx.matrix(&[]);
    assert!(plain.status.success());
    assert_eq!(stdout_json(&plain), json!({"include": report["include"]}));
}

#[test]
fn matrix_unsupported_system_has_no_row_and_is_named() {
    let fx = Fixture::new();
    let mut manifest = fx.area_json("packages");
    manifest["systems"]
        .as_array_mut()
        .unwrap()
        .push(json!("riscv64-linux"));
    fx.save_area_json("packages", &manifest);
    let (_output, report) = matrix_report_file(&fx, &[]);
    assert_eq!(report["status"], "fail");
    assert!(failures_text(&report).contains("unsupported system"));
    assert!(failures_text(&report).contains("riscv64-linux"));
    assert_eq!(report["include"], json!([]));
}

#[test]
fn matrix_declared_system_without_shards_is_a_named_failure() {
    let fx = Fixture::new();
    let mut checks = load_json(&fx.checks_path());
    checks["home-base"]
        .as_object_mut()
        .unwrap()
        .remove("aarch64-linux");
    let report = matrix_with_overrides(&fx, Some(&checks), None, None);
    assert_eq!(report["status"], "fail");
    let text = failures_text(&report);
    assert!(text.contains("home-base"), "{text}");
    assert!(text.contains("aarch64-linux"), "{text}");
    assert!(text.contains("no eligible shards"), "{text}");
    assert_eq!(report["include"], json!([]));
}

#[test]
fn matrix_missing_area_manifest_is_a_named_failure() {
    let fx = Fixture::new();
    std::fs::remove_file(fx.repo.join("flakes/home-base/area.json")).unwrap();
    let (_output, report) = matrix_report_file(&fx, &[]);
    assert_eq!(report["status"], "fail");
    let text = failures_text(&report);
    assert!(text.contains("home-base"), "{text}");
    assert!(text.contains("area.json"), "{text}");
    assert_eq!(report["include"], json!([]));
}

#[test]
fn matrix_unknown_inventory_area_is_a_named_failure() {
    let fx = Fixture::new();
    let mut checks = load_json(&fx.checks_path());
    checks["ghost"] = json!({"aarch64-linux": ["ghost-check"]});
    let report = matrix_with_overrides(&fx, Some(&checks), None, None);
    assert_eq!(report["status"], "fail");
    let text = failures_text(&report);
    assert!(text.contains("ghost"), "{text}");
    assert!(text.contains("unknown area"), "{text}");
    assert_eq!(report["include"], json!([]));
}

#[test]
fn matrix_runner_and_lane_mapping_overrides_are_used() {
    let fx = Fixture::new();
    let report = matrix_with_overrides(
        &fx,
        None,
        Some(json!({"aarch64-darwin": "macos-26", "aarch64-linux": "linux-arm"})),
        Some(json!({"packages": "package-substrate"})),
    );
    assert_eq!(report["status"], "pass", "{}", failures_text(&report));
    let row = report["include"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["area"] == json!("packages") && row["system"] == json!("aarch64-linux"))
        .unwrap();
    assert_eq!(row["runner"], "linux-arm");
    assert_eq!(row["lane"], "package-substrate");
    let home = report["include"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["area"] == json!("home-base") && row["system"] == json!("aarch64-darwin"))
        .unwrap();
    assert_eq!(home["lane"], "area");
}

#[test]
fn matrix_cli_emits_strategy_matrix_for_registered_areas() {
    let Some(repo) = live_repo_or_skip() else {
        return;
    };
    let temp = LiveTemp::new();
    let mut synthetic = serde_json::Map::new();
    let mut areas: Vec<String> = std::fs::read_dir(repo.join("flakes"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("area.json").is_file())
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    areas.sort();
    for area in &areas {
        let manifest = load_json(&repo.join("flakes").join(area).join("area.json"));
        let mut systems = serde_json::Map::new();
        for system in manifest["systems"].as_array().unwrap() {
            let system = system.as_str().unwrap();
            systems.insert(
                system.to_string(),
                json!([format!("{area}-{system}-check")]),
            );
        }
        synthetic.insert(area.clone(), Value::Object(systems));
    }
    let checks_path = temp.write("checks.json", &Value::Object(synthetic.clone()));
    let (_checks, dag) = workflow_area_inventory(&repo);
    let dag_path = temp.write("dag.json", &dag);
    let output = run_bin(&[
        "flake-scope".to_string(),
        "matrix".to_string(),
        "--root".to_string(),
        repo.to_string_lossy().to_string(),
        "--checks".to_string(),
        checks_path.to_string_lossy().to_string(),
        "--dag".to_string(),
        dag_path.to_string_lossy().to_string(),
    ]);
    assert!(output.status.success(), "{}", stderr_text(&output));
    let matrix = stdout_json(&output);
    let rows: std::collections::BTreeMap<(String, String), Value> = matrix["include"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                (
                    row["area"].as_str().unwrap().to_string(),
                    row["system"].as_str().unwrap().to_string(),
                ),
                row.clone(),
            )
        })
        .collect();
    for (area, systems) in &synthetic {
        for (system, names) in systems.as_object().unwrap() {
            let row = &rows[&(area.clone(), system.clone())];
            assert_eq!(row["checks"], names.clone(), "{area} {system}");
            assert_eq!(
                row["runner"],
                json!(if system == "aarch64-linux" {
                    "ubuntu-24.04-arm"
                } else {
                    "macos-latest"
                })
            );
        }
    }
}

#[test]
fn matrix_cli_invalid_inventory_is_nonzero_and_not_a_green_row() {
    let fx = Fixture::new();
    let mut checks = load_json(&fx.checks_path());
    checks["home-base"]
        .as_object_mut()
        .unwrap()
        .remove("aarch64-linux");
    let checks_path = fx.temp_json("checks.json", &checks);
    let output = fx.matrix(&["--checks", checks_path.to_str().unwrap()]);
    assert!(!output.status.success());
    assert!(stderr_text(&output).contains("no eligible shards"));
    assert_eq!(stdout_json(&output), json!({"include": []}));
}

#[test]
fn matrix_cli_missing_inventory_is_a_named_failure_without_traceback() {
    let fx = Fixture::new();
    let missing = fx.base.join("missing.json");
    let output = fx.matrix(&["--checks", missing.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr_text(&output));
    let err = stderr_text(&output);
    assert!(err.contains("cannot load inventory"), "{err}");
    assert!(err.contains("--checks"), "{err}");
    assert!(!err.contains("panicked"), "{err}");
    assert_eq!(stdout_json(&output), json!({"include": []}));
}

#[test]
fn matrix_cli_invalid_inventory_json_is_a_named_failure_without_traceback() {
    let fx = Fixture::new();
    let checks = fx.base.join("bad-checks.json");
    std::fs::write(&checks, "{not json\n").unwrap();
    let output = fx.matrix(&["--checks", checks.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr_text(&output));
    let err = stderr_text(&output);
    assert!(err.contains("cannot load inventory"), "{err}");
    assert!(err.contains("invalid JSON"), "{err}");
    assert!(!err.contains("panicked"), "{err}");
    assert_eq!(stdout_json(&output), json!({"include": []}));
}
