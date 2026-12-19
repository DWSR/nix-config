use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_fabro-workflows");

fn temp_repo(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "fabro-workflows-{name}-{}-{}",
        std::process::id(),
        crate::now_nanos()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn now_nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn write(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn setup_repo(name: &str) -> (PathBuf, String) {
    let root = temp_repo(name);
    git(&root, &["init", "--quiet", "--initial-branch=main"]);
    git(&root, &["config", "user.email", "test@example.com"]);
    git(&root, &["config", "user.name", "Test"]);
    write(&root, "flake.nix", "original flake\n");
    write(&root, "flake.lock", "original lock\n");
    write(
        &root,
        "configurations/personal/default.nix",
        "original personal\n",
    );
    write(&root, "app.txt", "original app\n");
    write(&root, "flakes/fly/flake.nix", "original fly flake\n");
    write(&root, "flakes/fly/flake.lock", "original fly lock\n");
    write(
        &root,
        "flakes/fly/area.json",
        "{\"id\": \"fly\", \"systems\": [\"aarch64-linux\"]}\n",
    );
    write(&root, "flakes/other/flake.nix", "original other flake\n");
    write(&root, "flakes/other/flake.lock", "original other lock\n");
    write(
        &root,
        "flakes/other/area.json",
        "{\"id\": \"other\", \"systems\": [\"aarch64-linux\"]}\n",
    );
    write(
        &root,
        ".kiro/specs/example/tasks.md",
        "- [ ] 1. Add a widget\n  - Done when the widget renders.\n\
         - [ ] 2. Add flake checks for the widget\n  - Done when the flake check passes.\n\
         - [ ] 3. Extend the personal host widget\n  - Done when the widget runs on the personal host.\n\
         - [ ] 4. Adjust the personal host defaults\n  - _Boundary: configurations/personal/default.nix_\n\
         - [ ] 5. Enable the guest on the personal host\n  - Done when the personal host evaluates.\n\
         - [ ] 6. Run the validation suite\n  - Done when `nix flake check` passes.\n\
         - [ ] 7. Rex flake input\n  - Add the Rex flake input and lock it in `flake.lock`.\n\
         - [ ] 8. Add package, corpus, and Linux flake outputs\n  - Add `checks.<system>.widget` bound to the overlay package.\n\
         - [ ] 9. Assert host and image wiring in a flake check\n  - Add `checks.<system>.widget-wiring` asserting every host carries it.\n\
         - [ ] 10. Guard the widget against a silent downgrade\n  - Completed when a dropped widget fails `nix flake check` with a named message.\n\
         - [ ] 11. Own the Fly area entrypoint and lock\n  - _Boundary: flakes/fly/_\n  - Done when `nix flake check ./flakes/fly` passes.\n\
         - [ ] 12. Run the root flake check for the widget\n  - Done when `nix flake check` passes.\n\
         - [ ] 13. Register the Fly area root input\n  - Add the `area-fly` input to `flake.nix` and refresh `flake.lock`.\n  - _Boundary: flakes/fly/_, flake.nix, flake.lock_\n\
         - [ ] 14. Create the `newarea` flake\n  - _Boundary: flakes/newarea/_\n\
         - [ ] 15. Register the other area input\n  - Add the `area-other` flake input to the root registry.\n\
         - [ ] 16. Document the fly area rollout\n  - Describe the fly area rollout in the runbook.\n  - _Boundary: docs/flake-layout.md_\n",
    );
    write(
        &root,
        ".kiro/specs/personal-host/tasks.md",
        "- [ ] 1. Define the contract\n  - Done when the contract renders.\n",
    );
    git(&root, &["add", "--all"]);
    git(&root, &["commit", "--quiet", "-m", "initial"]);
    let baseline = git(&root, &["rev-parse", "HEAD"]);
    (root, baseline)
}

fn boundary(root: &Path, spec: &str, task: &str, baseline: &str) -> Result<Value, String> {
    let mut child = Command::new(BIN)
        .args(["kiro-task", "boundary", spec, task])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(baseline.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let value: Value = serde_json::from_str(stdout.trim()).unwrap();
    Ok(value["context_updates"].clone())
}

fn reset(root: &Path) -> Value {
    let output = Command::new(BIN)
        .args(["kiro-task", "reset"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "reset failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value =
        serde_json::from_str(String::from_utf8_lossy(&output.stdout).trim()).unwrap();
    value["context_updates"].clone()
}

#[test]
fn reverts_unclaimed_shared_infrastructure_and_restores_clean_tree() {
    let (root, baseline) = setup_repo("revert");
    write(&root, "flake.nix", "stale flake\n");
    fs::remove_file(root.join("flake.lock")).unwrap();
    write(
        &root,
        "configurations/personal/default.nix",
        "stale personal\n",
    );
    let updates = boundary(&root, "example", "1", &baseline).unwrap();
    assert_eq!(updates["boundary_status"], "reverted");
    assert_eq!(
        updates["boundary_reverted"],
        "configurations/personal/default.nix,flake.lock,flake.nix"
    );
    assert_eq!(updates["boundary_protected"], "");
    assert_eq!(
        fs::read_to_string(root.join("flake.nix")).unwrap(),
        "original flake\n"
    );
    assert_eq!(git(&root, &["status", "--porcelain"]), "");
}

#[test]
fn keeps_claimed_flake_edits_and_reverts_validation_only_tasks() {
    let (root, baseline) = setup_repo("claims");
    for task in ["2", "7", "8", "9", "10"] {
        write(&root, "flake.nix", "task flake\n");
        let updates = boundary(&root, "example", task, &baseline).unwrap();
        assert_eq!(updates["boundary_status"], "claimed", "task {task}");
        assert_eq!(updates["boundary_protected"], "flake.nix", "task {task}");
        let _ = git(&root, &["checkout", "--", "flake.nix"]);
    }
    write(&root, "flake.nix", "stale flake\n");
    write(&root, "flake.lock", "stale lock\n");
    let updates = boundary(&root, "example", "6", &baseline).unwrap();
    assert_eq!(updates["boundary_status"], "reverted");
    assert_eq!(
        fs::read_to_string(root.join("flake.nix")).unwrap(),
        "original flake\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("flake.lock")).unwrap(),
        "original lock\n"
    );
}

#[test]
fn keeps_owned_area_and_reverts_sibling_or_collateral_root_edits() {
    let (root, baseline) = setup_repo("areas");
    write(&root, "flakes/fly/flake.nix", "task fly flake\n");
    write(&root, "flakes/other/flake.nix", "collateral other flake\n");
    write(&root, "flakes/other/flake.lock", "collateral other lock\n");
    write(&root, "flake.nix", "collateral root flake\n");
    write(&root, "flake.lock", "collateral root lock\n");
    let updates = boundary(&root, "example", "11", &baseline).unwrap();
    assert_eq!(updates["boundary_status"], "reverted");
    assert_eq!(updates["boundary_protected"], "flakes/fly/flake.nix");
    assert_eq!(
        updates["boundary_reverted"],
        "flake.lock,flake.nix,flakes/other/flake.lock,flakes/other/flake.nix"
    );
    assert_eq!(
        fs::read_to_string(root.join("flake.nix")).unwrap(),
        "original flake\n"
    );
}

#[test]
fn handles_new_areas_and_registered_input_claims() {
    let (root, baseline) = setup_repo("newarea");
    write(&root, "flakes/newarea/flake.nix", "new flake\n");
    write(
        &root,
        "flakes/newarea/area.json",
        "{\"id\": \"newarea\", \"systems\": [\"aarch64-linux\"]}\n",
    );
    let updates = boundary(&root, "example", "14", &baseline).unwrap();
    assert_eq!(updates["boundary_status"], "claimed");
    assert_eq!(
        updates["boundary_protected"],
        "flakes/newarea/area.json,flakes/newarea/flake.nix"
    );
    let _ = fs::remove_dir_all(root.join("flakes/newarea"));
    write(&root, "flakes/other/flake.nix", "task other flake\n");
    let updates = boundary(&root, "example", "15", &baseline).unwrap();
    assert_eq!(updates["boundary_status"], "claimed");
    assert_eq!(updates["boundary_protected"], "flakes/other/flake.nix");
    let _ = git(&root, &["checkout", "--", "flakes/other/flake.nix"]);
    write(&root, "flakes/fly/flake.lock", "stale fly lock\n");
    let updates = boundary(&root, "example", "16", &baseline).unwrap();
    assert_eq!(updates["boundary_status"], "reverted");
    assert_eq!(updates["boundary_protected"], "");
}

#[test]
fn keeps_personal_host_claims_and_spec_ownership() {
    let (root, baseline) = setup_repo("personal");
    write(
        &root,
        "configurations/personal/default.nix",
        "task personal host\n",
    );
    write(&root, "flake.nix", "stale flake\n");
    let updates = boundary(&root, "example", "3", &baseline).unwrap();
    assert_eq!(updates["boundary_status"], "reverted");
    assert_eq!(
        updates["boundary_protected"],
        "configurations/personal/default.nix"
    );
    let _ = git(&root, &["checkout", "--", "flake.nix"]);
    write(
        &root,
        "configurations/personal/default.nix",
        "spec personal\n",
    );
    let updates = boundary(&root, "personal-host", "1", &baseline).unwrap();
    assert_eq!(updates["boundary_status"], "claimed");
    assert_eq!(
        updates["boundary_protected"],
        "configurations/personal/default.nix"
    );
}

#[test]
fn resets_shared_paths_and_rejects_non_commit_baseline() {
    let (root, baseline) = setup_repo("reset");
    write(&root, "flake.nix", "stale flake\n");
    write(&root, "flakes/fly/flake.nix", "stale fly flake\n");
    write(&root, "app.txt", "unrelated\n");
    let updates = reset(&root);
    assert_eq!(updates["boundary_reset"], "flake.nix,flakes/fly/flake.nix");
    assert_eq!(
        fs::read_to_string(root.join("app.txt")).unwrap(),
        "unrelated\n"
    );
    let error = boundary(&root, "example", "1", "HEAD").unwrap_err();
    assert!(error.contains("baseline_sha"), "{error}");
    let _ = baseline;
}
