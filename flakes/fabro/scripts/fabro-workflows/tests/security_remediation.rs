use fabro_workflows::security_remediation::{artifact_paths, parse_finding_ref};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_fabro-workflows");
const STATE_PATH: &str = ".git/security-remediation-state.json";

fn temp_dir(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "fabro-workflows-sr-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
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

fn make_repo(name: &str) -> (PathBuf, String) {
    let root = temp_dir(name);
    let work = root.join("work");
    fs::create_dir_all(&work).unwrap();
    git(&work, &["init", "-b", "main"]);
    git(&work, &["config", "user.email", "test@example.test"]);
    git(&work, &["config", "user.name", "Test"]);
    fs::write(work.join("flake.nix"), "{}\n").unwrap();
    git(&work, &["add", "-A"]);
    git(&work, &["commit", "-m", "init"]);
    let baseline = git(&work, &["rev-parse", "HEAD"]);
    let state = json!({
        "finding": "dependabot:12",
        "source": "dependabot",
        "alert_number": 12,
        "title": "Prototype pollution in lodash",
        "url": "https://github.com/DWSR/nix-config/security/dependabot/12",
        "repo": "DWSR/nix-config",
        "trunk": "main",
        "branch": "security/dependabot-12",
        "baseline_sha": baseline,
        "remote_branch_sha": null,
        "alert_open": true,
        "verify_baseline": null,
        "fix_round": 0,
        "published": null,
        "created_at": "2026-10-30T00:00:00Z",
    });
    fs::write(
        work.join(STATE_PATH),
        serde_json::to_string(&state).unwrap(),
    )
    .unwrap();
    (work, baseline)
}

fn run_binary(work: &Path, args: &[&str], stdin: Option<&str>) -> std::process::Output {
    let mut child = Command::new(BIN)
        .args(args)
        .current_dir(work)
        .env("GITHUB_TOKEN", "test-token")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(text) = stdin {
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }
    child.wait_with_output().unwrap()
}

fn context(output: &std::process::Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value =
        serde_json::from_str(String::from_utf8_lossy(&output.stdout).trim()).unwrap();
    value["context_updates"].clone()
}

fn read_state(work: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(work.join(STATE_PATH)).unwrap()).unwrap()
}

#[test]
fn parse_finding_ref_accepts_every_documented_spelling_and_rejects_others() {
    for value in [
        "dependabot:12",
        "dependabot#12",
        "dependabot/12",
        "  dependabot:12  ",
        "https://github.com/DWSR/nix-config/security/dependabot/12",
        "https://github.com/DWSR/nix-config/security/dependabot/12/",
    ] {
        assert_eq!(
            parse_finding_ref(value),
            Ok(("dependabot".to_string(), 12)),
            "{value}"
        );
    }
    for value in [
        "code-scanning:45",
        "code-scanning#45",
        "code-scanning/45",
        "https://github.com/DWSR/nix-config/security/code-scanning/45",
    ] {
        assert_eq!(
            parse_finding_ref(value),
            Ok(("code-scanning".to_string(), 45)),
            "{value}"
        );
    }
    for value in [
        "",
        "secret-scanning:3",
        "dependabot",
        "dependabot:abc",
        "https://github.com/DWSR/nix-config/security/secret-scanning/7",
    ] {
        let error = parse_finding_ref(value).unwrap_err();
        assert!(error.contains("<source>:<number>"), "{error}");
        assert!(error.contains("alert URL"), "{error}");
    }
}

#[test]
fn artifact_paths_detects_cache_and_build_segments() {
    let paths = vec![
        "src/main.rs".to_string(),
        ".cache/nix/file".to_string(),
        "target/debug/app".to_string(),
        "node_modules/left-pad/index.js".to_string(),
        "docs/design.md".to_string(),
    ];
    assert_eq!(
        artifact_paths(&paths),
        vec![
            ".cache/nix/file",
            "target/debug/app",
            "node_modules/left-pad/index.js"
        ]
    );
}

#[test]
fn snapshot_and_verify_guard_cover_clean_changed_and_moved_cases() {
    let (work, baseline) = make_repo("guard");
    fs::write(work.join("flake.nix"), "{\"fixed\": true}\n").unwrap();
    let snapshot = run_binary(&work, &["security-remediation", "snapshot"], None);
    let updates = context(&snapshot);
    assert_eq!(updates, json!({}));
    let state = read_state(&work);
    assert_eq!(state["verify_baseline"]["head"], baseline);
    assert_eq!(
        state["verify_baseline"]["diff_sha256"]
            .as_str()
            .unwrap()
            .len(),
        64
    );

    fs::create_dir_all(work.join(".cache")).unwrap();
    fs::write(work.join(".cache/output.json"), "{}\n").unwrap();
    let verify = run_binary(&work, &["security-remediation", "verify_guard"], None);
    assert_eq!(context(&verify), json!({"tree_unchanged": "true"}));

    fs::write(work.join("flake.nix"), "{\"fixed\": false}\n").unwrap();
    let verify = run_binary(&work, &["security-remediation", "verify_guard"], None);
    let updates = context(&verify);
    assert_eq!(updates["tree_unchanged"], "false");
    assert!(updates["stage_failure"]
        .as_str()
        .unwrap()
        .contains("tracked"));
}

#[test]
fn verify_guard_requires_snapshot_and_detects_head_move() {
    let (work, _baseline) = make_repo("head");
    let verify = run_binary(&work, &["security-remediation", "verify_guard"], None);
    assert!(!verify.status.success());
    assert!(String::from_utf8_lossy(&verify.stderr).contains("snapshot"));
    let _ = run_binary(&work, &["security-remediation", "snapshot"], None);
    git(
        &work,
        &[
            "commit",
            "--allow-empty",
            "-m",
            "verify stage should never commit",
        ],
    );
    let verify = run_binary(&work, &["security-remediation", "verify_guard"], None);
    let updates = context(&verify);
    assert_eq!(updates["tree_unchanged"], "false");
    assert!(updates["stage_failure"]
        .as_str()
        .unwrap()
        .contains("HEAD moved"));
}

#[test]
fn rework_increments_rounds_and_reports_stage_failure() {
    let (work, _baseline) = make_repo("rework");
    let first = run_binary(&work, &["security-remediation", "rework"], None);
    assert_eq!(context(&first), json!({"fix_round": "1"}));
    assert_eq!(read_state(&work)["fix_round"], 1);
    let state = read_state(&work);
    let mut state = state;
    state["fix_round"] = json!(3);
    fs::write(
        work.join(STATE_PATH),
        serde_json::to_string(&state).unwrap(),
    )
    .unwrap();
    let fourth = run_binary(&work, &["security-remediation", "rework"], None);
    let updates = context(&fourth);
    assert_eq!(updates["fix_round"], "4");
    assert!(updates["stage_failure"]
        .as_str()
        .unwrap()
        .contains(".git/security-remediation-test.log"));
}

#[test]
fn fail_prefixes_recorded_stage_and_exits_nonzero() {
    let (work, _baseline) = make_repo("fail");
    fs::write(
        work.join(".git/security-remediation-failed-stage"),
        "verify (verify fixes)\n",
    )
    .unwrap();
    let output = run_binary(
        &work,
        &["security-remediation", "fail"],
        Some("pytest failed"),
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("security-remediation: verify (verify fixes) failed: pytest failed"));
}
