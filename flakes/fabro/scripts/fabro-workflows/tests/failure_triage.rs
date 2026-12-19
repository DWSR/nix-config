use serde_json::{json, Value};
use std::fs;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_fabro-workflows");

fn temp_dir(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "fabro-workflows-triage-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(path.join(".git")).unwrap();
    path
}

#[test]
fn prepare_writes_window_and_context_updates() {
    let root = temp_dir("prepare");
    let output = Command::new(BIN)
        .args([
            "failure-triage",
            "prepare",
            "12",
            "3",
            "DWSR/nix-config,DWSR/total-recall",
            "100",
            "https://fabro.example/",
            "true",
        ])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let context: Value =
        serde_json::from_str(String::from_utf8_lossy(&output.stdout).trim()).unwrap();
    assert_eq!(context["context_updates"]["window_hours"], "12");
    assert_eq!(context["context_updates"]["repo_count"], "2");
    assert_eq!(context["context_updates"]["dry_run"], "true");
    let window: Value = serde_json::from_str(
        &fs::read_to_string(root.join(".git/failure-triage-window.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(window["window_hours"], 12);
    assert_eq!(window["min_occurrences"], 3);
    assert_eq!(window["repos"][1], "DWSR/total-recall");
}

#[test]
fn report_dry_run_validates_patterns_and_ignores_missing_duplicates() {
    let root = temp_dir("report");
    let window = json!({
        "window_start": "2026-01-01T00:00:00Z",
        "window_end": "2026-01-01T12:00:00Z",
        "window_hours": 12,
        "min_occurrences": 2,
        "dry_run": true,
        "repos": ["DWSR/nix-config"],
        "fabro_web_base": "https://fabro.example",
    });
    fs::write(
        root.join(".git/failure-triage-window.json"),
        serde_json::to_string(&window).unwrap(),
    )
    .unwrap();
    let analysis = json!({
        "runs": [
            {"run_id": "01ABCDEFGH", "repository": "DWSR/nix-config", "workflow": "ci", "completed_at": "2026-01-01T10:00:00Z", "failure_message": "nix build failed"},
            {"run_id": "01ABCDEFGI", "repository": "DWSR/nix-config", "workflow": "ci", "completed_at": "2026-01-01T11:00:00Z", "failure_message": "nix build failed"}
        ],
        "patterns": [
            {
                "repository": "DWSR/nix-config",
                "fingerprint": "Nix Build Failed",
                "failure_mode": "nix build failed",
                "remediation": "Fix the nix build.",
                "run_ids": ["01ABCDEFGH", "01ABCDEFGI", "01ABCDEFGH"]
            },
            {
                "repository": "DWSR/nix-config",
                "failure_mode": "too few",
                "remediation": "none",
                "run_ids": ["01ABCDEFGH"]
            }
        ]
    });
    fs::write(
        root.join(".git/failure-triage-analysis.json"),
        serde_json::to_string(&analysis).unwrap(),
    )
    .unwrap();
    let output = Command::new(BIN)
        .args(["failure-triage", "report"])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let context: Value =
        serde_json::from_str(String::from_utf8_lossy(&output.stdout).trim()).unwrap();
    assert_eq!(context["context_updates"]["patterns_detected"], "2");
    assert_eq!(context["context_updates"]["patterns_valid"], "1");
    assert_eq!(context["context_updates"]["dry_run"], "true");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("would file [DWSR/nix-config] nix build failed"));
    assert!(stderr.contains("below the threshold 2"));
}
