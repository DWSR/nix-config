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
            "#!/usr/bin/env bash\nprintf '%s\\n' \"$*\" >> '{}'\n",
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
            "#!/usr/bin/env bash\nprintf '%s\\n' \"$*\" >> '{}'\n",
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
            r#"#!/usr/bin/env bash
printf '%s\n' "$*" >> '{}'
if [[ " $* " == *" -X PUT "* ]]; then printf '\n200'; else printf '%s\n200' "$FABRO_GET_BODY"; fi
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
            r#"#!/usr/bin/env bash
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
fn keep_requires_digest_and_runs_without_pull() {
    let dir = temp();
    let log = dir.join("calls");
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    executable(
        &bin.join("podman"),
        &format!(
            "#!/usr/bin/env bash\nprintf '%s\\n' \"$*\" >> '{}'\n",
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
