use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_agentmemory-tools");

struct Fixture {
    root: PathBuf,
    stubs: PathBuf,
    runtime: PathBuf,
    lsof_marker: PathBuf,
    kill_log: PathBuf,
    runtime_log: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn fixture(name: &str) -> Fixture {
    let root = std::env::temp_dir().join(format!(
        "agentmemory-launch-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let stubs = root.join("stubs");
    fs::create_dir_all(&stubs).unwrap();
    let lsof_marker = root.join("lsof-first-call");
    let kill_log = root.join("kill.log");
    let runtime = root.join("runtime with spaces");
    let runtime_log = root.join("runtime.log");
    executable(
        &stubs,
        "lsof",
        r##"#!/bin/sh
if [ ! -e "$LSOF_MARKER" ]; then
  : > "$LSOF_MARKER"
  printf '4242\n'
fi
"##,
    );
    executable(
        &stubs,
        "kill",
        r##"#!/bin/sh
printf '%s\n' "$1" >> "$AGENTMEMORY_KILL_LOG"
"##,
    );
    executable(
        &stubs,
        "security",
        r##"#!/bin/sh
[ "${AGENTMEMORY_FAKE_SECRET_MISSING:-no}" != yes ] || exit 7
printf 'fixture-agentmemory-secret\n'
"##,
    );
    executable(
        &root,
        "runtime with spaces",
        r##"#!/bin/sh
printf 'secret=%s\n' "$AGENTMEMORY_SECRET" > "$AGENTMEMORY_RUNTIME_LOG"
for arg in "$@"; do printf 'arg=%s\n' "$arg" >> "$AGENTMEMORY_RUNTIME_LOG"; done
"##,
    );
    Fixture {
        root,
        stubs,
        runtime,
        lsof_marker,
        kill_log,
        runtime_log,
    }
}

fn executable(root: &Path, name: &str, body: &str) {
    let path = root.join(name);
    fs::write(&path, body).unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

fn run(fixture: &Fixture, secret_missing: bool) -> Output {
    Command::new(BIN)
        .args([
            "launch",
            fixture.runtime.to_str().unwrap(),
            "49134",
            "/tmp/login.keychain-db",
            "agentmemory-bearer",
            "--health",
            "fixture",
        ])
        .env(
            "PATH",
            format!(
                "{}:{}",
                fixture.stubs.display(),
                std::env::var("PATH").unwrap_or_default()
            ),
        )
        .env("AGENTMEMORY_LAUNCH_LSOF_BIN", fixture.stubs.join("lsof"))
        .env("AGENTMEMORY_LAUNCH_KILL_BIN", fixture.stubs.join("kill"))
        .env("AGENTMEMORY_SECURITY_BIN", fixture.stubs.join("security"))
        .env(
            "AGENTMEMORY_FAKE_SECRET_MISSING",
            if secret_missing { "yes" } else { "no" },
        )
        .env("LSOF_MARKER", &fixture.lsof_marker)
        .env("AGENTMEMORY_KILL_LOG", &fixture.kill_log)
        .env("AGENTMEMORY_RUNTIME_LOG", &fixture.runtime_log)
        .output()
        .unwrap()
}

#[test]
fn clears_stale_engine_listener_and_execs_runtime_with_keychain_secret() {
    let fixture = fixture("ready");
    let output = run(&fixture, false);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read_to_string(&fixture.kill_log).unwrap(), "4242\n");
    assert_eq!(
        fs::read_to_string(&fixture.runtime_log).unwrap(),
        "secret=fixture-agentmemory-secret\narg=--health\narg=fixture\n"
    );
}

#[test]
fn missing_keychain_secret_does_not_start_runtime() {
    let fixture = fixture("missing-secret");
    let output = run(&fixture, true);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("daemon not started"));
    assert!(!fixture.runtime_log.exists());
}
