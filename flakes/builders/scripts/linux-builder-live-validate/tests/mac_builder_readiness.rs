use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_mac-builder-readiness");

fn temp_dir(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "mac-builder-readiness-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn fixture(name: &str) -> (PathBuf, PathBuf) {
    let root = temp_dir(name);
    let log = root.join("commands.log");
    for (name, script) in [
        (
            "ssh",
            r##"#!/bin/sh
printf 'ssh %s\n' "$*" >> "$MAC_READINESS_LOG"
case "$*" in
  *"nix eval --raw --impure --expr builtins.currentSystem"*)
    if [ "${FAKE_SSH_FAIL:-}" = "system" ]; then exit 1; fi
    printf '%s\n' "$FAKE_REMOTE_SYSTEM"
    ;;
  *)
    if [ "${FAKE_SSH_FAIL:-}" = "connect" ]; then exit 1; fi
    ;;
esac
"##,
        ),
        (
            "nix",
            r##"#!/bin/sh
printf 'nix %s\n' "$*" >> "$MAC_READINESS_LOG"
printf 'ssh options %s\n' "${NIX_SSHOPTS:-}" >> "$MAC_READINESS_LOG"
if [ "${FAKE_NIX_FAIL:-}" = "ping" ]; then exit 1; fi
"##,
        ),
    ] {
        let path = root.join(name);
        fs::write(&path, script).unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(path, permissions).unwrap();
    }
    (root, log)
}

fn run(
    root: &std::path::Path,
    args: &[&str],
    fail: &[(&str, &str)],
    remote_system: &str,
) -> Output {
    let mut command = Command::new(BIN);
    command
        .args(args)
        .env("PATH", root)
        .env("MAC_READINESS_LOG", root.join("commands.log"))
        .env("FAKE_REMOTE_SYSTEM", remote_system);
    for (key, value) in fail {
        command.env(key, value);
    }
    command.output().unwrap()
}

#[test]
fn checks_ssh_system_and_store_ping_with_identity() {
    let (root, log) = fixture("ready");
    let output = run(
        &root,
        &[
            "--user",
            "alice",
            "--host",
            "builder.example",
            "--port",
            "2299",
            "--identity",
            "/tmp/key file",
        ],
        &[],
        "aarch64-darwin",
    );
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("endpoint ssh-ng://alice@builder.example:2299"));
    assert!(stdout.contains("OK (aarch64-darwin)"));
    assert!(stdout.contains("mac-builder-readiness: READY"));
    let calls = fs::read_to_string(log).unwrap();
    assert!(calls.contains("ssh -p 2299 -i /tmp/key file alice@builder.example true"));
    assert!(calls.contains("nix eval --raw --impure --expr builtins.currentSystem"));
    assert!(calls.contains("ssh options -p 2299 -i /tmp/key file"));
    assert!(calls.contains("nix store ping --store ssh-ng://alice@builder.example"));
}

#[test]
fn stops_when_ssh_or_remote_system_check_fails() {
    let (root, log) = fixture("ssh-failure");
    let output = run(
        &root,
        &[],
        &[("FAKE_SSH_FAIL", "connect")],
        "aarch64-darwin",
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("  FAIL\n"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("FAILED: ssh"));
    assert_eq!(fs::read_to_string(&log).unwrap().lines().count(), 1);

    let (root, log) = fixture("system-failure");
    let output = run(&root, &[], &[("FAKE_SSH_FAIL", "system")], "aarch64-darwin");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("FAIL (ssh error)"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("FAILED: currentSystem"));
    assert_eq!(fs::read_to_string(log).unwrap().lines().count(), 2);
}

#[test]
fn rejects_wrong_remote_system_and_store_ping_failure() {
    let (root, _log) = fixture("wrong-system");
    let output = run(&root, &[], &[], "x86_64-linux");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("FAIL (got x86_64-linux)"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("FAILED: currentSystem"));

    let (root, log) = fixture("store-ping");
    let output = run(&root, &[], &[("FAKE_NIX_FAIL", "ping")], "aarch64-darwin");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("  FAIL\n"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("FAILED: store-ping"));
    assert!(fs::read_to_string(log).unwrap().contains("nix store ping"));
}

#[test]
fn preserves_help_version_and_argument_errors() {
    let root = temp_dir("arguments");
    let output = run(&root, &["--help"], &[], "aarch64-darwin");
    assert!(output.status.success());
    let help = String::from_utf8_lossy(&output.stderr);
    assert!(help.contains("Usage:"));
    assert!(help.contains("\n  mac-builder-readiness [--user USER]"));
    assert!(help.contains("\n  --user USER"));

    let output = run(&root, &["--version"], &[], "aarch64-darwin");
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "mac-builder-readiness 0.1.0\n"
    );

    for (args, message) in [
        (&["--user"][..], "--user requires a value"),
        (&["--user", "--host"][..], "--user requires a value"),
        (&["--bogus"][..], "unknown option: --bogus"),
        (&["unexpected"][..], "unexpected argument: unexpected"),
    ] {
        let output = run(&root, args, &[], "aarch64-darwin");
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains(message));
    }
}
