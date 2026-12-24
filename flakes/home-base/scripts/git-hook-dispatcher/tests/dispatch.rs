use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "git-hook-dispatcher-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn hook(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn repo(path: &Path) {
    fs::create_dir_all(path).unwrap();
    let status = Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(path)
        .status()
        .unwrap();
    assert!(status.success());
}

fn dispatch(hooks_dir: &Path, repo_dir: &Path, args: &[&str], log: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_git-hook-dispatcher"))
        .arg(hooks_dir)
        .arg("pre-commit")
        .args(args)
        .current_dir(repo_dir)
        .env("HOOK_LOG", log)
        .output()
        .unwrap()
}

#[test]
fn runs_global_hooks_in_name_order_then_local_hook_with_the_same_args() {
    let temp = TempDir::new();
    let hooks_dir = temp.0.join("global hooks");
    let global_dir = hooks_dir.join("pre-commit.d");
    let repo_dir = temp.0.join("repo");
    let log = temp.0.join("hooks.log");
    fs::create_dir_all(&global_dir).unwrap();
    repo(&repo_dir);

    hook(
        &global_dir.join("02-second"),
        "printf 'second:%s\\n' \"$1\" >> \"$HOOK_LOG\"",
    );
    hook(
        &global_dir.join("01-first"),
        "printf 'first:%s\\n' \"$1\" >> \"$HOOK_LOG\"",
    );
    hook(
        &repo_dir.join(".git/hooks/pre-commit"),
        "printf 'local:%s\\n' \"$1\" >> \"$HOOK_LOG\"",
    );

    let output = dispatch(&hooks_dir, &repo_dir, &["sample"], &log);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        fs::read_to_string(log).unwrap(),
        "first:sample\nsecond:sample\nlocal:sample\n"
    );
}

#[test]
fn stops_after_the_first_failed_global_hook_and_preserves_its_exit_code() {
    let temp = TempDir::new();
    let hooks_dir = temp.0.join("hooks");
    let global_dir = hooks_dir.join("pre-commit.d");
    let repo_dir = temp.0.join("repo");
    let log = temp.0.join("hooks.log");
    fs::create_dir_all(&global_dir).unwrap();
    repo(&repo_dir);

    hook(
        &global_dir.join("01-fails"),
        "printf 'failed\\n' >> \"$HOOK_LOG\"\nexit 23",
    );
    hook(
        &global_dir.join("02-skipped"),
        "printf 'skipped\\n' >> \"$HOOK_LOG\"",
    );
    hook(
        &repo_dir.join(".git/hooks/pre-commit"),
        "printf 'local\\n' >> \"$HOOK_LOG\"",
    );

    let output = dispatch(&hooks_dir, &repo_dir, &[], &log);
    assert_eq!(output.status.code(), Some(23));
    assert!(String::from_utf8_lossy(&output.stderr).contains("hook failed: 01-fails"));
    assert_eq!(fs::read_to_string(log).unwrap(), "failed\n");
}
