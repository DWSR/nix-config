use fabro_workflows::dispatch::failure_message;
use serde_json::json;
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_fabro-workflows");

fn temp_dir() -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "fabro-workflows-dispatch-{}-{}",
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
fn failure_message_formats_stage_and_detail_cases() {
    assert_eq!(
        failure_message("scan (scan)", "boom"),
        "scan (scan) failed: boom"
    );
    let message = failure_message("scan (scan)", "");
    assert!(message.contains("scan (scan) failed; inspect"));
    assert!(message.contains(".git/dispatch-queue.json"));
    let message = failure_message("", "");
    assert!(message.contains("did not report itself"));
}

#[test]
fn stage_fail_uses_marker_and_recorded_error() {
    let root = temp_dir();
    fs::write(
        root.join(".git/dispatch-failed-stage"),
        "match (match dispatch rules)",
    )
    .unwrap();
    fs::write(
        root.join(".git/dispatch-failure.json"),
        json!({"stage": "match (match dispatch rules)", "error": "ambiguous labels"}).to_string(),
    )
    .unwrap();
    let mut child = Command::new(BIN)
        .args(["dispatch-stage", "fail"])
        .current_dir(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.as_mut().unwrap().write_all(b"").unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("dispatch: match (match dispatch rules) failed: ambiguous labels"));
}
