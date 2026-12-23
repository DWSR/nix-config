use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_mac-builder-tailscale-auth");

fn temp_dir(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "mac-builder-tailscale-auth-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn executable(root: &std::path::Path, name: &str, body: &str) {
    let path = root.join(name);
    fs::write(&path, body).unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

fn fixture(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let root = temp_dir(name);
    let credential = root.join("auth-key");
    let log = root.join("commands.log");
    fs::write(&credential, "fixture-auth-key\n").unwrap();
    executable(
        &root,
        "tailscale",
        r##"#!/bin/sh
case "$1" in
  status)
    printf 'tailscale %s\n' "$*" >> "$AUTH_TEST_LOG"
    [ "${FAKE_STATUS_FAIL:-}" != yes ] || exit 7
    if [ "${FAKE_STATUS_FAIL_FIRST:-}" = yes ]; then
      count=0
      if [ -f "$AUTH_TEST_STATUS_COUNT" ]; then read -r count < "$AUTH_TEST_STATUS_COUNT"; fi
      count=$((count + 1))
      printf '%s\n' "$count" > "$AUTH_TEST_STATUS_COUNT"
      [ "$count" -ne 1 ] || exit 7
    fi
    printf '{"BackendState":"%s"}\n' "$FAKE_BACKEND_STATE"
    ;;
  up)
    printf 'tailscale up\n' >> "$AUTH_TEST_LOG"
    shift
    for arg in "$@"; do printf 'up-arg <%s>\n' "$arg" >> "$AUTH_TEST_LOG"; done
    [ "${FAKE_UP_FAIL:-}" != yes ] || exit 8
    ;;
  *) exit 99 ;;
esac
"##,
    );
    executable(
        &root,
        "jq",
        r##"#!/bin/sh
printf 'jq %s\n' "$*" >> "$AUTH_TEST_LOG"
[ "${FAKE_JQ_FAIL:-}" != yes ] || { printf '%s\n' 'fake jq error' >&2; exit 4; }
while IFS= read -r _; do :; done
printf '%s\n' "$FAKE_JQ_STATE"
"##,
    );
    executable(
        &root,
        "sleep",
        r##"#!/bin/sh
printf 'sleep %s\n' "$*" >> "$AUTH_TEST_LOG"
count=0
if [ -f "$AUTH_TEST_SLEEP_COUNT" ]; then read -r count < "$AUTH_TEST_SLEEP_COUNT"; fi
count=$((count + 1))
printf '%s\n' "$count" > "$AUTH_TEST_SLEEP_COUNT"
[ "$count" -lt "${FAKE_SLEEP_FAIL_ON:-2147483647}" ] || exit 8
"##,
    );
    (root, credential, log)
}

fn run(
    root: &std::path::Path,
    credential: &std::path::Path,
    state: &str,
    extra: &[&str],
) -> Output {
    let mut command = Command::new(BIN);
    command
        .args(["--auth-key-file", credential.to_str().unwrap()])
        .args([
            "--hostname",
            "mac-builder",
            "--tag",
            "tag:nix-remote-builder",
        ])
        .args(["--tailscale", root.join("tailscale").to_str().unwrap()])
        .args(extra)
        .env("PATH", root)
        .env("AUTH_TEST_LOG", root.join("commands.log"))
        .env("FAKE_BACKEND_STATE", state)
        .env("FAKE_JQ_STATE", state);
    command.output().unwrap()
}

fn up_calls(log: &str) -> usize {
    log.lines().filter(|line| *line == "tailscale up").count()
}

#[test]
fn running_state_does_not_attempt_authentication() {
    let (root, credential, log) = fixture("running");
    let output = run(&root, &credential, "Running", &["--once"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let calls = fs::read_to_string(log).unwrap();
    assert!(calls.contains("tailscale status --json"));
    assert_eq!(up_calls(&calls), 0);
    assert!(!String::from_utf8_lossy(&output.stderr).contains("FABRO_TAILSCALE_UP_ATTEMPT"));
}

#[test]
fn login_states_use_the_ephemeral_preauthorized_key() {
    for state in ["NeedsLogin", "NeedsMachineAuth", "Stopped"] {
        let (root, credential, log) = fixture(state);
        let output = run(&root, &credential, state, &["--once"]);
        assert!(
            output.status.success(),
            "{state}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let calls = fs::read_to_string(log).unwrap();
        assert_eq!(up_calls(&calls), 1, "{state}: {calls}");
        assert!(calls
            .contains("up-arg <--auth-key=fixture-auth-key?ephemeral=true&preauthorized=true>"));
        assert!(calls.contains("up-arg <--advertise-tags=tag:nix-remote-builder>"));
        assert!(calls.contains("up-arg <--hostname=mac-builder>"));
        assert!(calls.contains("up-arg <--accept-dns=false>"));
        assert_eq!(
            calls
                .lines()
                .filter(|line| line.starts_with("up-arg "))
                .count(),
            4
        );
        assert!(String::from_utf8_lossy(&output.stderr).contains("FABRO_TAILSCALE_UP_ATTEMPT"));
    }
}

#[test]
fn missing_or_empty_credentials_never_call_tailscale() {
    for missing in [false, true] {
        let (root, credential, log) = fixture("missing-key");
        if missing {
            fs::remove_file(&credential).unwrap();
        } else {
            fs::write(&credential, "").unwrap();
        }
        let output = run(&root, &credential, "NeedsLogin", &["--once"]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr)
            .contains("Tailscale auth credential missing or empty"));
        assert!(String::from_utf8_lossy(&output.stderr).contains(credential.to_str().unwrap()));
        assert!(!log.exists());
        assert!(!String::from_utf8_lossy(&output.stderr).contains("FABRO_TAILSCALE_UP_ATTEMPT"));
    }
}

#[test]
fn status_parse_and_up_failures_return_nonzero() {
    let (root, credential, log) = fixture("status-fail");
    let output = Command::new(BIN)
        .args([
            "--auth-key-file",
            credential.to_str().unwrap(),
            "--hostname",
            "mac-builder",
            "--tag",
            "tag:nix-remote-builder",
            "--tailscale",
            root.join("tailscale").to_str().unwrap(),
            "--once",
        ])
        .env("PATH", &root)
        .env("AUTH_TEST_LOG", &log)
        .env("FAKE_BACKEND_STATE", "NeedsLogin")
        .env("FAKE_JQ_STATE", "NeedsLogin")
        .env("FAKE_STATUS_FAIL", "yes")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("tailscale status failed"));
    assert_eq!(up_calls(&fs::read_to_string(&log).unwrap()), 0);

    let (root, credential, log) = fixture("jq-fail");
    let output = Command::new(BIN)
        .args([
            "--auth-key-file",
            credential.to_str().unwrap(),
            "--hostname",
            "mac-builder",
            "--tag",
            "tag:nix-remote-builder",
            "--tailscale",
            root.join("tailscale").to_str().unwrap(),
            "--once",
        ])
        .env("PATH", &root)
        .env("AUTH_TEST_LOG", &log)
        .env("FAKE_BACKEND_STATE", "NeedsLogin")
        .env("FAKE_JQ_STATE", "NeedsLogin")
        .env("FAKE_JQ_FAIL", "yes")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("invalid tailscale status response"));
    assert_eq!(up_calls(&fs::read_to_string(&log).unwrap()), 0);

    let (root, credential, log) = fixture("up-fail");
    let output = Command::new(BIN)
        .args([
            "--auth-key-file",
            credential.to_str().unwrap(),
            "--hostname",
            "mac-builder",
            "--tag",
            "tag:nix-remote-builder",
            "--tailscale",
            root.join("tailscale").to_str().unwrap(),
            "--once",
        ])
        .env("PATH", &root)
        .env("AUTH_TEST_LOG", &log)
        .env("FAKE_BACKEND_STATE", "NeedsLogin")
        .env("FAKE_JQ_STATE", "NeedsLogin")
        .env("FAKE_UP_FAIL", "yes")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("tailscale up failed"));
    assert_eq!(up_calls(&fs::read_to_string(log).unwrap()), 1);
}

#[test]
fn default_mode_retries_failed_iterations() {
    let (root, credential, log) = fixture("retries");
    let output = Command::new(BIN)
        .args([
            "--auth-key-file",
            credential.to_str().unwrap(),
            "--hostname",
            "mac-builder",
            "--tag",
            "tag:nix-remote-builder",
            "--tailscale",
            root.join("tailscale").to_str().unwrap(),
            "--interval",
            "0",
        ])
        .env("PATH", &root)
        .env("AUTH_TEST_LOG", &log)
        .env("AUTH_TEST_STATUS_COUNT", root.join("status-count"))
        .env("AUTH_TEST_SLEEP_COUNT", root.join("sleep-count"))
        .env("FAKE_STATUS_FAIL_FIRST", "yes")
        .env("FAKE_BACKEND_STATE", "Running")
        .env("FAKE_JQ_STATE", "Running")
        .env("FAKE_SLEEP_FAIL_ON", "2")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(8));
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("Tailscale authentication iteration failed"));
    let calls = fs::read_to_string(log).unwrap();
    assert_eq!(
        calls
            .lines()
            .filter(|line| line.starts_with("tailscale status "))
            .count(),
        2
    );
    assert_eq!(
        calls
            .lines()
            .filter(|line| line.starts_with("sleep "))
            .count(),
        2
    );
    assert_eq!(up_calls(&calls), 0);
}

#[test]
fn rejects_unsupported_state_and_bad_arguments() {
    let missing_value = Command::new(BIN)
        .args(["--auth-key-file"])
        .output()
        .unwrap();
    assert_eq!(missing_value.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing_value.stderr)
        .contains("missing value for --auth-key-file"));

    let (root, credential, log) = fixture("unsupported");
    let output = run(&root, &credential, "UnknownState", &["--once"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("unsupported tailscale BackendState: UnknownState"));
    assert_eq!(up_calls(&fs::read_to_string(log).unwrap()), 0);

    for args in [
        vec!["--once"],
        vec!["--auth-key-file", "/tmp/key", "--once", "--unknown"],
    ] {
        let output = Command::new(BIN).args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
    }
}
