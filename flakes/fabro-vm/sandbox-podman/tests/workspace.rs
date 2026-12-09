//! Package-foundation tests for the locked worker workspace.
//!
//! These tests pin the two build targets and the `iii-sdk` version that the
//! rest of the adapter is written against. They run without a private engine,
//! Podman, or any other runtime dependency.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Return the version Cargo.lock resolved for `name`, scanning the simple
/// `[[package]]` table blocks instead of adding a TOML dependency.
fn locked_version(name: &str) -> Option<String> {
    let lock = fs::read_to_string(manifest_dir().join("Cargo.lock"))
        .expect("Cargo.lock must exist next to Cargo.toml");
    let mut current_name: Option<String> = None;

    for line in lock.lines() {
        let line = line.trim();
        if line == "[[package]]" {
            current_name = None;
        } else if let Some(value) = line.strip_prefix("name = ") {
            current_name = Some(value.trim_matches('"').to_string());
        } else if let Some(value) = line.strip_prefix("version = ") {
            if current_name.as_deref() == Some(name) {
                return Some(value.trim_matches('"').to_string());
            }
        }
    }

    None
}

fn run_version(binary: &str) -> Output {
    Command::new(binary)
        .arg("--version")
        .output()
        .unwrap_or_else(|error| panic!("failed to execute {binary}: {error}"))
}

fn expected_version_line(name: &str) -> String {
    format!("{name} {}\n", env!("CARGO_PKG_VERSION"))
}

#[test]
fn lock_pins_iii_sdk_0_26_0() {
    assert_eq!(
        locked_version("iii-sdk").as_deref(),
        Some("0.26.0"),
        "Cargo.lock must pin the published iii-sdk 0.26.0 artifact"
    );
}

#[test]
fn worker_binary_reports_its_identity() {
    let output = run_version(env!("CARGO_BIN_EXE_sandbox-podman"));

    assert!(
        output.status.success(),
        "sandbox-podman --version failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        expected_version_line("sandbox-podman")
    );
}

#[test]
fn helper_binary_reports_its_identity() {
    let output = run_version(env!("CARGO_BIN_EXE_sandbox-helper"));

    assert!(
        output.status.success(),
        "sandbox-helper --version failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        expected_version_line("sandbox-helper")
    );
}

#[test]
fn worker_rejects_unknown_arguments() {
    let output = Command::new(env!("CARGO_BIN_EXE_sandbox-podman"))
        .arg("--unexpected")
        .output()
        .expect("sandbox-podman must be runnable");

    assert_eq!(
        output.status.code(),
        Some(2),
        "sandbox-podman with an unknown argument must exit 2, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("usage: sandbox-podman"),
        "sandbox-podman must explain the accepted invocation, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn helper_without_a_command_fails_closed() {
    let output = Command::new(env!("CARGO_BIN_EXE_sandbox-helper"))
        .output()
        .expect("sandbox-helper must be runnable");

    assert_eq!(
        output.status.code(),
        Some(2),
        "sandbox-helper without a command must exit 2, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("usage: sandbox-helper"),
        "sandbox-helper must explain the accepted invocation, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
