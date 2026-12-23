use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_lima-deploy");

struct Fixture {
    root: PathBuf,
    repo: PathBuf,
    lima_home: PathBuf,
    stubs: PathBuf,
    ssh_log: PathBuf,
    tar_log: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn fixture(name: &str) -> Fixture {
    let root = std::env::temp_dir().join(format!(
        "lima-deploy-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let repo = root.join("repo with spaces");
    let lima_home = root.join("lima home");
    let stubs = root.join("stubs");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&lima_home.join("fabro")).unwrap();
    fs::create_dir_all(&stubs).unwrap();
    fs::write(repo.join("flake.nix"), "{ }").unwrap();
    fs::write(repo.join("flake.lock"), "{ }").unwrap();
    fs::write(lima_home.join("fabro/ssh.config"), "Host lima-fabro\n").unwrap();
    let ssh_log = root.join("ssh.log");
    let tar_log = root.join("tar.log");
    executable(
        &stubs,
        "ssh",
        r##"#!/bin/sh
printf '%s\n' "$*" >> "$DEPLOY_SSH_LOG"
case "$*" in
  *"tar -xzf - -C "*) while IFS= read -r _; do :; done ;;
esac
"##,
    );
    executable(
        &stubs,
        "tar",
        r##"#!/bin/sh
printf '%s\n' "$*" >> "$DEPLOY_TAR_LOG"
printf 'tree\n'
"##,
    );
    executable(
        &stubs,
        "gzip",
        r##"#!/bin/sh
while IFS= read -r _; do :; done
printf 'archive\n'
"##,
    );
    Fixture {
        root,
        repo,
        lima_home,
        stubs,
        ssh_log,
        tar_log,
    }
}

fn executable(root: &Path, name: &str, body: &str) {
    let path = root.join(name);
    fs::write(&path, body).unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

fn run(fixture: &Fixture, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .env("LIMA_HOME", &fixture.lima_home)
        .env("DEPLOY_SSH_LOG", &fixture.ssh_log)
        .env("DEPLOY_TAR_LOG", &fixture.tar_log)
        .env("PATH", format!("{}:/usr/bin:/bin", fixture.stubs.display()))
        .output()
        .unwrap()
}

#[test]
fn streams_locked_flake_and_switches_guest() {
    let fixture = fixture("lima-vm");
    let output = run(
        &fixture,
        &[
            "lima-vm-deploy",
            "fabro",
            "fabro-vm",
            "/tmp/lima-vm-deploy",
            fixture.repo.to_str().unwrap(),
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout)
        .contains("lima-vm-deploy: switched guest to 'fabro-vm'"));

    let ssh_calls = fs::read_to_string(&fixture.ssh_log).unwrap();
    let calls = ssh_calls.lines().collect::<Vec<_>>();
    assert_eq!(calls.len(), 3);
    assert!(calls[0].contains("lima-fabro rm -rf '/tmp/lima-vm-deploy'"));
    assert!(calls[1].contains("lima-fabro tar -xzf - -C '/tmp/lima-vm-deploy'"));
    assert!(calls[2].contains("nixos-rebuild switch --sudo --flake '/tmp/lima-vm-deploy#fabro-vm'"));

    let tar_args = fs::read_to_string(&fixture.tar_log).unwrap();
    for exclude in [
        "--exclude=.git",
        "--exclude=.direnv",
        "--exclude=result-*",
        "--exclude=*.mp4*",
    ] {
        assert!(
            tar_args.contains(exclude),
            "missing {exclude} in {tar_args}"
        );
    }
    assert!(tar_args.contains(&fixture.repo.display().to_string()));
}

#[test]
fn linux_builder_preserves_no_update_lock_file_switch_flag() {
    let fixture = fixture("linux-builder");
    fs::create_dir_all(fixture.lima_home.join("linux-builder")).unwrap();
    fs::write(
        fixture.lima_home.join("linux-builder/ssh.config"),
        "Host lima-linux-builder\n",
    )
    .unwrap();
    let output = run(
        &fixture,
        &[
            "linux-builder-deploy",
            "linux-builder",
            "linux-builder",
            "/tmp/linux-builder-deploy",
            "--no-update-lock-file",
            fixture.repo.to_str().unwrap(),
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let calls = fs::read_to_string(&fixture.ssh_log).unwrap();
    assert!(calls.contains("nixos-rebuild switch --sudo --no-update-lock-file --flake '/tmp/linux-builder-deploy#linux-builder'"));
}

#[test]
fn rejects_unexpected_scratch_path_before_running_ssh() {
    let fixture = fixture("unsafe-scratch");
    let output = run(
        &fixture,
        &[
            "lima-vm-deploy",
            "fabro",
            "fabro-vm",
            "/tmp/../../",
            fixture.repo.to_str().unwrap(),
        ],
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("invalid scratch path"));
    assert!(!fixture.ssh_log.exists());
}

#[test]
fn rejects_unlocked_repo_before_running_ssh() {
    let fixture = fixture("unlocked");
    fs::remove_file(fixture.repo.join("flake.lock")).unwrap();
    let output = run(
        &fixture,
        &[
            "lima-vm-deploy",
            "fabro",
            "fabro-vm",
            "/tmp/lima-vm-deploy",
            fixture.repo.to_str().unwrap(),
        ],
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("is not a locked flake"));
    assert!(!fixture.ssh_log.exists());
}
