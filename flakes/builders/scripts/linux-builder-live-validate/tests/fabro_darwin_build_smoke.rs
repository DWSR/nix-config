use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_fabro-darwin-build-smoke");

fn temp_dir(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "fabro-darwin-build-smoke-{name}-{}-{}",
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
    let client_key = root.join("client-key");
    let host_key = root.join("host-key");
    let machines = root.join("machines");
    let digest = root.join("digest");
    let log = root.join("podman.log");
    let podman = root.join("podman");
    fs::write(&client_key, "fixture client key").unwrap();
    fs::write(&host_key, "fixture host key").unwrap();
    fs::write(
        &machines,
        "ssh-ng://builder aarch64-darwin /key 4 2 - - pin\n",
    )
    .unwrap();
    fs::write(&digest, "sha256:fixture\n").unwrap();
    fs::write(
        &podman,
        r##"#!/bin/sh
printf 'CALL\n' >> "$FABRO_BUILD_SMOKE_TEST_LOG"
printf '%s\n' "$*" >> "$FABRO_BUILD_SMOKE_TEST_LOG"
case "$*" in
  *"nix build"*)
    if [ "${FAKE_PODMAN_FAIL_STEP:-}" = "build" ]; then
      printf '%s\n' 'fake build error' >&2
      exit 7
    fi
    printf '%s\n' "$FAKE_STORE_PATH"
    ;;
  *"test -e"*)
    if [ "${FAKE_PODMAN_FAIL_STEP:-}" = "verify" ]; then
      printf '%s\n' 'fake verification error' >&2
      exit 8
    fi
    ;;
  *) exit 99 ;;
esac
"##,
    )
    .unwrap();
    let mut permissions = fs::metadata(&podman).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&podman, permissions).unwrap();

    (root, log)
}

fn invoke(name: &str, args: &[&str], fail_step: Option<&str>) -> (Output, PathBuf, PathBuf) {
    let (root, log) = fixture(name);
    let output = fixture_command(&root, &log, fail_step, args, "registry/fabro");
    (output, root, log)
}

fn fixture_command(
    root: &std::path::Path,
    log: &std::path::Path,
    fail_step: Option<&str>,
    args: &[&str],
    runtime_image: &str,
) -> Output {
    let client_key = root.join("client-key");
    let host_key = root.join("host-key");
    let machines = root.join("machines");
    let digest = root.join("digest");
    let podman = root.join("podman");
    let mut command = Command::new(BIN);
    command
        .args(args)
        .env("FABRO_BUILD_SMOKE_CLIENT_KEY", client_key)
        .env("FABRO_BUILD_SMOKE_HOST_KEY", host_key)
        .env("FABRO_BUILD_SMOKE_MACHINES", machines)
        .env("FABRO_BUILD_SMOKE_DIGEST", digest)
        .env("FABRO_BUILD_SMOKE_PODMAN", podman)
        .env("FABRO_BUILD_SMOKE_IMAGE", runtime_image)
        .env("FABRO_BUILD_SMOKE_STORE_ROOT", "/guest/nix/store")
        .env("FABRO_BUILD_SMOKE_TEST_LOG", log)
        .env("FAKE_STORE_PATH", "/guest/nix/store/0123456789abcdef-smoke");
    if let Some(step) = fail_step {
        command.env("FAKE_PODMAN_FAIL_STEP", step);
    }
    command.output().unwrap()
}

#[test]
fn uses_digest_and_runs_both_guest_checks() {
    let (output, _root, log) = invoke("success", &[], None);
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("STEP 1: Preflight"));
    assert!(stdout.contains("STEP 2: Build Darwin derivation"));
    assert!(stdout.contains("STEP 3: Verify guest store path"));
    assert!(stdout.contains("Darwin build smoke output: /guest/nix/store/0123456789abcdef-smoke"));
    let calls = fs::read_to_string(log).unwrap();
    assert!(calls.contains("registry/fabro@sha256:fixture"));
    assert!(calls.contains("aarch64-darwin"));
    assert!(calls.contains("test -e"));
}

#[test]
fn explicit_image_skips_digest_and_rejects_extra_arguments() {
    let (root, log) = fixture("explicit-image");
    fs::remove_file(root.join("digest")).unwrap();
    let output = fixture_command(
        &root,
        &log,
        None,
        &["registry/override:tag"],
        "registry/fabro",
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(fs::read_to_string(&log)
        .unwrap()
        .contains("registry/override:tag"));

    let output = fixture_command(&root, &log, None, &["one", "two"], "registry/fabro");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("Usage: fabro-darwin-build-smoke [IMAGE_REF]"));
}

#[test]
fn empty_image_override_uses_the_configured_default() {
    let (root, log) = fixture("empty-image");
    let output = fixture_command(&root, &log, None, &[], "");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let configured =
        option_env!("FABRO_BUILD_SMOKE_DEFAULT_IMAGE").unwrap_or("localhost/fabro-sandbox");
    assert!(fs::read_to_string(log)
        .unwrap()
        .contains(&format!("{configured}@sha256:fixture")));
}

#[test]
fn preflight_and_build_failures_stop_before_later_steps() {
    let (root, log) = fixture("bad-machines");
    fs::write(root.join("machines"), "builder x86_64-linux /key\n").unwrap();
    let output = fixture_command(&root, &log, None, &[], "registry/fabro");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("does not include an aarch64-darwin entry"));
    assert!(!log.exists());

    let (output, _root, log) = invoke("build-failure", &[], Some("build"));
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("FAILED: Step 2: podman/Nix Darwin build failed"));
    assert_eq!(
        fs::read_to_string(log)
            .unwrap()
            .lines()
            .filter(|line| *line == "CALL")
            .count(),
        1
    );
}

#[test]
fn rejects_guest_store_path_outside_configured_store() {
    let (root, log) = fixture("bad-store-path");
    let output = Command::new(BIN)
        .env("FABRO_BUILD_SMOKE_CLIENT_KEY", root.join("client-key"))
        .env("FABRO_BUILD_SMOKE_HOST_KEY", root.join("host-key"))
        .env("FABRO_BUILD_SMOKE_MACHINES", root.join("machines"))
        .env("FABRO_BUILD_SMOKE_DIGEST", root.join("digest"))
        .env("FABRO_BUILD_SMOKE_PODMAN", root.join("podman"))
        .env("FABRO_BUILD_SMOKE_IMAGE", "registry/fabro")
        .env("FABRO_BUILD_SMOKE_STORE_ROOT", "/guest/nix/store")
        .env("FABRO_BUILD_SMOKE_TEST_LOG", &log)
        .env("FAKE_STORE_PATH", "/tmp/outside-store")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("build did not report a guest store path")
    );
    assert_eq!(
        fs::read_to_string(log)
            .unwrap()
            .lines()
            .filter(|line| *line == "CALL")
            .count(),
        1
    );
}

#[test]
fn reports_guest_path_verification_failure() {
    let (output, _root, _log) = invoke("verify-failure", &[], Some("verify"));
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("FAILED: Step 3: store path does not exist in guest"));
}
