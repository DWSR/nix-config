use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_lima-supervisor");

struct Fixture {
    root: PathBuf,
    stubs: PathBuf,
    log: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn fixture(name: &str) -> Fixture {
    let root = std::env::temp_dir().join(format!(
        "lima-supervisor-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let stubs = root.join("stubs");
    fs::create_dir_all(&stubs).unwrap();
    let log = root.join("limactl.log");
    executable(
        &stubs,
        "limactl",
        r##"#!/bin/sh
printf '%s\n' "$*" >> "$LIMA_SUPERVISOR_LOG"
if [ "$1" = list ]; then
  [ "${LIMA_SUPERVISOR_PRESENT:-no}" = yes ]
  exit $?
fi
if [ "$2" = create ] && [ "${LIMA_SUPERVISOR_CREATE_FAIL:-no}" = yes ]; then
  exit 7
fi
"##,
    );
    Fixture { root, stubs, log }
}

fn executable(root: &Path, name: &str, body: &str) {
    let path = root.join(name);
    fs::write(&path, body).unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

fn run(fixture: &Fixture, present: bool, create_fail: bool) -> Output {
    Command::new(BIN)
        .args(["fabro", "/nix/store/rendered-lima.yaml"])
        .env("PATH", format!("{}:/usr/bin:/bin", fixture.stubs.display()))
        .env("LIMA_SUPERVISOR_LOG", &fixture.log)
        .env(
            "LIMA_SUPERVISOR_PRESENT",
            if present { "yes" } else { "no" },
        )
        .env(
            "LIMA_SUPERVISOR_CREATE_FAIL",
            if create_fail { "yes" } else { "no" },
        )
        .output()
        .unwrap()
}

#[test]
fn starts_existing_instance_without_creating_it() {
    let fixture = fixture("existing");
    let output = run(&fixture, true, false);
    assert!(output.status.success());
    let calls = fs::read_to_string(&fixture.log).unwrap();
    assert_eq!(
        calls.lines().collect::<Vec<_>>(),
        ["list --json fabro", "--tty=false start --foreground fabro"]
    );
}

#[test]
fn creates_missing_instance_from_rendered_config_before_starting() {
    let fixture = fixture("missing");
    let output = run(&fixture, false, false);
    assert!(output.status.success());
    let calls = fs::read_to_string(&fixture.log).unwrap();
    assert_eq!(
        calls.lines().collect::<Vec<_>>(),
        [
            "list --json fabro",
            "--tty=false create --name=fabro /nix/store/rendered-lima.yaml",
            "--tty=false start --foreground fabro",
        ]
    );
}

#[test]
fn create_failure_stops_before_start() {
    let fixture = fixture("create-failure");
    let output = run(&fixture, false, true);
    assert_eq!(output.status.code(), Some(7));
    let calls = fs::read_to_string(&fixture.log).unwrap();
    assert_eq!(
        calls.lines().collect::<Vec<_>>(),
        [
            "list --json fabro",
            "--tty=false create --name=fabro /nix/store/rendered-lima.yaml",
        ]
    );
}
