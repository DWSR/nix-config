use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

fn temp() -> PathBuf {
    let nonce = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("fabro-vm-tools-{}-{nonce}", std::process::id()));
    fs::create_dir_all(&path).unwrap();
    path
}

fn executable(path: &PathBuf, body: &str) {
    fs::write(path, body).unwrap();
    let mut mode = fs::metadata(path).unwrap().permissions();
    mode.set_mode(0o755);
    fs::set_permissions(path, mode).unwrap();
}

#[test]
fn load_checks_digest_and_calls_podman_in_order() {
    let dir = temp();
    let log = dir.join("calls");
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    executable(
        &bin.join("podman"),
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n",
            log.display()
        ),
    );
    let digest = dir.join("image.digest");
    fs::write(&digest, "sha256:deadbeef\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fabro-vm-tools"))
        .args([
            "sandbox-image-load",
            "example/image",
            "/nix/store/image.tar",
            digest.to_str().unwrap(),
        ])
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("FABRO_SANDBOX_DIGEST_OUTPUT", dir.join("recorded-digest"))
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read_to_string(dir.join("recorded-digest")).unwrap(),
        "sha256:deadbeef\n"
    );
    let calls = fs::read_to_string(log).unwrap();
    assert!(calls
        .lines()
        .next()
        .unwrap()
        .starts_with("load -i /nix/store/image.tar"));
    assert_eq!(
        calls.lines().nth(1),
        Some("image exists example/image@sha256:deadbeef")
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn smoke_runs_all_read_only_probes_by_immutable_reference() {
    let dir = temp();
    let log = dir.join("calls");
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    executable(
        &bin.join("podman"),
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n",
            log.display()
        ),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_fabro-vm-tools"))
        .args([
            "sandbox-smoke",
            "example/image",
            "example/image@sha256:deadbeef",
        ])
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let calls = fs::read_to_string(log).unwrap();
    assert_eq!(calls.lines().count(), 8, "{calls}");
    assert!(calls
        .lines()
        .all(|line| line.starts_with("run --rm example/image@sha256:deadbeef /bin/bash -c ")));
    assert!(String::from_utf8_lossy(&output.stdout)
        .contains("all steps passed (ref=example/image@sha256:deadbeef)"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn reconcile_updates_environment_with_revision_guard_and_preserves_other_fields() {
    let dir = temp();
    let log = dir.join("calls");
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    executable(
        &bin.join("curl"),
        &format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> '{}'
case " $* " in *" -X PUT "*) printf '\n200' ;; *) printf '%s\n200' "$FABRO_GET_BODY" ;; esac
"#,
            log.display()
        ),
    );
    let digest = dir.join("digest");
    fs::write(&digest, "sha256:deadbeef\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fabro-vm-tools"))
        .args(["sandbox-env-reconcile", "example/image"])
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("FABRO_DEV_TOKEN", "unit-test-token")
        .env("FABRO_API_BASE", "http://fabro.test/api/v1")
        .env("FABRO_SANDBOX_DIGEST_FILE", &digest)
        .env(
            "FABRO_GET_BODY",
            r#"{"id":"id-1","revision":"rev-7","image":{"docker":"old"},"resources":{"cpu":2}}"#,
        )
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let calls = fs::read_to_string(log).unwrap();
    assert!(calls.contains("If-Match: \"rev-7\""));
    assert!(calls.contains("example/image@sha256:deadbeef"));
    assert!(calls.contains(r#""resources":{"cpu":2}"#));
    assert!(!calls.contains("id-1"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn reconcile_is_idempotent_when_reference_already_matches() {
    let dir = temp();
    let log = dir.join("calls");
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    executable(
        &bin.join("curl"),
        &format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> '{}'
printf '%s\n200' "$FABRO_GET_BODY"
"#,
            log.display()
        ),
    );
    let digest = dir.join("digest");
    fs::write(&digest, "sha256:deadbeef\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fabro-vm-tools"))
        .args(["sandbox-env-reconcile", "example/image"])
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("FABRO_DEV_TOKEN", "unit-test-token")
        .env("FABRO_SANDBOX_DIGEST_FILE", &digest)
        .env(
            "FABRO_GET_BODY",
            r#"{"revision":"rev-7","image":{"docker":"example/image@sha256:deadbeef"}}"#,
        )
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!fs::read_to_string(log).unwrap().contains("-X PUT"));
    assert!(String::from_utf8_lossy(&output.stdout).contains("(no change)"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn verify_help_documents_subcommands_and_environment_overrides() {
    let output = Command::new(env!("CARGO_BIN_EXE_fabro-vm-tools"))
        .args([
            "sandbox-verify",
            "example/image",
            "/archive",
            "/digest",
            "/smoke",
            "--help",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let help = String::from_utf8_lossy(&output.stdout);
    for item in [
        "reproducibility",
        "wiring",
        "smoke",
        "all",
        "FABRO_SANDBOX_ARCHIVE",
        "FABRO_SANDBOX_DIGEST_PATH",
        "FABRO_SANDBOX_DIGEST_FILE",
        "FABRO_API_BASE",
        "FABRO_DEV_TOKEN",
        "FABRO_SANDBOX_SMOKE_BIN",
    ] {
        assert!(help.contains(item), "help must document {item}: {help}");
    }
}

#[test]
fn verify_wiring_checks_the_persisted_immutable_reference() {
    let dir = temp();
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    executable(
        &bin.join("curl"),
        r#"#!/bin/sh
printf '%s\n200' '{"image":{"docker":"example/image@sha256:deadbeef"}}'
"#,
    );
    let digest = dir.join("digest");
    fs::write(&digest, "sha256:deadbeef\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fabro-vm-tools"))
        .args([
            "sandbox-verify",
            "example/image",
            "/archive",
            "/digest",
            "/smoke",
            "wiring",
        ])
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("FABRO_DEV_TOKEN", "unit-test-token")
        .env("FABRO_SANDBOX_DIGEST_FILE", &digest)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout)
        .contains("default environment references example/image@sha256:deadbeef"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn verify_smoke_executes_the_configured_smoke_binary() {
    let dir = temp();
    let smoke = dir.join("smoke");
    executable(&smoke, "#!/bin/sh\nexit 0\n");
    let output = Command::new(env!("CARGO_BIN_EXE_fabro-vm-tools"))
        .args([
            "sandbox-verify",
            "example/image",
            "/archive",
            "/digest",
            smoke.to_str().unwrap(),
            "smoke",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("fabro-sandbox-smoke passed"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn keep_requires_digest_and_runs_without_pull() {
    let dir = temp();
    let log = dir.join("calls");
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    executable(
        &bin.join("podman"),
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n",
            log.display()
        ),
    );
    let digest = dir.join("image.digest");
    fs::write(&digest, "sha256:deadbeef\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fabro-vm-tools"))
        .args([
            "sandbox-image-keep",
            "example/image",
            digest.to_str().unwrap(),
        ])
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let calls = fs::read_to_string(log).unwrap();
    assert!(calls.contains("image exists example/image@sha256:deadbeef"));
    assert!(calls.contains("rm --force --ignore fabro-sandbox-image-keep"));
    assert!(calls.contains("run --rm --name fabro-sandbox-image-keep --pull=never"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn health_check_retries_until_the_endpoint_returns_success() {
    let dir = temp();
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    executable(
        &bin.join("curl"),
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$CURL_ARGS"
if [ -e "$CURL_CALLS" ]; then
  printf x >> "$CURL_CALLS"
  exit 0
fi
printf x > "$CURL_CALLS"
exit 1
"#,
    );
    let calls = dir.join("curl-calls");
    let call_args = dir.join("curl-args");
    let output = Command::new(env!("CARGO_BIN_EXE_fabro-vm-tools"))
        .args([
            "health-check",
            "http://fabro.test/api/v1/health",
            "3",
            "0",
            "fabro-health-gate",
            "/api/v1/health",
            "--report-probes",
        ])
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("CURL_CALLS", &calls)
        .env("CURL_ARGS", &call_args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read_to_string(calls).unwrap(), "xx");
    let call_args = fs::read_to_string(call_args).unwrap();
    assert_eq!(call_args.lines().count(), 2);
    assert!(call_args.lines().all(|line| line.contains("-fsS --connect-timeout 2 --max-time 4 -o /dev/null http://fabro.test/api/v1/health")));
    assert!(String::from_utf8_lossy(&output.stderr).contains("probe 1/3 failed, retrying"));
    assert!(!String::from_utf8_lossy(&output.stderr).contains("never returned 200"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn health_check_reports_the_final_failure_after_all_attempts() {
    let dir = temp();
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    executable(
        &bin.join("curl"),
        r#"#!/bin/sh
printf x >> "$CURL_CALLS"
exit 1
"#,
    );
    let calls = dir.join("curl-calls");
    let output = Command::new(env!("CARGO_BIN_EXE_fabro-vm-tools"))
        .args([
            "health-check",
            "http://fabro.test/healthz",
            "2",
            "0",
            "fabro-api-bridge-health-gate",
            "/healthz",
        ])
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("CURL_CALLS", &calls)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(fs::read_to_string(calls).unwrap(), "xx");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "fabro-api-bridge-health-gate: /healthz never returned 200\n"
    );
    fs::remove_dir_all(dir).unwrap();
}
