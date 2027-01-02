mod support;

use regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use support::*;

fn ci_text(repo: &Path) -> String {
    std::fs::read_to_string(repo.join(".github/workflows/ci.yml")).expect("read ci.yml")
}

fn validate_inventory_cli(inventory: &Value) -> (bool, String) {
    let temp = TempDir::new("inventory");
    let inv_path = temp.path.join("inventory.json");
    save_json(&inv_path, inventory);
    let selectors = inventory["selectors"]
        .as_object()
        .map(|map| {
            let mut names: Vec<String> = map.keys().cloned().collect();
            names.sort();
            names
        })
        .unwrap_or_default();
    let live_path = temp.path.join("live.json");
    save_json(&live_path, &json!(selectors));
    let output = run_bin(&[
        "ci-plan".to_string(),
        "check-inventory".to_string(),
        "--inventory".to_string(),
        inv_path.to_string_lossy().to_string(),
        "--live".to_string(),
        live_path.to_string_lossy().to_string(),
    ]);
    (
        output.status.success(),
        format!("{}{}", stdout_text(&output), stderr_text(&output)),
    )
}

#[test]
fn inventory_workflow_covers_all_areas() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let (checks, dag) = workflow_area_inventory(&repo);
    let areas = area_directories(&repo);
    let check_keys: Vec<String> = checks.as_object().unwrap().keys().cloned().collect();
    assert_eq!(check_keys, areas);
    let dag_keys: Vec<String> = dag.as_object().unwrap().keys().cloned().collect();
    assert_eq!(dag_keys, areas);
    for area in &areas {
        let manifest = load_json(&repo.join("flakes").join(area).join("area.json"));
        let check_systems: Vec<String> =
            checks[area].as_object().unwrap().keys().cloned().collect();
        let manifest_systems: Vec<String> = manifest["systems"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        assert_eq!(manifest_systems, check_systems, "{area}");
        assert_eq!(manifest["id"], json!(area));
        for names in checks[area].as_object().unwrap().values() {
            assert!(!names.as_array().unwrap().is_empty(), "{area}");
        }
    }
    let _ = text;
}

#[test]
fn inventory_root_check_records_every_lane_and_filtered_name() {
    let Some(repo) = live_repo() else { return };
    let inventory = load_json(&repo.join(".github/ci-root-checks.json"));
    assert_eq!(inventory["schemaVersion"], 1);
    assert_eq!(inventory["system"], "aarch64-darwin");
    assert!(!inventory["fullTriggers"].as_array().unwrap().is_empty());
    assert!(inventory["fullTriggers"]
        .as_array()
        .unwrap()
        .contains(&json!("flake.lock")));
    assert!(inventory["fullTriggers"]
        .as_array()
        .unwrap()
        .contains(&json!(".github/**")));
    assert!(inventory["nixIgnored"]["AGENTS.md"].as_str().unwrap().len() > 0);
    for lane in ["lima-config", "fly-shell"] {
        assert!(!inventory["lanes"][lane]["triggers"]
            .as_array()
            .unwrap()
            .is_empty());
    }
    let pattern = Regex::new(inventory["buildFilter"].as_str().unwrap()).unwrap();
    let mut root: BTreeMap<String, String> = BTreeMap::new();
    for (name, entry) in inventory["selectors"].as_object().unwrap() {
        assert!(!entry["owner"].as_str().unwrap().is_empty(), "{name}");
        if entry["lane"] == json!("root") {
            let system = entry
                .get("system")
                .and_then(Value::as_str)
                .unwrap_or("aarch64-darwin")
                .to_string();
            root.insert(name.clone(), system);
            assert!(!pattern.is_match(name), "{name}");
            assert!(!entry["triggers"].as_array().unwrap().is_empty(), "{name}");
        } else {
            assert!(!entry["reason"].as_str().unwrap().is_empty(), "{name}");
            assert!(pattern.is_match(name), "{name}");
        }
    }
    assert_eq!(root.len(), 66);
    assert_eq!(root.values().filter(|s| *s == "aarch64-darwin").count(), 60);
    assert_eq!(root.values().filter(|s| *s == "aarch64-linux").count(), 6);
    assert_eq!(
        root.get("dependency-cooldown").map(String::as_str),
        Some("aarch64-linux")
    );
    assert_eq!(
        root.get("nixvim-config").map(String::as_str),
        Some("aarch64-darwin")
    );
    assert!(inventory["linuxIgnored"].get("fly-app-generator").is_some());
    for name in [
        "sqlite-backup-verify-wiring",
        "nixvim-config",
        "nixtest-root-agentmemory-matrix",
        "nixtest-root-ast-grep",
        "nixtest-root-fly-source",
        "nixtest-root-gh-stack",
        "nixtest-root-grep-app",
        "nixtest-root-litellm-catalog",
        "nixtest-root-git-mcp-signing",
        "nixtest-root-pi",
        "nixtest-root-personal-tailscale",
        "nixtest-root-lima",
        "sops-single-file-per-config",
        "sops-store-closure",
        "sync-sops-nix-from-1password",
        "sysupdate-rsync-ingress-host-wiring",
    ] {
        assert_eq!(
            root.get(name).map(String::as_str),
            Some("aarch64-darwin"),
            "{name}"
        );
    }
    assert!(!root.contains_key("lima-vm-config-validate"));
    assert!(ci_text(&repo).contains("root-selectors"));
}

#[test]
fn inventory_lockfile_hash_inventory_maps_reviewed_dependency_outputs() {
    let Some(repo) = live_repo() else { return };
    let inventory = load_json(&repo.join(".github/ci-lockfile-hashes.json"));
    assert_eq!(inventory["schemaVersion"], 1);
    let output = run_bin(&[
        "ci-plan".to_string(),
        "verify-lockfile-hashes".to_string(),
        "--root".to_string(),
        repo.to_string_lossy().to_string(),
        "--inventory".to_string(),
        ".github/ci-lockfile-hashes.json".to_string(),
        "--packages".to_string(),
        "[]".to_string(),
    ]);
    assert!(output.status.success(), "{}", stderr_text(&output));
    assert!(stdout_text(&output).contains("no packages selected"));
    let entries: BTreeMap<String, Value> = inventory["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| (entry["id"].as_str().unwrap().to_string(), entry.clone()))
        .collect();
    let mut ids: Vec<&String> = entries.keys().collect();
    ids.sort();
    assert_eq!(
        ids,
        vec![
            "gh-stack-mcp",
            "mcpproxy-purge-tool-calls",
            "pi-lens",
            "pi-mcpproxy-go",
            "rpiv-ask-user-question",
            "rpiv-todo",
        ]
    );
    let expected: Vec<(&str, [&str; 4])> = vec![
        (
            "gh-stack-mcp",
            [
                "flakes/mcp",
                "goModules",
                "flakes/mcp/pkgs/mcp-servers.nix",
                "vendorHash",
            ],
        ),
        (
            "mcpproxy-purge-tool-calls",
            [
                "flakes/mcp",
                "goModules",
                "flakes/mcp/pkgs/mcp-servers.nix",
                "vendorHash",
            ],
        ),
        (
            "pi-lens",
            [
                "flakes/pi",
                "npmDeps",
                "flakes/pi/pkgs/pi-lens.nix",
                "npmDepsHash",
            ],
        ),
        (
            "pi-mcpproxy-go",
            [
                "flakes/pi",
                "npmDeps",
                "flakes/pi/pkgs/pi-mcpproxy-go.nix",
                "npmDepsHash",
            ],
        ),
        (
            "rpiv-ask-user-question",
            [
                "flakes/pi",
                "npmDeps",
                "flakes/pi/pkgs/rpiv-ask-user-question.nix",
                "npmDepsHash",
            ],
        ),
        (
            "rpiv-todo",
            [
                "flakes/pi",
                "npmDeps",
                "flakes/pi/pkgs/rpiv-todo.nix",
                "npmDepsHash",
            ],
        ),
    ];
    for (package_id, fields) in expected {
        let entry = &entries[package_id];
        assert_eq!(entry["flake"], json!(fields[0]), "{package_id}");
        assert_eq!(entry["output"], json!(fields[1]), "{package_id}");
        assert_eq!(entry["hashFile"], json!(fields[2]), "{package_id}");
        assert_eq!(entry["hashField"], json!(fields[3]), "{package_id}");
        let hash_file = repo.join(fields[2]);
        assert!(hash_file.is_file(), "{package_id}");
        assert!(
            std::fs::read_to_string(&hash_file)
                .unwrap()
                .contains(fields[3]),
            "{package_id}"
        );
    }
    assert_eq!(
        entries["gh-stack-mcp"]["paths"],
        json!([
            "flakes/mcp/pkgs/gh-stack-mcp/go.mod",
            "flakes/mcp/pkgs/gh-stack-mcp/go.sum",
        ])
    );
    for entry in inventory["entries"].as_array().unwrap() {
        assert!(!entry["paths"].as_array().unwrap().is_empty());
    }
}

#[test]
fn inventory_check_inventory_fails_by_name_on_drift() {
    let Some(repo) = live_repo() else { return };
    let root_checks = repo.join(".github/ci-root-checks.json");
    let inventory = load_json(&root_checks);
    let mut live: Vec<String> = inventory["selectors"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    live.sort();
    let temp = TempDir::new("check-inventory");
    let live_path = temp.path.join("live.json");
    let run = |live_value: &Value, system: Option<&str>| {
        save_json(&live_path, live_value);
        let mut args = vec![
            "ci-plan".to_string(),
            "check-inventory".to_string(),
            "--inventory".to_string(),
            root_checks.to_string_lossy().to_string(),
            "--live".to_string(),
            live_path.to_string_lossy().to_string(),
        ];
        if let Some(system) = system {
            args.push("--system".to_string());
            args.push(system.to_string());
        }
        run_bin(&args)
    };
    let result = run(&json!(live), None);
    assert!(result.status.success(), "{}", stderr_text(&result));

    let mut with_ghost = live.clone();
    with_ghost.push("ghost-check".to_string());
    let missing = run(&json!(with_ghost), None);
    assert!(!missing.status.success());
    assert!(stderr_text(&missing).contains("ghost-check"));

    let missing_darwin: Vec<String> = live
        .iter()
        .filter(|name| *name != "nixvim-config")
        .cloned()
        .collect();
    let extra = run(&json!(missing_darwin), None);
    assert!(!extra.status.success());
    assert!(stderr_text(&extra).contains("nixvim-config"));

    let mut live_linux_set: BTreeSet<String> = live.iter().cloned().collect();
    for name in inventory["linuxIgnored"].as_object().unwrap().keys() {
        live_linux_set.insert(name.clone());
    }
    let live_linux: Vec<String> = live_linux_set.iter().cloned().collect();
    let missing_linux: Vec<String> = live_linux
        .iter()
        .filter(|name| *name != "dependency-cooldown")
        .cloned()
        .collect();
    let darwin_path = temp.path.join("darwin.json");
    save_json(
        &darwin_path,
        &json!(live
            .iter()
            .filter(|name| *name != "dependency-cooldown")
            .cloned()
            .collect::<Vec<_>>()),
    );
    let darwin_view = run_bin(&[
        "ci-plan".to_string(),
        "check-inventory".to_string(),
        "--inventory".to_string(),
        root_checks.to_string_lossy().to_string(),
        "--live".to_string(),
        darwin_path.to_string_lossy().to_string(),
    ]);
    assert!(
        darwin_view.status.success(),
        "{}",
        stderr_text(&darwin_view)
    );
    let linux_view = run(&json!(missing_linux), Some("aarch64-linux"));
    assert!(!linux_view.status.success());
    assert!(stderr_text(&linux_view).contains("dependency-cooldown"));
    let complete_linux = run(&json!(live_linux), Some("aarch64-linux"));
    assert!(
        complete_linux.status.success(),
        "{}",
        stderr_text(&complete_linux)
    );
}

#[test]
fn inventory_check_inventory_fails_when_declared_companion_app_is_missing() {
    let Some(repo) = live_repo() else { return };
    let root_checks = repo.join(".github/ci-root-checks.json");
    let inventory = load_json(&root_checks);
    let mut live_checks: Vec<String> = inventory["selectors"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    live_checks.sort();
    let mut live_apps: Vec<String> = inventory["selectors"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|entry| {
            entry
                .get("companions")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        })
        .filter_map(|item| item.as_str().map(str::to_string))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    live_apps.sort();
    assert!(live_apps.contains(&"nixtest-eval-root-litellm-catalog".to_string()));
    let temp = TempDir::new("companion-apps");
    let checks_path = temp.path.join("checks.json");
    let apps_path = temp.path.join("apps.json");
    save_json(&checks_path, &json!(live_checks));
    save_json(&apps_path, &json!(live_apps));
    let command = |apps_path: &std::path::Path| {
        run_bin(&[
            "ci-plan".to_string(),
            "check-inventory".to_string(),
            "--inventory".to_string(),
            root_checks.to_string_lossy().to_string(),
            "--live".to_string(),
            checks_path.to_string_lossy().to_string(),
            "--live-apps".to_string(),
            apps_path.to_string_lossy().to_string(),
        ])
    };
    let complete = command(&apps_path);
    assert!(complete.status.success(), "{}", stderr_text(&complete));
    let reduced: Vec<String> = live_apps
        .iter()
        .filter(|name| *name != "nixtest-eval-root-litellm-catalog")
        .cloned()
        .collect();
    save_json(&apps_path, &json!(reduced));
    let missing = command(&apps_path);
    assert!(!missing.status.success());
    let err = stderr_text(&missing);
    assert!(err.contains("nixtest-eval-root-litellm-catalog"));
    assert!(err.contains("nixtest-root-litellm-catalog"));
}

#[test]
fn inventory_area_inventories_match_workflow_and_root_scope() {
    let Some(repo) = live_repo() else { return };
    let (checks, dag) = workflow_area_inventory(&repo);
    let areas = area_directories(&repo);
    let check_keys: Vec<String> = checks.as_object().unwrap().keys().cloned().collect();
    assert_eq!(check_keys, areas);
    let dag_keys: Vec<String> = dag.as_object().unwrap().keys().cloned().collect();
    assert_eq!(dag_keys, areas);
    for area in &areas {
        let manifest = load_json(&repo.join("flakes").join(area).join("area.json"));
        assert_eq!(manifest["id"], json!(area));
        let check_systems: Vec<String> =
            checks[area].as_object().unwrap().keys().cloned().collect();
        let manifest_systems: Vec<String> = manifest["systems"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        assert_eq!(manifest_systems, check_systems, "{area}");
        if let Some(root_scope) = flake_scope_inventory(&repo, area) {
            for (system, names) in &root_scope {
                let expected: Vec<String> = checks[area][system]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_str().unwrap().to_string())
                    .collect();
                assert_eq!(names, &expected, "{area} {system}");
            }
        }
        for names in checks[area].as_object().unwrap().values() {
            assert!(!names.as_array().unwrap().is_empty(), "{area}");
        }
        for dependency in dag[area].as_array().unwrap() {
            let dependency = dependency.as_str().unwrap();
            assert!(areas.contains(&dependency.to_string()));
        }
    }
}

#[test]
fn catalog_declares_each_evaluator_companion_once() {
    let Some(repo) = live_repo() else { return };
    let inventory = load_json(&repo.join(".github/ci-root-checks.json"));
    let mut declared: BTreeMap<String, String> = BTreeMap::new();
    for (name, entry) in inventory["selectors"].as_object().unwrap() {
        for companion in entry
            .get("companions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
        {
            let companion = companion.as_str().unwrap().to_string();
            assert!(!declared.contains_key(&companion), "{companion}");
            declared.insert(companion, name.clone());
        }
    }
    assert_eq!(
        declared,
        BTreeMap::from([
            (
                "nixtest-eval-root-registration".to_string(),
                "nixtest-conformance".to_string()
            ),
            (
                "nixtest-eval-root-git-mcp-signing".to_string(),
                "nixtest-root-git-mcp-signing".to_string()
            ),
            (
                "nixtest-eval-root-litellm-catalog".to_string(),
                "nixtest-root-litellm-catalog".to_string()
            ),
        ])
    );
    let (ok, text) = validate_inventory_cli(&inventory);
    assert!(ok, "{text}");
}

#[test]
fn catalog_rejects_malformed_companion_lists() {
    let Some(repo) = live_repo() else { return };
    let original = load_json(&repo.join(".github/ci-root-checks.json"));
    let cases: Vec<(Value, &str)> = vec![
        (json!("nixtest-eval-root-litellm-catalog"), "nonempty list"),
        (json!([]), "nonempty list"),
        (json!(["root-litellm-catalog"]), "must start with"),
        (
            json!([
                "nixtest-eval-root-litellm-catalog",
                "nixtest-eval-root-litellm-catalog"
            ]),
            "repeats",
        ),
        (json!([42]), "empty or non-string"),
    ];
    for (companions, needle) in cases {
        let mut inventory = original.clone();
        inventory["selectors"]["nixtest-root-litellm-catalog"]["companions"] = companions;
        let (ok, text) = validate_inventory_cli(&inventory);
        assert!(!ok, "{needle}");
        assert!(
            text.contains("nixtest-root-litellm-catalog"),
            "{needle}: {text}"
        );
        assert!(text.contains(needle), "{needle}: {text}");
    }
}

#[test]
fn catalog_rejects_a_companion_outside_the_root_lane() {
    let Some(repo) = live_repo() else { return };
    let mut inventory = load_json(&repo.join(".github/ci-root-checks.json"));
    inventory["selectors"]["formatting"]["companions"] = json!(["nixtest-eval-root-registration"]);
    let (ok, text) = validate_inventory_cli(&inventory);
    assert!(!ok);
    assert!(text.contains("formatting"));
    assert!(text.contains("lane"));
}

#[test]
fn catalog_rejects_a_companion_shared_by_two_selectors() {
    let Some(repo) = live_repo() else { return };
    let mut inventory = load_json(&repo.join(".github/ci-root-checks.json"));
    inventory["selectors"]["nixtest-root-git-mcp-signing"]["companions"] =
        json!(["nixtest-eval-root-litellm-catalog"]);
    let (ok, text) = validate_inventory_cli(&inventory);
    assert!(!ok);
    assert!(text.contains("nixtest-eval-root-litellm-catalog"));
    assert!(text.contains("both"));
}

fn base_dispatch_env(overrides: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut env: BTreeMap<String, String> = BTreeMap::new();
    for (key, value) in [
        ("EVENT_NAME", "pull_request"),
        ("ACTION", "opened"),
        ("LABELS", ""),
        ("PR_AUTHOR", "someone"),
        ("STACK_POSITION", ""),
        ("STACK_SIZE", ""),
        ("STACK_PRESENT", ""),
        ("BASE_SHA", "base"),
        ("HEAD_SHA", "head"),
        ("FAKE_GIT_DIFF", "flake/outputs.nix"),
    ] {
        env.insert(key.to_string(), value.to_string());
    }
    for (key, value) in overrides {
        env.insert(key.to_string(), value.to_string());
    }
    env.into_iter().collect()
}

fn dispatch_outputs(
    harness: &ShellHarness,
    text: &str,
    overrides: &[(&str, &str)],
) -> BTreeMap<String, String> {
    let env = base_dispatch_env(overrides);
    let env_refs: Vec<(&str, &str)> = env
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    let script = step_run(text, "Plan jobs");
    let (result, outputs) = harness.run(&script, &env_refs);
    assert!(result.status.success(), "{}", stderr_text(&result));
    outputs
}

fn output_json(outputs: &BTreeMap<String, String>, key: &str) -> Value {
    serde_json::from_str(outputs.get(key).expect("output present")).expect("output json")
}

fn lockfile_plan(outputs: &BTreeMap<String, String>) -> (Vec<String>, Value) {
    let packages: Vec<String> =
        serde_json::from_str(outputs.get("lockfile-hashes").unwrap()).unwrap();
    let triggers = output_json(outputs, "lockfile-hashes-triggers");
    (packages, triggers)
}

#[test]
fn workflow_dispatch_events_still_plan_the_legacy_jobs_and_area_lane() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let expected = BTreeMap::from([
        ("commit-count", "true"),
        ("size", "true"),
        ("codeql", "true"),
        ("prek", "true"),
        ("gitleaks", "true"),
        ("flake-check", "true"),
        ("lima-config", "true"),
        ("area", "true"),
        ("nix-mode", "full"),
    ]);
    let opened = dispatch_outputs(&harness, &text, &[]);
    for (key, value) in &expected {
        assert_eq!(opened[*key], *value, "{key}");
    }
    let labeled = dispatch_outputs(&harness, &text, &[("ACTION", "labeled")]);
    for (key, value) in &expected {
        assert_eq!(labeled[*key], *value, "{key}");
    }
    let overridden = dispatch_outputs(&harness, &text, &[("LABELS", "Override: PR Size Check")]);
    assert_eq!(overridden["size"], "false");
    assert_eq!(overridden["flake-check"], "true");
    assert_eq!(overridden["nix-mode"], "full");
    let stacked = dispatch_outputs(
        &harness,
        &text,
        &[("STACK_POSITION", "3"), ("STACK_SIZE", "4")],
    );
    assert_eq!(stacked["codeql"], "true");
    assert_eq!(stacked["prek"], "true");
    assert_eq!(stacked["gitleaks"], "true");
    assert_eq!(stacked["nix-mode"], "off");
    for key in ["flake-check", "lima-config", "area"] {
        assert_eq!(stacked[key], "false", "{key}");
    }
    let stacked_tip = dispatch_outputs(
        &harness,
        &text,
        &[
            ("STACK_POSITION", "4"),
            ("STACK_SIZE", "4"),
            ("FAKE_GIT_DIFF", ".kiro/specs/example/tasks.md"),
        ],
    );
    assert_eq!(stacked_tip["nix-mode"], "full");
    let pushed = dispatch_outputs(
        &harness,
        &text,
        &[("EVENT_NAME", "push"), ("BASE_SHA", &"a".repeat(40))],
    );
    assert_eq!(pushed["commit-count"], "false");
    assert_eq!(pushed["size"], "false");
    for key in [
        "codeql",
        "prek",
        "gitleaks",
        "flake-check",
        "lima-config",
        "area",
    ] {
        assert_eq!(pushed[key], "true", "{key}");
    }
    assert_eq!(pushed["nix-mode"], "full");
    let scheduled = dispatch_outputs(&harness, &text, &[("EVENT_NAME", "schedule")]);
    assert_eq!(scheduled["codeql"], "true");
    for key in [
        "commit-count",
        "size",
        "prek",
        "gitleaks",
        "flake-check",
        "lima-config",
        "area",
    ] {
        assert_eq!(scheduled[key], "false", "{key}");
    }
    assert_eq!(scheduled["nix-mode"], "off");
    assert_eq!(scheduled["lockfile-hashes"], "[]");
}

#[test]
fn workflow_kiro_only_skip_still_disables_codeql_and_area_lanes() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let outputs = dispatch_outputs(
        &harness,
        &text,
        &[("FAKE_GIT_DIFF", ".kiro/specs/example/tasks.md")],
    );
    assert_eq!(outputs["prek"], "true");
    for key in ["codeql", "gitleaks", "flake-check", "lima-config", "area"] {
        assert_eq!(outputs[key], "false", "{key}");
    }
    assert_eq!(outputs["nix-mode"], "off");
}

#[test]
fn workflow_agents_markdown_is_classified_without_nix_ci() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let outputs = dispatch_outputs(&harness, &text, &[("FAKE_GIT_DIFF", "AGENTS.md")]);
    assert_eq!(outputs["nix-mode"], "off");
    for key in ["flake-check", "lima-config", "area"] {
        assert_eq!(outputs[key], "false", "{key}");
    }
    assert_eq!(outputs["prek"], "true");
    let mixed = dispatch_outputs(
        &harness,
        &text,
        &[(
            "FAKE_GIT_DIFF",
            "AGENTS.md flakes/nixvim/plugins/example.nix",
        )],
    );
    assert_eq!(mixed["nix-mode"], "scoped");
    let plan = output_json(&mixed, "plan");
    assert!(plan.get("fallback").is_none());
}

#[test]
fn workflow_dispatch_classifies_scoped_and_unknown_paths() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let nixvim = dispatch_outputs(
        &harness,
        &text,
        &[("FAKE_GIT_DIFF", "flakes/nixvim/plugins/example.nix")],
    );
    assert_eq!(nixvim["nix-mode"], "scoped");
    assert_eq!(
        output_json(&nixvim, "plan")["paths"],
        json!(["flakes/nixvim/plugins/example.nix"])
    );
    let unknown = dispatch_outputs(
        &harness,
        &text,
        &[("FAKE_GIT_DIFF", "untracked-mystery.bin")],
    );
    assert_eq!(unknown["nix-mode"], "full");
    assert!(output_json(&unknown, "plan")["reason"]
        .as_str()
        .unwrap()
        .contains("not classified"));
    let labeled = dispatch_outputs(
        &harness,
        &text,
        &[
            ("ACTION", "labeled"),
            ("FAKE_GIT_DIFF", "flakes/nixvim/plugins/example.nix"),
        ],
    );
    assert_eq!(labeled["nix-mode"], "scoped");
    for key in ["codeql", "prek", "gitleaks", "flake-check", "area"] {
        assert_eq!(labeled[key], "true", "{key}");
    }
}

#[test]
fn workflow_dispatch_rejects_unreliable_stack_and_diff() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    for (position, size) in [("0", "4"), ("5", "4"), ("x", "4"), ("3", "")] {
        let outputs = dispatch_outputs(
            &harness,
            &text,
            &[("STACK_POSITION", position), ("STACK_SIZE", size)],
        );
        assert_eq!(outputs["nix-mode"], "full", "({position}, {size})");
    }
    let incomplete = dispatch_outputs(&harness, &text, &[("STACK_PRESENT", "true")]);
    assert_eq!(incomplete["nix-mode"], "full");
    let missing = dispatch_outputs(&harness, &text, &[("FAKE_GIT_MERGE_FAIL", "1")]);
    assert_eq!(missing["nix-mode"], "full");
    assert!(output_json(&missing, "plan")["reason"]
        .as_str()
        .unwrap()
        .contains("merge base"));
}

#[test]
fn workflow_lockfile_hash_plan_selects_watched_npm_and_go_owners() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let outputs = dispatch_outputs(
        &harness,
        &text,
        &[("FAKE_GIT_DIFF", "flakes/pi/pkgs/pi-lens/package-lock.json")],
    );
    let (packages, triggers) = lockfile_plan(&outputs);
    assert_eq!(packages, vec!["pi-lens"]);
    assert_eq!(
        triggers,
        json!({"pi-lens": ["flakes/pi/pkgs/pi-lens/package-lock.json"]})
    );
    let outputs = dispatch_outputs(
        &harness,
        &text,
        &[(
            "FAKE_GIT_DIFF",
            "flakes/pi/extensions/pi-mcpproxy-go/package-lock.json",
        )],
    );
    assert_eq!(lockfile_plan(&outputs).0, vec!["pi-mcpproxy-go"]);
    let outputs = dispatch_outputs(
        &harness,
        &text,
        &[(
            "FAKE_GIT_DIFF",
            "flakes/mcp/pkgs/gh-stack-mcp/go.mod flakes/mcp/pkgs/gh-stack-mcp/go.sum",
        )],
    );
    let (packages, triggers) = lockfile_plan(&outputs);
    assert_eq!(packages, vec!["gh-stack-mcp"]);
    assert_eq!(
        triggers,
        json!({"gh-stack-mcp": [
            "flakes/mcp/pkgs/gh-stack-mcp/go.mod",
            "flakes/mcp/pkgs/gh-stack-mcp/go.sum",
        ]})
    );
    let outputs = dispatch_outputs(
        &harness,
        &text,
        &[(
            "FAKE_GIT_DIFF",
            "flakes/mcp/scripts/mcpproxy-purge-tool-calls/go.sum",
        )],
    );
    assert_eq!(lockfile_plan(&outputs).0, vec!["mcpproxy-purge-tool-calls"]);
}

#[test]
fn workflow_lockfile_hash_plan_ignores_unregistered_paths() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    for path in [
        "docs/flake-layout.md",
        "flakes/pi/flake.lock",
        "flakes/mcp/flake.nix",
        "flakes/mcp/pkgs/storage-mcp/package-lock.json",
        "scripts/ci-plan.py",
    ] {
        let outputs = dispatch_outputs(&harness, &text, &[("FAKE_GIT_DIFF", path)]);
        let (packages, triggers) = lockfile_plan(&outputs);
        assert!(packages.is_empty(), "{path}");
        assert_eq!(triggers, json!({}), "{path}");
    }
}

#[test]
fn workflow_lockfile_hash_plan_survives_skips_authors_labels_and_plan_bounds() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let watched = "flakes/pi/pkgs/pi-lens/package-lock.json";
    let stacked = dispatch_outputs(
        &harness,
        &text,
        &[
            ("STACK_POSITION", "3"),
            ("STACK_SIZE", "4"),
            ("FAKE_GIT_DIFF", watched),
        ],
    );
    assert_eq!(stacked["nix-mode"], "off");
    assert_eq!(lockfile_plan(&stacked).0, vec!["pi-lens"]);
    let dependabot = dispatch_outputs(
        &harness,
        &text,
        &[("PR_AUTHOR", "dependabot[bot]"), ("FAKE_GIT_DIFF", watched)],
    );
    assert_eq!(lockfile_plan(&dependabot).0, vec!["pi-lens"]);
    let labeled = dispatch_outputs(
        &harness,
        &text,
        &[
            ("LABELS", "Override: PR Size Check"),
            ("FAKE_GIT_DIFF", watched),
        ],
    );
    assert_eq!(lockfile_plan(&labeled).0, vec!["pi-lens"]);
    let temp = TempDir::new("plan-bound");
    let paths_file = temp.path.join("paths");
    let mut bytes = Vec::new();
    for index in 0..5000 {
        bytes.extend_from_slice(format!(".kiro/specs/filler-{index:05}.md\0").as_bytes());
    }
    bytes.extend_from_slice(watched.as_bytes());
    bytes.push(0);
    std::fs::write(&paths_file, bytes).unwrap();
    let bounded = dispatch_outputs(
        &harness,
        &text,
        &[
            ("FAKE_GIT_DIFF", ""),
            ("FAKE_GIT_DIFF_FILE", paths_file.to_str().unwrap()),
        ],
    );
    let plan = output_json(&bounded, "plan");
    assert_eq!(bounded["nix-mode"], "full");
    assert_eq!(plan["paths"], json!([]));
    assert!(plan["reason"].as_str().unwrap().contains("plan bound"));
    assert_eq!(lockfile_plan(&bounded).0, vec!["pi-lens"]);
}

#[test]
fn workflow_uncomputable_diff_verifies_every_mapped_package() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let outputs = dispatch_outputs(
        &harness,
        &text,
        &[
            ("FAKE_GIT_MERGE_FAIL", "1"),
            ("FAKE_GIT_DIFF", "flakes/pi/pkgs/pi-lens/package-lock.json"),
        ],
    );
    let inventory = load_json(&repo.join(".github/ci-lockfile-hashes.json"));
    let (packages, triggers) = lockfile_plan(&outputs);
    assert_eq!(outputs["nix-mode"], "full");
    assert_eq!(
        packages.len(),
        inventory["entries"].as_array().unwrap().len()
    );
    let mut expected: Vec<String> = inventory["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["id"].as_str().unwrap().to_string())
        .collect();
    expected.sort();
    let mut sorted_packages = packages.clone();
    sorted_packages.sort();
    assert_eq!(sorted_packages, expected);
    let mut expected_triggers = serde_json::Map::new();
    for package in &packages {
        expected_triggers.insert(package.clone(), json!([]));
    }
    assert_eq!(triggers, Value::Object(expected_triggers));
}

#[test]
fn workflow_dispatch_keeps_nul_delimited_paths_with_spaces_and_newlines() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let temp = TempDir::new("nul-paths");
    let paths_file = temp.path.join("paths");
    std::fs::write(
        &paths_file,
        b"flakes/nixvim/asset with space.md\0flakes/nixvim/line\nbreak.md\0",
    )
    .unwrap();
    let outputs = dispatch_outputs(
        &harness,
        &text,
        &[
            ("FAKE_GIT_DIFF", ""),
            ("FAKE_GIT_DIFF_FILE", paths_file.to_str().unwrap()),
        ],
    );
    let plan = output_json(&outputs, "plan");
    assert_eq!(
        plan["paths"],
        json!([
            "flakes/nixvim/asset with space.md",
            "flakes/nixvim/line\nbreak.md"
        ])
    );
    assert_eq!(outputs["nix-mode"], "scoped");
}

fn runner(text: &str, job: &str) -> String {
    let marker = format!("\n  {job}:\n");
    let block = text
        .split_once(&marker)
        .unwrap_or_else(|| panic!("job {job} present"))
        .1;
    let re = Regex::new(r"(?m)^    runs-on: (.+)$").unwrap();
    let captures = re
        .captures(block)
        .unwrap_or_else(|| panic!("runs-on for {job}"));
    captures[1].trim().to_string()
}

fn job_block<'a>(text: &'a str, job: &str, next: &str) -> &'a str {
    let marker = format!("\n  {job}:\n");
    text.split_once(&marker)
        .unwrap_or_else(|| panic!("job {job}"))
        .1
        .split_once(&format!("\n  {next}:\n"))
        .map(|(block, _)| block)
        .unwrap_or_else(|| panic!("job {job} terminator {next}"))
}

#[test]
fn workflow_legacy_root_jobs_and_exclusions_remain() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    for job in [
        "dispatch:",
        "commit-count:",
        "size:",
        "prek:",
        "gitleaks:",
        "flake-check:",
        "root-companions:",
        "analyze:",
    ] {
        assert!(text.lines().any(|line| line == format!("  {job}")), "{job}");
    }
    assert!(!text.lines().any(|line| line == "  auto-merge:"));
    assert!(text.contains("prek run --all-files"));
    assert!(text.contains("gitleaks/gitleaks-action@"));
    assert!(text.contains("github/codeql-action/analyze@"));
    let companions_block = job_block(&text, "root-companions", "flake-check-linux");
    assert!(companions_block.contains("EVENT_NAME: ${{ github.event_name }}"));
    assert!(companions_block.contains("if [[ \"${EVENT_NAME:-}\" == \"push\" ]]"));
    assert!(companions_block.contains("nix flake check --no-build --show-trace --keep-going"));
    assert!(text.contains("flake-check-linux:"));
    assert!(text.contains("root-selectors-linux"));
    assert!(text.contains("build-users-group ="));
    let companions = job_block(&text, "root-companions", "flake-check-linux");
    let lima = companions.find("Validate Lima config").expect("lima step");
    let daemon = companions
        .find("Run builds as the runner user")
        .expect("daemon step");
    assert!(lima < daemon);
}

#[test]
fn workflow_prek_keeps_the_devshell_command_on_arm_linux() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    assert_eq!(runner(&text, "prek"), "ubuntu-24.04-arm");
    let prek = job_block(&text, "prek", "gitleaks");
    assert!(prek.contains("nix develop --command prek run --all-files"));
    assert!(prek.contains("if: failure()"));
    assert!(prek.contains("git --no-pager diff"));
}

#[test]
fn workflow_kiro_only_pr_plans_no_macos_job() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let outputs = dispatch_outputs(
        &harness,
        &text,
        &[("FAKE_GIT_DIFF", ".kiro/specs/example/tasks.md")],
    );
    assert_eq!(outputs["nix-mode"], "off");
    assert_eq!(outputs["prek"], "true");
    for key in ["codeql", "gitleaks", "flake-check", "lima-config", "area"] {
        assert_eq!(outputs[key], "false", "{key}");
    }
    for job in ["commit-count", "size", "prek"] {
        assert_ne!(runner(&text, job), "macos-latest", "{job}");
    }
}

#[test]
fn workflow_area_jobs_use_the_matrix_and_native_platform_guard() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let area = job_block(&text, "area-checks", "fly-shell");
    assert!(area.contains("matrix: ${{ fromJSON(needs.dispatch.outputs.matrix) }}"));
    assert!(area.contains("runs-on: ${{ matrix.runner }}"));
    assert!(area.contains("needs: dispatch"));
    assert!(!area.contains("needs: [dispatch, flake-check]"));
    let (checks, _) = workflow_area_inventory(&repo);
    let check_keys: Vec<String> = checks.as_object().unwrap().keys().cloned().collect();
    assert_eq!(check_keys, area_directories(&repo));
    let shell = job_block(&text, "fly-shell", "result");
    assert!(shell.contains("needs: dispatch"));
    assert!(shell.contains("bash .github/scripts/run-fly-runtime.sh"));
    let runtime =
        std::fs::read_to_string(repo.join(".github/scripts/run-fly-runtime.sh")).unwrap();
    assert!(runtime.contains("\"$(uname -s)\" != \"Linux\""));
    assert!(runtime.contains("\"$(uname -m)\" != \"aarch64\""));
}

#[test]
fn workflow_nix_runners_join_tailscale_on_linux_and_darwin() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    for (job, next) in [
        ("flake-check", "flake-check-linux"),
        ("flake-check-linux", "area-checks"),
        ("area-checks", "fly-shell"),
    ] {
        let block = job_block(&text, job, next);
        assert!(block.contains("uses: tailscale/github-action@v4.4.0"), "{job}");
        assert!(block.contains("oauth-client-id: ${{ secrets.TAILSCALE_OAUTH_CLIENT_ID }}"), "{job}");
        assert!(block.contains("audience: ${{ secrets.TAILSCALE_OIDC_AUDIENCE }}"), "{job}");
        assert!(block.contains("version: latest"), "{job}");
        assert!(block.contains("id-token: write"), "{job}");
        assert!(block.contains("tags: tag:ci,tag:github-actions"), "{job}");
    }
}

#[test]
fn workflow_home_base_row_stages_test_inputs_before_the_build_loop() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let area = job_block(&text, "area-checks", "fly-shell");
    let stage = workflow_step_block(&text, "Stage test inputs");
    let preflight = workflow_step_block(&text, "Preflight staged test inputs");
    for block in [&stage, &preflight] {
        assert!(block.contains("if: matrix.home_base"));
        assert!(!block.contains("continue-on-error"));
        assert!(block.contains("nixtest-stage-inputs"));
    }
    assert!(
        area.find("Stage test inputs").unwrap()
            < area.find("Preflight staged test inputs").unwrap()
    );
    assert!(
        area.find("Preflight staged test inputs").unwrap()
            < area.find("Build area checks").unwrap()
    );
    let (checks, _) = workflow_area_inventory(&repo);
    assert!(checks["home-base"]["aarch64-darwin"]
        .as_array()
        .unwrap()
        .contains(&json!("nixtest-tailscale-serve")));
}

#[test]
fn workflow_home_base_row_runs_the_gated_isolated_staging_proof() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let area = job_block(&text, "area-checks", "fly-shell");
    let proof = workflow_step_block(&text, "Prove isolated test staging");
    assert!(proof.contains("if: matrix.home_base"));
    assert!(!proof.contains("continue-on-error"));
    assert!(proof.contains("NIXTEST_STAGING_INTEGRATION: \"1\""));
    assert!(proof.contains("NIXTEST_STAGING_SYSTEM: ${{ matrix.system }}"));
    assert!(proof.contains("--manifest-path flake/test-cli/Cargo.toml"));
    assert!(proof.contains("--test staging"));
    assert!(
        area.find("Preflight staged test inputs").unwrap()
            < area.find("Prove isolated test staging").unwrap()
    );
    assert!(
        area.find("Prove isolated test staging").unwrap() < area.find("Build area checks").unwrap()
    );
    let harness = ShellHarness::new(&repo);
    harness.stub(
        "nix",
        "#!/usr/bin/env bash\nset -euo pipefail\nprintf '%s\\n' \"$*\" >> \"$NIX_LOG\"\nexit \"${FAKE_NIX_STATUS:-0}\"\n",
    );
    let log = harness.root.join("proof-nix-args");
    let temp_dir = harness.root.join("tmp");
    std::fs::create_dir_all(&temp_dir).unwrap();
    let script = step_run(&text, "Prove isolated test staging");
    let log_str = log.to_string_lossy().to_string();
    let temp_str = temp_dir.to_string_lossy().to_string();
    let base_env = [
        ("SYSTEM", "aarch64-linux"),
        ("RUNNER_TEMP", temp_str.as_str()),
        ("NIX_LOG", log_str.as_str()),
        ("FAKE_NIX_STATUS", "1"),
    ];
    let (failed, _) = harness.run(&script, &base_env);
    assert!(!failed.status.success());
    let logged = std::fs::read_to_string(&log).unwrap();
    assert!(logged.contains("--test staging"), "{logged}");
    let mut passed_env = base_env;
    passed_env[3] = ("FAKE_NIX_STATUS", "0");
    let (passed, _) = harness.run(&script, &passed_env);
    assert!(passed.status.success(), "{}", stderr_text(&passed));
}

#[test]
fn workflow_home_base_lane_routes_the_focused_check_and_evaluator_app() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let area = job_block(&text, "area-checks", "fly-shell");
    let (checks, _) = workflow_area_inventory(&repo);
    for system in ["aarch64-darwin", "aarch64-linux"] {
        assert!(checks["home-base"][system]
            .as_array()
            .unwrap()
            .contains(&json!("nixtest-tailscale-serve")));
    }
    let workdir = TempDir::new("home-base-matrix");
    let (report, _) = full_matrix_report(&repo, &workdir.path, None, false, None);
    let rows: BTreeSet<(String, String)> = report["include"]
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
    assert!(rows.contains(&("home-base".to_string(), "aarch64-linux".to_string())));
    assert!(!rows.contains(&("home-base".to_string(), "aarch64-darwin".to_string())));
    let app = workflow_step_block(&text, "Run the Home Base evaluator app");
    assert!(app.contains("if: matrix.home_base"));
    assert!(!app.contains("continue-on-error"));
    assert!(!app.contains("|| true"));
    assert!(app.contains("nix run 'path:.?dir=flakes/home-base#nixtest-eval-tailscale-serve'"));
    assert!(app.contains("--output \"$RUNNER_TEMP/nixtest-eval-observation.json\""));
    for earlier in [
        "Stage test inputs",
        "Preflight staged test inputs",
        "Prove isolated test staging",
        "Build area checks",
    ] {
        assert!(
            area.find(earlier).unwrap() < area.find("Run the Home Base evaluator app").unwrap(),
            "{earlier}"
        );
    }
    let harness = ShellHarness::new(&repo);
    harness.stub(
        "nix",
        "#!/usr/bin/env bash\nset -euo pipefail\nprintf '%s\\n' \"$*\" >> \"$NIX_LOG\"\nexit \"${FAKE_NIX_STATUS:-0}\"\n",
    );
    let temp_dir = harness.root.join("tmp");
    std::fs::create_dir_all(&temp_dir).unwrap();
    let log = harness.root.join("app-nix-args");
    let script = step_run(&text, "Run the Home Base evaluator app");
    let log_str = log.to_string_lossy().to_string();
    let temp_str = temp_dir.to_string_lossy().to_string();
    let env = [
        ("RUNNER_TEMP", temp_str.as_str()),
        ("NIX_LOG", log_str.as_str()),
        ("FAKE_NIX_STATUS", "1"),
    ];
    let (failed, _) = harness.run(&script, &env);
    assert!(!failed.status.success());
    let logged = std::fs::read_to_string(&log).unwrap();
    assert!(logged.contains("nixtest-eval-tailscale-serve"));
    assert!(logged.contains("--output"));
    let env_pass = [
        ("RUNNER_TEMP", temp_str.as_str()),
        ("NIX_LOG", log_str.as_str()),
        ("FAKE_NIX_STATUS", "0"),
    ];
    let (passed, _) = harness.run(&script, &env_pass);
    assert!(passed.status.success(), "{}", stderr_text(&passed));
}

#[test]
fn workflow_platform_guard_executes_with_impure_current_system() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let script = step_run(&text, "Verify the mapped platform");
    assert!(script.contains("--impure"));
    harness.stub(
        "nix",
        "#!/usr/bin/env bash\nset -euo pipefail\nprintf '%s\\n' \"$*\" > \"$NIX_ARGS_LOG\"\nif [[ \" $* \" != *\" --impure \"* ]]; then\n  echo \"error: attribute 'currentSystem' missing\" >&2\n  exit 1\nfi\nprintf '%s\\n' \"$FAKE_NIX_SYSTEM\"\n",
    );
    let log = harness.root.join("nix-args");
    let log_str = log.to_string_lossy().to_string();
    let env = [
        ("AREA", "fly"),
        ("SYSTEM", "aarch64-linux"),
        ("FAKE_NIX_SYSTEM", "aarch64-linux"),
        ("NIX_ARGS_LOG", log_str.as_str()),
    ];
    let (result, _) = harness.run(&script, &env);
    assert!(result.status.success(), "{}", stderr_text(&result));
    assert!(std::fs::read_to_string(&log).unwrap().contains("--impure"));
    let env_mismatch = [
        ("AREA", "fly"),
        ("SYSTEM", "aarch64-linux"),
        ("FAKE_NIX_SYSTEM", "aarch64-darwin"),
        ("NIX_ARGS_LOG", log_str.as_str()),
    ];
    let (mismatch, _) = harness.run(&script, &env_mismatch);
    assert!(!mismatch.status.success());
    let combined = format!("{}{}", stdout_text(&mismatch), stderr_text(&mismatch));
    assert!(combined.contains("requires aarch64-linux"));
}

#[test]
fn workflow_required_result_is_the_branch_protection_check() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let result = text.split_once("\n  result:\n").expect("result job").1;
    assert!(result.contains("branch-protection required check"));
    assert!(result.contains("name: Required result"));
}

#[test]
fn workflow_lockfile_hashes_run_on_shared_darwin_workers_read_only() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    assert!(!text.lines().any(|line| line == "  lockfile-hashes:"));
    let companions = job_block(&text, "root-companions", "flake-check-linux");
    assert!(companions.contains("needs: dispatch"));
    assert!(companions.contains("lockfile-hashes != '[]'"));
    assert!(companions.contains("runs-on: macos-latest"));
    assert!(companions.contains("contents: read"));
    assert!(companions.contains("ref: ${{ github.sha }}"));
    assert!(companions.contains("persist-credentials: false"));
    assert!(companions.contains("nix-config ci-plan verify-lockfile-hashes"));
    assert!(companions.contains("--run-id \"${GITHUB_RUN_ID}-${GITHUB_RUN_ATTEMPT}\""));
    let area = job_block(&text, "area-checks", "fly-shell");
    assert!(area.contains("nix-config ci-plan verify-lockfile-hashes"));
    assert!(area.contains("ref: ${{ github.sha }}"));
    assert!(area.contains("persist-credentials: false"));
}

#[test]
fn workflow_lockfile_hash_verifier_forces_the_fetcher_to_run() {
    let Some(repo) = live_repo() else { return };
    let harness = ShellHarness::new(&repo);
    let log = harness.root.join("verify-nix.log");
    let nix_stub = harness.stub(
        "nix",
        "#!/usr/bin/env bash\nset -euo pipefail\nprintf '%s\\n' \"$*\" > \"$NIX_LOG\"\n",
    );
    let log_str = log.to_string_lossy().to_string();
    let output = std::process::Command::new(nix_config_bin())
        .args([
            "ci-plan",
            "verify-lockfile-hashes",
            "--root",
            repo.to_str().unwrap(),
            "--inventory",
            ".github/ci-lockfile-hashes.json",
            "--packages",
            "[\"pi-lens\"]",
            "--triggers",
            "{\"pi-lens\":[\"flakes/pi/pkgs/pi-lens/package-lock.json\"]}",
            "--run-id",
            "manual",
            "--nix",
            nix_stub.to_str().unwrap(),
        ])
        .env("NIX_LOG", &log_str)
        .output()
        .expect("verify runs");
    assert!(output.status.success(), "{}", stderr_text(&output));
    let logged = std::fs::read_to_string(&log).unwrap();
    for needle in [
        "build",
        "--no-link",
        "-L",
        "--no-update-lock-file",
        "--impure",
        "--expr",
        "dependency.overrideAttrs",
        "old.name +",
        "-lockfile-hash-manual",
    ] {
        assert!(logged.contains(needle), "{needle}: {logged}");
    }
}

#[test]
fn workflow_lockfile_hash_updater_rewrites_only_the_package_hash_and_rechecks() {
    let temp = TempDir::new("update-hash");
    let flake_dir = temp.path.join("flakes/pi");
    std::fs::create_dir_all(&flake_dir).unwrap();
    let hash_file = flake_dir.join("fake.nix");
    std::fs::write(
        &hash_file,
        "{ pkgs }:\n{\n  fake-a = pkgs.buildNpmPackage {\n    pname = \"fake-a\";\n    npmDepsHash = \"sha256-OldA\";\n  };\n  fake-b = pkgs.buildNpmPackage {\n    pname = \"fake-b\";\n    npmDepsHash = \"sha256-OldB\";\n  };\n}\n",
    )
    .unwrap();
    let inventory_path = temp.path.join("inventory.json");
    save_json(
        &inventory_path,
        &json!({
            "schemaVersion": 1,
            "entries": [{
                "id": "fake-b",
                "kind": "npm",
                "package": "fake-b",
                "output": "npmDeps",
                "flake": "flakes/pi",
                "hashFile": "flakes/pi/fake.nix",
                "hashField": "npmDepsHash",
                "paths": ["flakes/pi/package-lock.json"]
            }]
        }),
    );
    let stub = temp.path.join("nix-stub");
    write_executable(
        &stub,
        "#!/usr/bin/env bash\nset -euo pipefail\nif grep -q 'sha256-NewB' \"$HASH_FILE\"; then\n  exit 0\nfi\necho 'specified: sha256-OldB' >&2\necho 'got:    sha256-NewB' >&2\nexit 1\n",
    );
    let output = std::process::Command::new(nix_config_bin())
        .args([
            "ci-plan",
            "verify-lockfile-hashes",
            "--root",
            temp.path.to_str().unwrap(),
            "--inventory",
            inventory_path.to_str().unwrap(),
            "--packages",
            "[\"fake-b\"]",
            "--triggers",
            "{\"fake-b\":[\"flakes/pi/package-lock.json\"]}",
            "--run-id",
            "test",
            "--nix",
            stub.to_str().unwrap(),
            "--update",
        ])
        .env("HASH_FILE", hash_file.to_str().unwrap())
        .output()
        .expect("ci-plan verify-lockfile-hashes runs");
    assert!(output.status.success(), "{}", stderr_text(&output));
    let updated = std::fs::read_to_string(&hash_file).unwrap();
    assert!(updated.contains("sha256-OldA"));
    assert!(updated.contains("sha256-NewB"));
    assert!(!updated.contains("sha256-OldB"));
}

#[test]
fn workflow_lockfile_hash_updater_selects_changed_lockfiles_and_skips_others() {
    let temp = TempDir::new("update-selection");
    let root = temp.path.clone();
    std::fs::create_dir_all(root.join("flakes/pi")).unwrap();
    let hash_file = root.join("flakes/pi/fake.nix");
    std::fs::write(
        &hash_file,
        "{ pkgs }:\n{\n  fake-a = pkgs.buildNpmPackage {\n    pname = \"fake-a\";\n    npmDepsHash = \"sha256-OldA\";\n  };\n  fake-b = pkgs.buildNpmPackage {\n    pname = \"fake-b\";\n    npmDepsHash = \"sha256-OldB\";\n  };\n}\n",
    )
    .unwrap();
    let lock = root.join("flakes/pi/package-lock.json");
    let other_lock = root.join("flakes/pi/other-lock.json");
    std::fs::write(&lock, "{}\n").unwrap();
    std::fs::write(&other_lock, "{}\n").unwrap();
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(&root)
            .arg("-c")
            .arg("commit.gpgsign=false")
            .args(args)
            .output()
            .expect("git runs");
        assert!(
            output.status.success(),
            "git {args:?}: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "user.name", "Test"]);
    git(&["add", "."]);
    git(&["commit", "-q", "--no-verify", "-m", "base"]);
    let base = git(&["rev-parse", "HEAD"]);
    std::fs::write(&lock, "{ \"changed\": true }\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-q", "--no-verify", "-m", "head"]);
    let head = git(&["rev-parse", "HEAD"]);
    let inventory_path = root.join("inventory.json");
    save_json(
        &inventory_path,
        &json!({
            "schemaVersion": 1,
            "entries": [
                {
                    "id": "fake-a",
                    "kind": "npm",
                    "package": "fake-a",
                    "output": "npmDeps",
                    "flake": "flakes/pi",
                    "hashFile": "flakes/pi/fake.nix",
                    "hashField": "npmDepsHash",
                    "paths": ["flakes/pi/package-lock.json"]
                },
                {
                    "id": "fake-b",
                    "kind": "npm",
                    "package": "fake-b",
                    "output": "npmDeps",
                    "flake": "flakes/pi",
                    "hashFile": "flakes/pi/fake.nix",
                    "hashField": "npmDepsHash",
                    "paths": ["flakes/pi/other-lock.json"]
                }
            ]
        }),
    );
    let stub = root.join("nix-stub");
    write_executable(
        &stub,
        "#!/usr/bin/env bash\nset -euo pipefail\nif [[ \"$*\" == *'\"fake-a\"'* ]]; then\n  if grep -q 'sha256-NewA' \"$HASH_FILE\"; then exit 0; fi\n  echo 'got: sha256-NewA' >&2\n  exit 1\nfi\nif [[ \"$*\" == *'\"fake-b\"'* ]]; then\n  echo 'got: sha256-NewB' >&2\n  exit 1\nfi\nexit 0\n",
    );
    let output = std::process::Command::new(nix_config_bin())
        .args([
            "ci-plan",
            "update-lockfile-hashes",
            "--root",
            root.to_str().unwrap(),
            "--inventory",
            inventory_path.to_str().unwrap(),
            "--base",
            base.as_str(),
            "--head",
            head.as_str(),
            "--run-id",
            "test",
            "--nix",
            stub.to_str().unwrap(),
        ])
        .env("HASH_FILE", hash_file.to_str().unwrap())
        .output()
        .expect("ci-plan update-lockfile-hashes runs");
    assert!(output.status.success(), "{}", stderr_text(&output));
    let updated = std::fs::read_to_string(&hash_file).unwrap();
    assert!(updated.contains("sha256-NewA"));
    assert!(updated.contains("sha256-OldB"));
    assert!(!updated.contains("sha256-NewB"));
}

#[test]
fn workflow_dependabot_lockfile_hashes_amends_the_single_pull_request_commit() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let job = job_block(&text, "dependabot-hashes", "dispatch");
    assert!(job.contains("github.event.pull_request.user.login == 'dependabot[bot]'"));
    assert!(job.contains("head.repo.full_name == github.repository"));
    assert!(job.contains("ref: ${{ github.event.pull_request.head.ref }}"));
    assert!(job.contains("actions: write"));
    assert!(job.contains("contents: write"));
    assert!(job.contains("nix-config ci-plan update-lockfile-hashes"));
    assert!(job.contains("if ! git diff --quiet"));
    assert!(job.contains("git commit --amend --no-edit"));
    assert!(job.contains("--force-with-lease=refs/heads/${BRANCH}:${EXPECTED_SHA}"));
    assert!(job.contains("gh workflow run ci.yml"));
    assert!(job.contains("-f base_sha=\"${BASE_SHA}\""));
    assert!(job.contains("-f head_sha=\"${new_head}\""));
    assert!(job.contains("gh pr merge --auto --rebase"));
    assert!(job.contains("gh run cancel \"${GITHUB_RUN_ID}\""));
    assert!(job.contains("--event pull_request"));
    assert!(job.contains("force-cancel"));
    let dispatch = job_block(&text, "dispatch", "commit-count");
    assert!(dispatch.contains("needs: dependabot-hashes"));
    assert!(dispatch.contains("needs.dependabot-hashes.result == 'skipped'"));
    assert!(dispatch.contains("needs.dependabot-hashes.outputs.amended != 'true'"));
    assert!(!repo.join(".github/workflows/dependabot-lockfile-hashes.yml").exists());
}

#[test]
fn workflow_ci_accepts_workflow_dispatch_for_amended_dependabot_commits() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    assert!(text.contains("\n  workflow_dispatch:\n"));
    assert!(text.contains("base_sha:"));
    assert!(text.contains("head_sha:"));
    assert!(text.contains("github.event.inputs.base_sha"));
    assert!(text.contains("github.event.inputs.head_sha"));
    assert!(text.contains("commits=$(git rev-list --count \"${HEAD_SHA}\" ^\"${BASE_SHA}\")"));
}

#[test]
fn workflow_auto_merge_is_separate_and_never_checks_out_pull_request_code() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    assert!(!text.contains("pull_request_target:"));
    let workflow =
        std::fs::read_to_string(repo.join(".github/workflows/auto-merge.yml")).expect("auto-merge");
    assert!(workflow.contains("\n  pull_request:\n"));
    assert!(!workflow.contains("pull_request_target:"));
    assert!(workflow.contains("github.event.pull_request.user.login == 'dependabot[bot]'"));
    assert!(workflow.contains("head.repo.full_name == github.repository"));
    assert!(!workflow.contains("actions/checkout"));
}

// ---------------------------------------------------------------------------
// Required-result aggregation and workflow step behavior.
// ---------------------------------------------------------------------------

fn aggregate(harness: &ShellHarness, text: &str, needs: &Value) -> std::process::Output {
    let script = step_run(text, "Evaluate required results");
    let needs_text = serde_json::to_string(needs).unwrap();
    let (result, _) = harness.run(&script, &[("NEEDS", needs_text.as_str())]);
    result
}

fn planned(mode: &str) -> Value {
    let nix = if mode != "off" { "true" } else { "false" };
    json!({
        "commit-count": "true",
        "size": "true",
        "codeql": "true",
        "prek": "true",
        "gitleaks": "true",
        "flake-check": nix,
        "lima-config": nix,
        "area": nix,
        "nix-mode": mode,
        "lockfile-hashes": "[]",
        "lockfile-hashes-triggers": "{}",
    })
}

fn all_success() -> BTreeMap<String, &'static str> {
    [
        "commit-count",
        "size",
        "analyze",
        "prek",
        "gitleaks",
        "flake-check",
        "root-companions",
        "flake-check-linux",
        "lima-config",
        "root-inventory",
        "area-checks",
        "fly-shell",
        "lockfile-hashes",
    ]
    .into_iter()
    .map(|job| (job.to_string(), "success"))
    .collect()
}

#[derive(Default)]
struct ScopeInput {
    root_mode: String,
    area: Option<bool>,
    lima: Option<bool>,
    fly: Option<bool>,
    root_selectors: Vec<String>,
    linux_selectors: Vec<String>,
    root_companions: Vec<String>,
    linux_companions: Vec<String>,
}

fn scope_value(input: &ScopeInput) -> Value {
    let root_mode = if input.root_mode.is_empty() {
        "full".to_string()
    } else {
        input.root_mode.clone()
    };
    let area = input.area.unwrap_or(true);
    let lima = input.lima.unwrap_or(true);
    let fly = input.fly.unwrap_or(true);
    let root_selectors = if input.root_selectors.is_empty() && input.linux_selectors.is_empty() {
        if input.root_mode == "none" || input.root_mode == "scoped" {
            Vec::new()
        } else {
            vec!["nixvim-config".to_string()]
        }
    } else {
        input.root_selectors.clone()
    };
    let include = if area {
        json!([{"area": "nixvim", "system": "aarch64-darwin"}])
    } else {
        json!([])
    };
    json!({
        "matrix": serde_json::to_string(&json!({"include": include})).unwrap(),
        "area-checks": area.to_string(),
        "root-mode": root_mode,
        "root-selectors": serde_json::to_string(&root_selectors).unwrap(),
        "root-selectors-linux": serde_json::to_string(&input.linux_selectors).unwrap(),
        "darwin-companions": serde_json::to_string(&input.root_companions).unwrap(),
        "linux-companions": serde_json::to_string(&input.linux_companions).unwrap(),
        "root-darwin": (!root_selectors.is_empty()).to_string(),
        "root-linux": (!input.linux_selectors.is_empty()).to_string(),
        "lima-config": lima.to_string(),
        "fly-shell": fly.to_string(),
    })
}

fn scope_default(root_mode: &str) -> ScopeInput {
    ScopeInput {
        root_mode: root_mode.to_string(),
        ..Default::default()
    }
}

fn needs_value(
    results: &BTreeMap<String, &'static str>,
    planned_value: Option<&Value>,
    scope: Option<&Value>,
) -> Value {
    let plan = planned_value.cloned().unwrap_or_else(|| planned("full"));
    let mut needs = serde_json::Map::new();
    needs.insert(
        "dispatch".to_string(),
        json!({"result": "success", "outputs": plan}),
    );
    for job in [
        "commit-count",
        "size",
        "analyze",
        "prek",
        "gitleaks",
        "flake-check",
        "root-companions",
        "flake-check-linux",
        "lima-config",
        "root-inventory",
        "area-checks",
        "fly-shell",
        "lockfile-hashes",
    ] {
        needs.insert(
            job.to_string(),
            json!({"result": results.get(job).copied().unwrap_or("skipped"), "outputs": {}}),
        );
    }
    if plan["nix-mode"] == json!("scoped") || plan["nix-mode"] == json!("full") {
        let scope_value = scope
            .cloned()
            .unwrap_or_else(|| scope_value(&scope_default("full")));
        if let Some(map) = needs
            .get_mut("dispatch")
            .and_then(|entry| entry.get_mut("outputs"))
            .and_then(Value::as_object_mut)
        {
            map.remove("lima-config");
            if let Some(values) = scope_value.as_object() {
                for (key, value) in values {
                    map.insert(key.clone(), value.clone());
                }
            }
        }
    }
    Value::Object(needs)
}

fn success_results() -> BTreeMap<String, &'static str> {
    let mut results = all_success();
    results.remove("sqlite-backup");
    results
}

#[test]
fn aggregate_shard_failure_propagates_to_the_required_result() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let results = success_results();
    assert!(
        aggregate(&harness, &text, &needs_value(&results, None, None))
            .status
            .success()
    );
    for job in [
        "root-inventory",
        "area-checks",
        "fly-shell",
        "flake-check",
        "flake-check-linux",
    ] {
        let mut failed = results.clone();
        failed.insert(job.to_string(), "failure");
        let result = aggregate(&harness, &text, &needs_value(&failed, None, None));
        assert!(!result.status.success(), "{job}");
        assert!(format!("{}{}", stdout_text(&result), stderr_text(&result)).contains(job));
    }
}

#[test]
fn aggregate_unavailable_shard_cannot_be_skipped_green() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let results = success_results();
    for missing in [
        "area-checks",
        "fly-shell",
        "flake-check",
    ] {
        let mut skipped = results.clone();
        skipped.insert(missing.to_string(), "skipped");
        let result = aggregate(&harness, &text, &needs_value(&skipped, None, None));
        assert!(!result.status.success(), "{missing}");
        assert!(format!("{}{}", stdout_text(&result), stderr_text(&result)).contains(missing));
    }
    let no_area = ScopeInput {
        root_mode: "full".to_string(),
        area: Some(false),
        ..Default::default()
    };
    let mut skipped_inventory = results.clone();
    skipped_inventory.insert("root-inventory".to_string(), "skipped");
    let result = aggregate(
        &harness,
        &text,
        &needs_value(&skipped_inventory, None, Some(&scope_value(&no_area))),
    );
    assert!(!result.status.success(), "root-inventory");
    assert!(format!("{}{}", stdout_text(&result), stderr_text(&result)).contains("root-inventory"));
    let mut skipped_companions = results.clone();
    skipped_companions.insert("root-companions".to_string(), "skipped");
    let result = aggregate(
        &harness,
        &text,
        &needs_value(&skipped_companions, None, Some(&scope_value(&no_area))),
    );
    assert!(!result.status.success(), "root-companions");
    assert!(format!("{}{}", stdout_text(&result), stderr_text(&result)).contains("root-companions"));
}

#[test]
fn aggregate_missing_or_invalid_planner_output_fails_the_required_result() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let results = success_results();
    for key in [
        "matrix",
        "area-checks",
        "root-mode",
        "root-selectors",
        "root-selectors-linux",
        "darwin-companions",
        "linux-companions",
        "root-darwin",
        "root-linux",
        "lima-config",
        "fly-shell",
    ] {
        let mut scope = scope_value(&scope_default("full"))
            .as_object()
            .unwrap()
            .clone();
        scope.remove(key);
        let result = aggregate(
            &harness,
            &text,
            &needs_value(&results, None, Some(&Value::Object(scope))),
        );
        assert!(!result.status.success(), "{key}");
        assert!(format!("{}{}", stdout_text(&result), stderr_text(&result)).contains(key));
    }
    let mut broken = scope_value(&scope_default("full"))
        .as_object()
        .unwrap()
        .clone();
    broken.insert("matrix".to_string(), json!("{not json"));
    assert!(!aggregate(
        &harness,
        &text,
        &needs_value(&results, None, Some(&Value::Object(broken)))
    )
    .status
    .success());
}

#[test]
fn aggregate_planned_lockfile_hash_work_must_succeed() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let results = success_results();
    let mut plan = planned("full");
    plan["lockfile-hashes"] = json!("[\"pi-lens\"]");
    plan["lockfile-hashes-triggers"] =
        json!("{\"pi-lens\":[\"flakes/pi/pkgs/pi-lens/package-lock.json\"]}");
    let scope = ScopeInput {
        root_mode: "full".to_string(),
        area: Some(false),
        ..Default::default()
    };
    let scope_value = scope_value(&scope);
    assert!(
        aggregate(
            &harness,
            &text,
            &needs_value(&results, Some(&plan), Some(&scope_value))
        )
        .status
        .success()
    );
    for bad in ["failure", "cancelled", "skipped"] {
        let mut failed = results.clone();
        failed.insert("root-companions".to_string(), bad);
        let result = aggregate(
            &harness,
            &text,
            &needs_value(&failed, Some(&plan), Some(&scope_value)),
        );
        assert!(!result.status.success(), "{bad}");
        assert!(format!("{}{}", stdout_text(&result), stderr_text(&result))
            .contains("root-companions"));
    }
    let mut mode_off = planned("off");
    mode_off["lockfile-hashes"] = json!("[\"gh-stack-mcp\"]");
    mode_off["lockfile-hashes-triggers"] =
        json!("{\"gh-stack-mcp\":[\"flakes/mcp/pkgs/gh-stack-mcp/go.mod\"]}");
    let mut off_skipped = results.clone();
    for job in [
        "flake-check",
        "flake-check-linux",
        "root-inventory",
        "area-checks",
        "fly-shell",
    ] {
        off_skipped.insert(job.to_string(), "skipped");
    }
    assert!(aggregate(
        &harness,
        &text,
        &needs_value(&off_skipped, Some(&mode_off), None)
    )
    .status
    .success());
    let mut with_lock_skipped = off_skipped.clone();
    with_lock_skipped.insert("root-companions".to_string(), "skipped");
    assert!(!aggregate(
        &harness,
        &text,
        &needs_value(&with_lock_skipped, Some(&mode_off), None)
    )
    .status
    .success());
}

#[test]
fn aggregate_missing_or_invalid_lockfile_hash_plan_fails_the_required_result() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let results = success_results();
    let cases = [
        ("missing list", None, None),
        ("broken list", Some("{not json"), Some("{}")),
        ("wrong type", Some("\"pi-lens\""), Some("{}")),
        (
            "duplicate id",
            Some("[\"pi-lens\",\"pi-lens\"]"),
            Some("{\"pi-lens\":[\"flakes/pi/pkgs/pi-lens/package-lock.json\"]}"),
        ),
        ("missing triggers", Some("[\"pi-lens\"]"), None),
        ("broken triggers", Some("[\"pi-lens\"]"), Some("{not json")),
        (
            "trigger mismatch",
            Some("[\"pi-lens\"]"),
            Some("{\"gh-stack-mcp\":[]}"),
        ),
        (
            "bad trigger paths",
            Some("[\"pi-lens\"]"),
            Some("{\"pi-lens\":\"not-a-list\"}"),
        ),
    ];
    for (label, packages, triggers) in cases {
        let mut plan = planned("full");
        match packages {
            None => {
                plan.as_object_mut().unwrap().remove("lockfile-hashes");
            }
            Some(value) => plan["lockfile-hashes"] = json!(value),
        }
        match triggers {
            None => {
                plan.as_object_mut()
                    .unwrap()
                    .remove("lockfile-hashes-triggers");
            }
            Some(value) => plan["lockfile-hashes-triggers"] = json!(value),
        }
        let result = aggregate(&harness, &text, &needs_value(&results, Some(&plan), None));
        assert!(!result.status.success(), "{label}");
        assert!(
            format!("{}{}", stdout_text(&result), stderr_text(&result)).contains("lockfile-hashes"),
            "{label}"
        );
    }
}

#[test]
fn aggregate_unplanned_lockfile_hash_job_may_skip_but_not_fail() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let results = success_results();
    assert!(
        aggregate(&harness, &text, &needs_value(&results, None, None))
            .status
            .success()
    );
    let mut extra = results.clone();
    extra.insert("lockfile-hashes".to_string(), "failure");
    assert!(
        aggregate(&harness, &text, &needs_value(&extra, None, None))
            .status
            .success()
    );
}

#[test]
fn aggregate_linux_only_root_selector_requires_the_linux_job() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let mut results = success_results();
    results.insert("flake-check".to_string(), "skipped");
    let scope = ScopeInput {
        root_mode: "scoped".to_string(),
        area: Some(false),
        lima: Some(false),
        fly: Some(false),
        root_selectors: vec![],
        linux_selectors: vec!["dependency-cooldown".to_string()],
        ..Default::default()
    };
    let value = scope_value(&scope);
    assert!(
        aggregate(&harness, &text, &needs_value(&results, None, Some(&value)))
            .status
            .success()
    );
    results.insert("flake-check-linux".to_string(), "skipped");
    assert!(
        !aggregate(&harness, &text, &needs_value(&results, None, Some(&value)))
            .status
            .success()
    );
}

#[test]
fn aggregate_unplanned_jobs_may_skip_and_unplanned_failures_still_fail() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let mut skipped: BTreeMap<String, &'static str> = BTreeMap::new();
    for job in [
        "flake-check",
        "flake-check-linux",
        "lima-config",
        "root-inventory",
        "area-checks",
        "fly-shell",
    ] {
        skipped.insert(job.to_string(), "skipped");
    }
    for job in ["commit-count", "size", "analyze", "prek", "gitleaks"] {
        skipped.insert(job.to_string(), "success");
    }
    let plan_off = planned("off");
    let result = aggregate(
        &harness,
        &text,
        &needs_value(&skipped, Some(&plan_off), None),
    );
    assert!(
        result.status.success(),
        "{}{}",
        stdout_text(&result),
        stderr_text(&result)
    );
    let mut scoped_skipped = skipped.clone();
    scoped_skipped.insert("root-inventory".to_string(), "success");
    let scope_none = ScopeInput {
        root_mode: "none".to_string(),
        area: Some(false),
        lima: Some(false),
        fly: Some(false),
        root_selectors: vec![],
        ..Default::default()
    };
    let plan_scoped = planned("scoped");
    let result = aggregate(
        &harness,
        &text,
        &needs_value(
            &scoped_skipped,
            Some(&plan_scoped),
            Some(&scope_value(&scope_none)),
        ),
    );
    assert!(result.status.success(), "{}", stderr_text(&result));
    let mut failed = skipped.clone();
    failed.insert("gitleaks".to_string(), "failure");
    assert!(!aggregate(
        &harness,
        &text,
        &needs_value(&failed, Some(&plan_off), None)
    )
    .status
    .success());
}

#[test]
fn aggregate_planned_root_companions_require_their_owning_job() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let results = all_success();
    let scope = ScopeInput {
        root_mode: "scoped".to_string(),
        area: Some(false),
        lima: Some(false),
        fly: Some(false),
        root_selectors: vec!["nixtest-root-litellm-catalog".to_string()],
        root_companions: vec!["nixtest-eval-root-litellm-catalog".to_string()],
        ..Default::default()
    };
    let value = scope_value(&scope);
    assert!(
        aggregate(&harness, &text, &needs_value(&results, None, Some(&value)))
            .status
            .success()
    );
    let mut failed = results.clone();
    failed.insert("flake-check".to_string(), "failure");
    assert!(
        !aggregate(&harness, &text, &needs_value(&failed, None, Some(&value)))
            .status
            .success()
    );
}

#[test]
fn aggregate_companions_without_a_planned_selector_fail_the_required_result() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let results = all_success();
    let scopes = [
        scope_value(&ScopeInput {
            root_mode: "none".to_string(),
            area: Some(false),
            lima: Some(false),
            fly: Some(false),
            root_companions: vec!["nixtest-eval-root-litellm-catalog".to_string()],
            ..Default::default()
        }),
        scope_value(&ScopeInput {
            root_mode: "full".to_string(),
            root_selectors: vec!["nixvim-config".to_string()],
            linux_companions: vec!["nixtest-eval-root-litellm-service".to_string()],
            ..Default::default()
        }),
    ];
    for scope in scopes {
        let result = aggregate(&harness, &text, &needs_value(&results, None, Some(&scope)));
        assert!(!result.status.success());
        assert!(format!("{}{}", stdout_text(&result), stderr_text(&result)).contains("companion"));
    }
}

#[test]
fn aggregate_malformed_companion_output_fails_the_required_result() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let results = all_success();
    let base = scope_value(&ScopeInput {
        root_mode: "scoped".to_string(),
        area: Some(false),
        lima: Some(false),
        fly: Some(false),
        root_selectors: vec!["nixtest-root-litellm-catalog".to_string()],
        root_companions: vec!["nixtest-eval-root-litellm-catalog".to_string()],
        ..Default::default()
    });
    for broken in [
        "{not json",
        "{\"name\": \"x\"}",
        "[\"\"]",
        "[\"nixtest-eval-root-litellm-catalog\",\"nixtest-eval-root-litellm-catalog\"]",
    ] {
        let mut scope = base.as_object().unwrap().clone();
        scope.insert("darwin-companions".to_string(), json!(broken));
        let result = aggregate(
            &harness,
            &text,
            &needs_value(&results, None, Some(&Value::Object(scope))),
        );
        assert!(!result.status.success(), "{broken}");
    }
}

#[test]
fn workflow_matrix_sharding_preserves_every_area_check_and_root_selector() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let (checks, dag) = workflow_area_inventory(&repo);
    let cluster = |area: &str, system: &str, names: &[&str]| {
        json!({
            "area": area,
            "system": system,
            "runner": if system == "aarch64-darwin" { "macos-latest" } else { "ubuntu-24.04-arm" },
            "lane": "area",
            "flake": format!("./flakes/{area}"),
            "checks": names,
        })
    };
    let rows = json!([
        cluster("agents", "aarch64-linux", &["agents-assets"]),
        cluster("builders", "aarch64-linux", &["b1", "b2"]),
        cluster("fabro", "aarch64-linux", &["f1"]),
        cluster("fabro-vm", "aarch64-linux", &["v1"]),
        cluster("fly", "aarch64-linux", &["fly1"]),
        cluster("home-base", "aarch64-linux", &["h1"]),
        cluster("litellm", "aarch64-linux", &["l1"]),
        cluster("macos-desktop", "aarch64-darwin", &["d1"]),
        cluster("mcp", "aarch64-darwin", &["m1"]),
    ]);
    let selectors: Vec<String> = (0..20).map(|i| format!("root-{i}")).collect();
    let large_selectors: Vec<String> = (0..40).map(|i| format!("root-{i}")).collect();
    for (root_selectors, expected_root_shards) in [
        (&selectors[..], 2usize),
        (&large_selectors[..], 3usize),
        (&selectors[..2], 1usize),
    ] {
        let harness = ShellHarness::new(&repo);
        std::fs::remove_file(harness.root.join("bin/nix-config")).unwrap();
        let plan_output = format!(
            "matrix={}\nroot-selectors={}\nroot-darwin=true\n",
            json!({ "include": rows }),
            json!(root_selectors)
        );
        let stub = format!(
            "#!/usr/bin/env bash\nset -euo pipefail\nif [[ ${{1:-}} == ci-plan ]]; then\n  while [[ $# -gt 0 ]]; do\n    case $1 in --github-output) shift; out=$1 ;; esac\n    shift\n  done\n  printf '%s' {} > \"$out\"\nfi\n",
            format!("'{}'", plan_output.replace('\'', "'\\''"))
        );
        harness.stub("nix-config", &stub);
        let temp = harness.root.join("tmp");
        std::fs::create_dir_all(&temp).unwrap();
        let temp_str = temp.to_string_lossy().to_string();
        let checks_text = serde_json::to_string(&checks).unwrap();
        let dag_text = serde_json::to_string(&dag).unwrap();
        let script = step_run(&text, "Derive area matrix");
        let env = [
            ("RUNNER_TEMP", temp_str.as_str()),
            ("AREA_CHECKS", checks_text.as_str()),
            ("AREA_DAG", dag_text.as_str()),
            ("NIX_MODE", "full"),
            ("PLAN_PAYLOAD", "{}"),
        ];
        let (result, outputs) = harness.run(&script, &env);
        assert!(result.status.success(), "{}", stderr_text(&result));
        let matrix: Value = serde_json::from_str(&outputs["matrix"]).unwrap();
        let include = matrix["include"].as_array().unwrap();
        let darwin: Vec<&Value> = include
            .iter()
            .filter(|row| row["system"] == "aarch64-darwin")
            .collect();
        let linux: Vec<&Value> = include
            .iter()
            .filter(|row| row["system"] == "aarch64-linux")
            .collect();
        assert_eq!(darwin.len(), 1);
        assert_eq!(linux.len(), 1);
        let mut seen = BTreeSet::new();
        for row in include {
            for item in row["items"].as_array().unwrap() {
                let area = item["area"].as_str().unwrap().to_string();
                for check in item["checks"].as_array().unwrap() {
                    seen.insert(format!("{area}:{}", check.as_str().unwrap()));
                }
            }
        }
        let expected: BTreeSet<String> = rows
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|row| {
                let area = row["area"].as_str().unwrap().to_string();
                row["checks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(move |check| format!("{area}:{}", check.as_str().unwrap()))
            })
            .collect();
        assert_eq!(seen, expected);
        assert!(include.iter().any(|row| row["home_base"] == true));
        let root_matrix: Value = serde_json::from_str(&outputs["root-matrix"]).unwrap();
        let root_include = root_matrix["include"].as_array().unwrap();
        assert_eq!(root_include.len(), expected_root_shards);
        let mut sharded = Vec::new();
        for row in root_include {
            for name in row["selectors"].as_array().unwrap() {
                sharded.push(name.as_str().unwrap().to_string());
            }
        }
        let mut expected_names: Vec<String> = root_selectors.to_vec();
        expected_names.sort();
        sharded.sort();
        assert_eq!(sharded, expected_names);
    }
}

#[test]
fn workflow_root_jobs_run_the_companions_of_their_planned_selectors() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    assert!(text.contains("darwin-companions: ${{ steps.matrix.outputs.darwin-companions }}"));
    assert!(text.contains("linux-companions: ${{ steps.matrix.outputs.linux-companions }}"));
    for (job, step, output, system, next) in [
        (
            "root-companions",
            "Run root evaluator companions",
            "darwin-companions",
            "aarch64-darwin",
            "flake-check-linux",
        ),
        (
            "flake-check-linux",
            "Run Linux root evaluator companions",
            "linux-companions",
            "aarch64-linux",
            "area-checks",
        ),
    ] {
        let block = job_block(&text, job, next);
        assert!(block.contains(step), "{job}");
        assert!(
            block.contains(&format!("${{{{ needs.dispatch.outputs.{output} }}}}")),
            "{job}"
        );
        assert!(
            block.contains(&format!("run \".#apps.{system}.${{companion}}\"")),
            "{job}"
        );
        assert!(!block.contains("continue-on-error"), "{job}");
        assert!(!block.contains("|| true"), "{job}");
    }
}

#[test]
fn workflow_root_companion_step_runs_each_name_and_fails_nonzero() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    harness.stub(
        "nix",
        "#!/usr/bin/env bash\nset -euo pipefail\nprintf '%s\\n' \"$*\" >> \"$NIX_LOG\"\nexit \"${FAKE_NIX_STATUS:-0}\"\n",
    );
    let temp = harness.root.join("tmp");
    std::fs::create_dir_all(&temp).unwrap();
    let log = harness.root.join("companion-nix-args");
    let script = step_run(&text, "Run root evaluator companions");
    let log_str = log.to_string_lossy().to_string();
    let temp_str = temp.to_string_lossy().to_string();
    let companions = serde_json::to_string(&json!([
        "nixtest-eval-root-registration",
        "nixtest-eval-root-git-mcp-signing"
    ]))
    .unwrap();
    let env = [
        ("RUNNER_TEMP", temp_str.as_str()),
        ("NIX_LOG", log_str.as_str()),
        ("ROOT_COMPANIONS", companions.as_str()),
        ("FAKE_NIX_STATUS", "1"),
    ];
    let (failed, _) = harness.run(&script, &env);
    assert!(!failed.status.success());
    let failed_calls = std::fs::read_to_string(&log).unwrap();
    assert!(failed_calls.contains("nixtest-eval-root-registration"));
    assert!(failed_calls.contains("--output"));
    std::fs::remove_file(&log).unwrap();
    let env_pass = [
        ("RUNNER_TEMP", temp_str.as_str()),
        ("NIX_LOG", log_str.as_str()),
        ("ROOT_COMPANIONS", companions.as_str()),
        ("FAKE_NIX_STATUS", "0"),
    ];
    let (passed, _) = harness.run(&script, &env_pass);
    assert!(passed.status.success(), "{}", stderr_text(&passed));
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.contains(".#apps.aarch64-darwin.nixtest-eval-root-git-mcp-signing"));
    assert_eq!(
        calls
            .matches(".#apps.aarch64-darwin.nixtest-eval-root-registration")
            .count(),
        1
    );
    std::fs::remove_file(&log).unwrap();
    let env_empty = [
        ("RUNNER_TEMP", temp_str.as_str()),
        ("NIX_LOG", log_str.as_str()),
        ("ROOT_COMPANIONS", "[]"),
        ("FAKE_NIX_STATUS", "0"),
    ];
    let (empty, _) = harness.run(&script, &env_empty);
    assert!(empty.status.success(), "{}", stderr_text(&empty));
    assert!(!log.exists());
    let env_malformed = [
        ("RUNNER_TEMP", temp_str.as_str()),
        ("NIX_LOG", log_str.as_str()),
        ("ROOT_COMPANIONS", "{not json"),
        ("FAKE_NIX_STATUS", "0"),
    ];
    let (malformed, _) = harness.run(&script, &env_malformed);
    assert!(!malformed.status.success());
}

fn inventory_step(
    harness: &ShellHarness,
    text: &str,
    live_checks: &[String],
    live_apps: &[String],
) -> (String, Vec<(String, String)>) {
    let checks_path = harness.root.join("live-checks.json");
    let apps_path = harness.root.join("live-apps.json");
    save_json(&checks_path, &json!(live_checks));
    save_json(&apps_path, &json!(live_apps));
    harness.stub(
        "nix",
        "#!/usr/bin/env bash\nset -euo pipefail\ncase \"$*\" in\n  *'.#checks.'*) cat \"$FAKE_LIVE_CHECKS\" ;;\n  *'.#apps.'*) cat \"$FAKE_LIVE_APPS\" ;;\n  *) echo '[]' ;;\nesac\n",
    );
    let temp = harness.root.join("tmp");
    std::fs::create_dir_all(&temp).ok();
    (
        step_run(text, "Check root check inventory"),
        vec![
            (
                "RUNNER_TEMP".to_string(),
                temp.to_string_lossy().to_string(),
            ),
            (
                "FAKE_LIVE_CHECKS".to_string(),
                checks_path.to_string_lossy().to_string(),
            ),
            (
                "FAKE_LIVE_APPS".to_string(),
                apps_path.to_string_lossy().to_string(),
            ),
        ],
    )
}

#[test]
fn workflow_root_jobs_fail_by_name_when_declared_companion_app_is_missing() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let inventory = load_json(&repo.join(".github/ci-root-checks.json"));
    let mut live_checks: Vec<String> = inventory["selectors"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    live_checks.sort();
    let live_apps: Vec<String> = inventory["selectors"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|entry| {
            entry
                .get("companions")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        })
        .filter_map(|item| item.as_str().map(str::to_string))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let reduced: Vec<String> = live_apps
        .iter()
        .filter(|name| *name != "nixtest-eval-root-litellm-catalog")
        .cloned()
        .collect();
    let (script, env) = inventory_step(&harness, &text, &live_checks, &reduced);
    let env_refs: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (result, _) = harness.run(&script, &env_refs);
    assert!(!result.status.success());
    let err = stderr_text(&result);
    assert!(err.contains("nixtest-eval-root-litellm-catalog"));
    assert!(err.contains("nixtest-root-litellm-catalog"));
    let (script, env) = inventory_step(&harness, &text, &live_checks, &live_apps);
    let env_refs: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (complete, _) = harness.run(&script, &env_refs);
    assert!(complete.status.success(), "{}", stderr_text(&complete));
}

#[test]
fn workflow_fly_shell_lane_runs_the_runtime_gates() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let inventory = load_json(&repo.join(".github/ci-root-checks.json"));
    let lane = inventory["lanes"]["fly-shell"]["triggers"]
        .as_array()
        .unwrap();
    for path in [
        "flakes/fly/**",
        "tests/fly-app/**",
        "checks/integration/root-fly-source.nix",
        "tests/nixtest-migration/root/fly-source.nix",
    ] {
        assert!(lane.contains(&json!(path)), "{path}");
    }
    assert_eq!(
        inventory["selectors"]["nixtest-root-fly-source"]["system"],
        "aarch64-darwin"
    );
    let shell = text
        .split_once("\n  fly-shell:\n")
        .unwrap()
        .1
        .split_once("\n  result:\n")
        .unwrap()
        .0;
    assert!(shell.contains("bash .github/scripts/run-fly-runtime.sh"));
    let script =
        std::fs::read_to_string(repo.join(".github/scripts/run-fly-runtime.sh")).unwrap();
    assert!(!script.contains("nix build --no-link '.#checks.aarch64-linux.nixtest-root-fly-source'"));
    for retained in [
        "node --test tests/fly-app/deploy.test.js",
        "python3 tests/fly-app/publish.test.py",
        "python3 tests/fly-app/reconcile.test.py",
        "python3 tests/fly-app/deploy-credentials.test.py",
    ] {
        assert!(script.contains(retained), "{retained}");
    }
}

#[test]
fn workflow_fabro_area_row_runs_its_evaluator_app() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let app = workflow_step_block(&text, "Run the fabro evaluator app");
    assert!(app.contains("if: matrix.fabro"));
    assert!(!app.contains("continue-on-error"));
    assert!(!app.contains("|| true"));
    assert!(app.contains("nix run 'path:.?dir=flakes/fabro#nixtest-eval-fabro-service'"));
    assert!(app.contains("--output \"$RUNNER_TEMP/nixtest-eval-fabro-service.json\""));
    harness.stub(
        "nix",
        "#!/usr/bin/env bash\nset -euo pipefail\nprintf '%s\\n' \"$*\" >> \"$NIX_LOG\"\nexit \"${FAKE_NIX_STATUS:-0}\"\n",
    );
    let temp = harness.root.join("tmp");
    std::fs::create_dir_all(&temp).unwrap();
    let log = harness.root.join("fabro-app-nix-args");
    let script = step_run(&text, "Run the fabro evaluator app");
    let log_str = log.to_string_lossy().to_string();
    let temp_str = temp.to_string_lossy().to_string();
    let env = [
        ("RUNNER_TEMP", temp_str.as_str()),
        ("NIX_LOG", log_str.as_str()),
        ("FAKE_NIX_STATUS", "1"),
    ];
    let (failed, _) = harness.run(&script, &env);
    assert!(!failed.status.success());
    assert!(std::fs::read_to_string(&log)
        .unwrap()
        .contains("nixtest-eval-fabro-service"));
    let env_pass = [
        ("RUNNER_TEMP", temp_str.as_str()),
        ("NIX_LOG", log_str.as_str()),
        ("FAKE_NIX_STATUS", "0"),
    ];
    let (passed, _) = harness.run(&script, &env_pass);
    assert!(passed.status.success(), "{}", stderr_text(&passed));
}

#[test]
fn workflow_missing_planned_check_fails_the_inventory_step_and_required_result() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    let inventory = load_json(&repo.join(".github/ci-root-checks.json"));
    let mut live_checks: Vec<String> = inventory["selectors"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    live_checks.sort();
    live_checks.retain(|name| name != "nixtest-root-litellm-catalog");
    let live_apps: Vec<String> = inventory["selectors"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|entry| {
            entry
                .get("companions")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        })
        .filter_map(|item| item.as_str().map(str::to_string))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let (script, env) = inventory_step(&harness, &text, &live_checks, &live_apps);
    let env_refs: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (result, _) = harness.run(&script, &env_refs);
    assert!(!result.status.success());
    let combined = format!("{}{}", stdout_text(&result), stderr_text(&result));
    assert!(combined.contains("nixtest-root-litellm-catalog"));
    assert!(combined.contains("inventory"));
    let results = all_success();
    let scope = ScopeInput {
        root_mode: "scoped".to_string(),
        area: Some(false),
        lima: Some(false),
        fly: Some(false),
        root_selectors: vec!["nixtest-root-litellm-catalog".to_string()],
        root_companions: vec!["nixtest-eval-root-litellm-catalog".to_string()],
        ..Default::default()
    };
    let value = scope_value(&scope);
    assert!(
        aggregate(&harness, &text, &needs_value(&results, None, Some(&value)))
            .status
            .success()
    );
    let mut failed = results.clone();
    failed.insert("flake-check".to_string(), "failure");
    let result = aggregate(&harness, &text, &needs_value(&failed, None, Some(&value)));
    assert!(!result.status.success());
    assert!(format!("{}{}", stdout_text(&result), stderr_text(&result)).contains("flake-check"));
}

#[test]
fn workflow_failing_migrated_check_build_fails_the_required_result() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    harness.stub(
        "nix",
        "#!/usr/bin/env bash\nset -euo pipefail\nprintf '%s\\n' \"$*\" >> \"$NIX_LOG\"\nexit \"${FAKE_NIX_STATUS:-0}\"\n",
    );
    let log = harness.root.join("check-nix-args");
    let script = step_run(&text, "Run flake checks");
    let selectors = serde_json::to_string(&json!(["nixtest-root-litellm-service"])).unwrap();
    let log_str = log.to_string_lossy().to_string();
    let env = [
        ("ROOT_SELECTORS", selectors.as_str()),
        ("NIX_LOG", log_str.as_str()),
        ("FAKE_NIX_STATUS", "1"),
    ];
    let (failed, _) = harness.run(&script, &env);
    assert!(!failed.status.success());
    assert!(std::fs::read_to_string(&log)
        .unwrap()
        .contains("nixtest-root-litellm-service"));
    let env_pass = [
        ("ROOT_SELECTORS", selectors.as_str()),
        ("NIX_LOG", log_str.as_str()),
        ("FAKE_NIX_STATUS", "0"),
    ];
    let (passed, _) = harness.run(&script, &env_pass);
    assert!(passed.status.success(), "{}", stderr_text(&passed));
    let results = all_success();
    let scope = ScopeInput {
        root_mode: "scoped".to_string(),
        area: Some(false),
        lima: Some(false),
        fly: Some(false),
        root_selectors: vec!["nixtest-root-litellm-service".to_string()],
        ..Default::default()
    };
    let value = scope_value(&scope);
    let mut failed_results = results.clone();
    failed_results.insert("root-companions".to_string(), "failure");
    let result = aggregate(
        &harness,
        &text,
        &needs_value(&failed_results, None, Some(&value)),
    );
    assert!(!result.status.success());
    assert!(format!("{}{}", stdout_text(&result), stderr_text(&result)).contains("root-companions"));
}

#[test]
fn workflow_failing_companion_fails_the_required_result_through_its_job() {
    let Some(repo) = live_repo() else { return };
    let text = ci_text(&repo);
    let harness = ShellHarness::new(&repo);
    harness.stub(
        "nix",
        "#!/usr/bin/env bash\nset -euo pipefail\nprintf '%s\\n' \"$*\" >> \"$NIX_LOG\"\nexit \"${FAKE_NIX_STATUS:-0}\"\n",
    );
    let temp = harness.root.join("tmp");
    std::fs::create_dir_all(&temp).unwrap();
    let log = harness.root.join("failing-companion-nix-args");
    let script = step_run(&text, "Run root evaluator companions");
    let log_str = log.to_string_lossy().to_string();
    let temp_str = temp.to_string_lossy().to_string();
    let companions = serde_json::to_string(&json!(["nixtest-eval-root-litellm-service"])).unwrap();
    let env = [
        ("RUNNER_TEMP", temp_str.as_str()),
        ("NIX_LOG", log_str.as_str()),
        ("ROOT_COMPANIONS", companions.as_str()),
        ("FAKE_NIX_STATUS", "1"),
    ];
    let (failed, _) = harness.run(&script, &env);
    assert!(!failed.status.success());
    assert!(std::fs::read_to_string(&log)
        .unwrap()
        .contains("nixtest-eval-root-litellm-service"));
    let results = all_success();
    let scope = ScopeInput {
        root_mode: "scoped".to_string(),
        area: Some(false),
        lima: Some(false),
        fly: Some(false),
        root_selectors: vec!["nixtest-root-litellm-service".to_string()],
        root_companions: vec!["nixtest-eval-root-litellm-service".to_string()],
        ..Default::default()
    };
    let value = scope_value(&scope);
    assert!(
        aggregate(&harness, &text, &needs_value(&results, None, Some(&value)))
            .status
            .success()
    );
    let mut failed_results = results.clone();
    failed_results.insert("flake-check".to_string(), "failure");
    let result = aggregate(
        &harness,
        &text,
        &needs_value(&failed_results, None, Some(&value)),
    );
    assert!(!result.status.success());
    assert!(format!("{}{}", stdout_text(&result), stderr_text(&result)).contains("flake-check"));
}
