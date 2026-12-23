mod support;

use std::process::{Command, Output};
use support::{write_executable, TempDir};

const BIN: &str = env!("CARGO_BIN_EXE_nix-config");

fn run(mode: &str) -> (TempDir, Output, String) {
    let temp = TempDir::new("pin-workflow-versions");
    let bin = temp.path.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let log = temp.path.join("fabro.log");
    write_executable(
        &bin.join("fabro"),
        r#"#!/usr/bin/env bash
printf '%s\n' "$*" >> "$FABRO_LOG"
case "$1" in
  create) printf '{"run_id":"fixture-run"}\n' ;;
  inspect)
    if [ "$FABRO_MODE" = "missing-version" ]; then
      printf '[]\n'
    else
      printf '[{"run_spec":{"workflow_version_id":"fixture-version"}}]\n'
    fi
    ;;
  variable|rm) ;;
  *) exit 64 ;;
esac
"#,
    );
    let old_path = std::env::var("PATH").unwrap_or_default();
    let output = Command::new(BIN)
        .args(["pin-workflow-versions"])
        .env("PATH", format!("{}:{old_path}", bin.display()))
        .env("FABRO_LOG", &log)
        .env("FABRO_MODE", mode)
        .output()
        .unwrap();
    let calls = std::fs::read_to_string(log).unwrap_or_default();
    (temp, output, calls)
}

#[test]
fn pins_each_workflow_and_removes_registration_runs() {
    let (_temp, output, calls) = run("success");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let lines: Vec<_> = calls.lines().collect();
    assert_eq!(lines.len(), 28, "{calls}");
    assert!(lines[0].starts_with("create .fabro/workflows/kiro-spec --json"));
    assert!(lines[1].starts_with("inspect fixture-run --json"));
    assert!(lines[2].starts_with("variable set kiro_spec_workflow_version fixture-version"));
    assert_eq!(lines[3], "rm --force fixture-run");
    assert!(lines[24].starts_with("create .fabro/workflows/security-remediation --json"));
    assert!(String::from_utf8_lossy(&output.stdout).contains(
        "pinned security_remediation_workflow_version = fixture-version"
    ));
}

#[test]
fn missing_workflow_version_stops_without_setting_variable() {
    let (_temp, output, calls) = run("missing-version");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains(
        "failed to read workflow_version_id for .fabro/workflows/kiro-spec"
    ));
    assert_eq!(calls.lines().count(), 2, "{calls}");
}
