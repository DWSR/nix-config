use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_mac-builder-deploy");
const DARWIN_REV: &str = "0123456789abcdef0123456789abcdef01234567";
const LOCK: &str = r#"{
  "nodes": {
    "root": {"inputs": {"darwin": "darwin"}},
    "darwin": {
      "locked": {
        "type": "github",
        "owner": "LnL7",
        "repo": "nix-darwin",
        "rev": "0123456789abcdef0123456789abcdef01234567"
      }
    }
  }
}"#;

struct Fixture {
    root: PathBuf,
    repo: PathBuf,
    stubs: PathBuf,
    ssh_log: PathBuf,
    remote_scripts: PathBuf,
    op_log: PathBuf,
    password_input: PathBuf,
    age_input: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "mac-builder-deploy-{name}-{}-{}",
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

fn fixture(name: &str, lock: Option<&str>) -> Fixture {
    let root = temp_dir(name);
    let repo = root.join("repo with spaces");
    let stubs = root.join("stubs");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&stubs).unwrap();
    fs::write(repo.join("flake.nix"), "{ }").unwrap();
    if let Some(lock) = lock {
        fs::write(repo.join("flake.lock"), lock).unwrap();
    }
    fs::write(repo.join("README.md"), "fixture").unwrap();

    let ssh_log = root.join("ssh.log");
    let remote_scripts = root.join("remote-scripts.log");
    let op_log = root.join("op.log");
    let password_input = root.join("password-input");
    let age_input = root.join("age-input");
    executable(
        &stubs,
        "ssh",
        r##"#!/bin/sh
{
  printf 'ssh'
  for arg in "$@"; do printf ' <%s>' "$arg"; done
  printf '\n'
} >> "$DEPLOY_SSH_LOG"
if [ "${FAKE_SSH_UNREACHABLE:-}" = yes ] && [ "$#" -eq 4 ] && [ "$4" = true ]; then
  exit 7
fi
if [ "$#" -ge 5 ] && [ "$3" = "lima-mac-builder" ] && [ "$4" = "--" ]; then
  echo 'post-destination -- reached remote command' >&2
  exit 98
fi
case "$*" in
  *"test -x /run/current-system/sw/bin/darwin-rebuild"*)
    if [ "${FAKE_CURRENT_REBUILD:-yes}" != yes ]; then cat >/dev/null; exit 1; fi
    ;;
  *"test -x /nix/var/nix/profiles/default/bin/darwin-rebuild"*)
    if [ "${FAKE_INSTALLED_REBUILD:-yes}" != yes ]; then cat >/dev/null; exit 1; fi
    ;;
esac
case "$*" in
  *" sh -s"*)
    printf '\n--- remote script ---\n' >> "$DEPLOY_REMOTE_SCRIPTS_LOG"
    cat >> "$DEPLOY_REMOTE_SCRIPTS_LOG"
    ;;
  *"/tmp/mac-builder-password"*) cat > "$DEPLOY_PASSWORD_INPUT_LOG" ;;
  *"/usr/bin/mktemp /var/lib/sops-nix/key.txt.XXXXXX"*) cat > "$DEPLOY_AGE_INPUT_LOG" ;;
  *) cat >/dev/null || true ;;
esac
"##,
    );
    executable(
        &stubs,
        "op",
        r##"#!/bin/sh
printf 'op <%s> <%s>\n' "$1" "$2" >> "$DEPLOY_OP_LOG"
case "$2" in
  *"vm password"*) printf 'fixture-vm-password\n' ;;
  *"age-key"*) printf 'fixture-age-key\n' ;;
  *) exit 4 ;;
esac
"##,
    );
    executable(
        &stubs,
        "tar",
        r##"#!/bin/sh
{
  printf 'tar'
  for arg in "$@"; do printf ' <%s>' "$arg"; done
  printf '\n'
} >> "$DEPLOY_SSH_LOG"
[ "${FAKE_TAR_FAIL:-}" != yes ] || exit 11
printf 'fake-tar-stream'
"##,
    );
    executable(
        &stubs,
        "gzip",
        r##"#!/bin/sh
printf 'gzip\n' >> "$DEPLOY_SSH_LOG"
cat
"##,
    );

    Fixture {
        root,
        repo,
        stubs,
        ssh_log,
        remote_scripts,
        op_log,
        password_input,
        age_input,
    }
}

fn run(fixture: &Fixture, args: &[&str], env: &[(&str, &str)]) -> Output {
    let path = format!(
        "{}:{}",
        fixture.stubs.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let home = fixture.root.join("home");
    let lima_home = home.join("lima-state");
    let mut command = Command::new(BIN);
    command
        .current_dir(&fixture.repo)
        .args(args)
        .env("PATH", path)
        .env("HOME", &home)
        .env("LIMA_HOME", &lima_home)
        .env("DEPLOY_SSH_LOG", &fixture.ssh_log)
        .env("DEPLOY_REMOTE_SCRIPTS_LOG", &fixture.remote_scripts)
        .env("DEPLOY_OP_LOG", &fixture.op_log)
        .env("DEPLOY_PASSWORD_INPUT_LOG", &fixture.password_input)
        .env("DEPLOY_AGE_INPUT_LOG", &fixture.age_input);
    for (key, value) in env {
        command.env(key, value);
    }
    command.output().unwrap()
}

fn deploy_args(fixture: &Fixture) -> Vec<String> {
    vec![
        "--op-bin".to_owned(),
        fixture.stubs.join("op").to_string_lossy().into_owned(),
        fixture.repo.to_string_lossy().into_owned(),
    ]
}

#[test]
fn rejects_unlocked_or_unpinned_repositories_before_guest_contact() {
    for (name, lock) in [
        ("no-lock", None),
        ("no-darwin-pin", Some(r#"{"nodes":{"root":{"inputs":{}}}}"#)),
    ] {
        let fixture = fixture(name, lock);
        let args = deploy_args(&fixture);
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        let output = run(&fixture, &args, &[]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("locked flake"));
        assert!(!fixture.ssh_log.exists());
        assert!(!fixture.op_log.exists());
    }
}

#[test]
fn unreachable_guest_fails_before_reading_secrets() {
    let fixture = fixture("unreachable", Some(LOCK));
    let args = deploy_args(&fixture);
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    let output = run(&fixture, &args, &[("FAKE_SSH_UNREACHABLE", "yes")]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("connection error"));
    let ssh_log = fs::read_to_string(&fixture.ssh_log).unwrap();
    assert_eq!(ssh_log.lines().count(), 1);
    assert!(!fixture.op_log.exists());
}

#[test]
fn streams_and_bootstraps_with_the_locked_nix_darwin_revision() {
    let fixture = fixture("deploy", Some(LOCK));
    let args = deploy_args(&fixture);
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    let output = run(
        &fixture,
        &args,
        &[
            ("FAKE_CURRENT_REBUILD", "no"),
            ("FAKE_INSTALLED_REBUILD", "no"),
            ("MAC_BUILDER_AGE_KEY_REF", "op://Test/age-key"),
            ("MAC_BUILDER_VM_PASSWORD_REF", "op://Test/vm password"),
        ],
    );
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let ssh_log = fs::read_to_string(&fixture.ssh_log).unwrap();
    let op_log = fs::read_to_string(&fixture.op_log).unwrap();
    let remote_scripts = fs::read_to_string(&fixture.remote_scripts).unwrap();
    assert!(ssh_log.contains("tar -xzf - -C '/tmp/mac-builder-deploy'"));
    assert!(ssh_log.contains("<lima-mac-builder> <tar -xzf - -C '/tmp/mac-builder-deploy'>"));
    assert!(!ssh_log.contains("<lima-mac-builder> <-->"));
    assert!(
        ssh_log.contains("umask 077 && tmp=$(/usr/bin/mktemp /var/lib/sops-nix/key.txt.XXXXXX)")
    );
    assert!(ssh_log.contains("trap \"/bin/rm -f $tmp\" 0"));
    assert!(ssh_log.contains("/bin/cat > \"$tmp\""));
    assert!(ssh_log.contains("/bin/mv -f \"$tmp\" /var/lib/sops-nix/key.txt"));
    assert!(!ssh_log.contains("chmod 600 /var/lib/sops-nix/key.txt"));
    assert!(ssh_log.contains("printf '%s\\n' '#!/bin/sh'"));
    assert_eq!(
        fs::read_to_string(&fixture.password_input).unwrap(),
        "fixture-vm-password"
    );
    assert_eq!(
        fs::read_to_string(&fixture.age_input).unwrap(),
        "fixture-age-key"
    );
    assert!(ssh_log.contains(&format!("github:LnL7/nix-darwin/{DARWIN_REV}")));
    assert!(!ssh_log.contains("nix-darwin/master"));
    assert!(ssh_log.contains("--exclude=.git"));
    assert!(ssh_log.contains("--exclude=.direnv"));
    assert!(ssh_log.contains("--exclude=result-*"));
    assert!(op_log.contains("op://Test/vm password"));
    assert!(op_log.contains("op://Test/age-key"));
    assert!(remote_scripts.contains("diskutil apfs addVolume"));
    assert!(remote_scripts.contains("mac-builder-mount-nix"));
    assert!(remote_scripts.contains("sysadminctl -addUser nix-builder"));
    assert!(!ssh_log.contains("fixture-vm-password"));
    assert!(!ssh_log.contains("fixture-age-key"));
    assert!(!remote_scripts.contains("fixture-vm-password"));
    assert!(!remote_scripts.contains("fixture-age-key"));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("fixture-vm-password"));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("fixture-age-key"));
}

#[test]
fn tar_failure_stops_before_reading_the_age_key() {
    let fixture = fixture("tar-fail", Some(LOCK));
    let args = deploy_args(&fixture);
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    let output = run(&fixture, &args, &[("FAKE_TAR_FAIL", "yes")]);
    assert!(!output.status.success());
    let op_log = fs::read_to_string(&fixture.op_log).unwrap();
    assert_eq!(op_log.lines().count(), 1);
    assert!(op_log.contains("vm password"));
    assert!(!op_log.contains("age-key"));
    assert_eq!(
        fs::read_to_string(&fixture.password_input).unwrap(),
        "fixture-vm-password"
    );
    assert!(!fixture.age_input.exists());
}

#[test]
fn rejects_missing_option_values_and_extra_repositories() {
    let fixture = fixture("bad-args", Some(LOCK));
    for args in [vec!["--op-bin"], vec!["one", "two"]] {
        let output = run(&fixture, &args, &[]);
        assert_eq!(output.status.code(), Some(2));
        assert!(!fixture.ssh_log.exists());
    }
}
