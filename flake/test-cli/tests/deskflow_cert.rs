mod support;

use regex::Regex;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};
use support::write_executable;

const BIN: &str = env!("CARGO_BIN_EXE_nix-config");
static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_root(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "nix-config-deskflow-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn write_fakes(bin: &Path) {
    fs::create_dir_all(bin).unwrap();
    write_executable(
        &bin.join("openssl"),
        r#"#!/usr/bin/env bash
set -euo pipefail
if [ "${1:-}" = "req" ]; then
  key=""
  cert=""
  shift
  while [ $# -gt 0 ]; do
    case "$1" in
      -keyout) key="$2"; shift 2 ;;
      -out) cert="$2"; shift 2 ;;
      *) shift ;;
    esac
  done
  n=1
  if [ -n "${FAKE_OPENSSL_COUNTER:-}" ]; then
    n=$(cat "$FAKE_OPENSSL_COUNTER" 2>/dev/null || echo 0)
    n=$((n + 1))
    printf '%s' "$n" > "$FAKE_OPENSSL_COUNTER"
  fi
  printf 'KEY-%s-%064d\n' "$n" 0 > "$key"
  printf 'CERT-%s-%064d\n' "$n" 0 > "$cert"
  exit 0
fi
if [ "${1:-}" = "x509" ]; then
  cert=""
  shift
  while [ $# -gt 0 ]; do
    case "$1" in
      -in) cert="$2"; shift 2 ;;
      *) shift ;;
    esac
  done
  hex=$(od -An -tx1 -N32 "$cert" | tr -d ' \n')
  up=$(printf '%s' "$hex" | tr 'a-f' 'A-F')
  fp=""
  i=0
  while [ "$i" -lt "${#up}" ]; do
    if [ "$i" -gt 0 ]; then fp="$fp:"; fi
    fp="$fp${up:$i:2}"
    i=$((i + 2))
  done
  printf 'sha256 Fingerprint=%s\n' "$fp"
  exit 0
fi
exit 2
"#,
    );
    write_executable(
        &bin.join("sops"),
        r#"#!/usr/bin/env bash
set -euo pipefail
if [ "${FAKE_SOPS_FAIL:-0}" = "1" ]; then
  echo 'sops failure' >&2
  exit 1
fi
target="${@: -1}"
printf 'data: ENCRYPTED %s\n' "$(tr -d '\n' < "$target" | cut -c1-30)"
"#,
    );
}

fn setup_repo(name: &str, sops_text: Option<&str>) -> (PathBuf, PathBuf, PathBuf) {
    let root = temp_root(name);
    let repo = root.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let bin = root.join("bin");
    write_fakes(&bin);
    let tmp = root.join("tmp");
    fs::create_dir_all(&tmp).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    git(&repo, &["config", "user.name", "Test"]);
    if let Some(text) = sops_text {
        fs::write(repo.join(".sops.yaml"), text).unwrap();
        git(&repo, &["add", ".sops.yaml"]);
        git(&repo, &["commit", "-q", "-m", "initial"]);
    }
    (root, repo, bin)
}

fn run_cert(repo: &Path, bin: &Path, tmp: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let old_path = std::env::var("PATH").unwrap_or_default();
    let mut command = Command::new(BIN);
    command
        .args(["deskflow-generate-cert"])
        .args(args)
        .current_dir(repo)
        .env("PATH", format!("{}:{old_path}", bin.display()))
        .env("TMPDIR", tmp)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("FAKE_OPENSSL_COUNTER", repo.join("openssl-counter"));
    for (key, value) in envs {
        command.env(key, value);
    }
    command.output().unwrap()
}

fn fingerprint(stdout: &str) -> String {
    let re = Regex::new(r"[0-9a-f]{64}").unwrap();
    re.find(stdout)
        .map(|match_| match_.as_str().to_string())
        .unwrap_or_else(|| panic!("no fingerprint in stdout: {stdout}"))
}

const SOPS: &str = "keys:\n  - &host_personal age1personal\ncreation_rules:\n  - path_regex: secrets/other\\.yaml$\n    key_groups:\n      - age:\n          - *host_personal\n";

#[test]
fn refuses_to_clobber_and_rotates_with_force() {
    let (root, repo, bin) = setup_repo("rotate", Some(SOPS));
    let tmp = root.join("tmp");
    let output = run_cert(&repo, &bin, &tmp, &["personal"], &[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let first = fingerprint(&stdout);
    assert!(stdout.contains("home.deskflow.tls.trustedFingerprints = [ \""));
    let sops = fs::read_to_string(repo.join(".sops.yaml")).unwrap();
    assert!(sops.contains("path_regex: secrets/deskflow-cert\\.personal\\.yaml$"));
    assert!(sops.contains("- *host_personal"));
    let secret_path = repo.join("secrets/deskflow-cert.personal.yaml");
    let first_secret = fs::read_to_string(&secret_path).unwrap();
    assert!(first_secret.starts_with("data: ENCRYPTED"));
    assert_eq!(
        fs::metadata(&secret_path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        git(&repo, &["log", "-1", "--pretty=%s"]),
        "chore(deskflow): add sops-encrypted 4096-bit TLS cert (personal)"
    );
    let files = git(&repo, &["show", "--name-only", "--pretty=format:", "HEAD"]);
    assert!(files.contains("secrets/deskflow-cert.personal.yaml"));
    assert!(files.contains(".sops.yaml"));

    let output = run_cert(&repo, &bin, &tmp, &["personal"], &[]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("already exists. Re-run with --force to ROTATE"));
    assert_eq!(fs::read_to_string(&secret_path).unwrap(), first_secret);

    let output = run_cert(&repo, &bin, &tmp, &["personal", "--force"], &[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let second = fingerprint(&String::from_utf8_lossy(&output.stdout));
    assert_ne!(first, second);
    assert_ne!(fs::read_to_string(&secret_path).unwrap(), first_secret);
    assert_eq!(git(&repo, &["rev-list", "--count", "HEAD"]), "3");
    let sops = fs::read_to_string(repo.join(".sops.yaml")).unwrap();
    assert_eq!(sops.matches("deskflow-cert\\.personal\\.yaml").count(), 1);
    assert_eq!(fs::read_dir(&tmp).unwrap().count(), 0);
}

#[test]
fn failed_rotation_restores_the_existing_secret_and_cleans_up() {
    let (root, repo, bin) = setup_repo("restore", Some(SOPS));
    let tmp = root.join("tmp");
    let secret_path = repo.join("secrets/deskflow-cert.personal.yaml");
    fs::create_dir_all(secret_path.parent().unwrap()).unwrap();
    fs::write(&secret_path, "data: OLD\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "old secret"]);

    let output = run_cert(
        &repo,
        &bin,
        &tmp,
        &["personal", "--force"],
        &[("FAKE_SOPS_FAIL", "1")],
    );
    assert!(!output.status.success());
    assert_eq!(fs::read_to_string(&secret_path).unwrap(), "data: OLD\n");
    assert_eq!(git(&repo, &["rev-list", "--count", "HEAD"]), "2");
    assert_eq!(fs::read_dir(&tmp).unwrap().count(), 0);
}

#[test]
fn validates_arguments_work_tree_anchor_and_sops_config() {
    let (root, repo, bin) = setup_repo("errors", Some(SOPS));
    let tmp = root.join("tmp");

    let output = run_cert(&repo, &bin, &tmp, &[], &[]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("missing required <host-role> argument")
    );

    let output = run_cert(&repo, &bin, &tmp, &["--help"], &[]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("usage:"));

    let output = run_cert(&repo, &bin, &tmp, &["--bogus"], &[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown flag: --bogus"));

    let output = run_cert(&repo, &bin, &tmp, &["other"], &[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("no '&host_other' age anchor in .sops.yaml"));

    let outside = root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    let output = run_cert(&outside, &bin, &tmp, &["personal"], &[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("not inside a git work tree"));

    let (root2, repo2, bin2) = setup_repo("no-sops", None);
    let output = run_cert(&repo2, &bin2, &root2.join("tmp"), &["personal"], &[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains(".sops.yaml not found at repo root"));
}
