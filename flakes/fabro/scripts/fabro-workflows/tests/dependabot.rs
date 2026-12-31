use fabro_workflows::dependabot::failure_message;
use std::io::Write;
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_fabro-workflows");

#[test]
fn failure_message_matches_the_contract() {
    let message = failure_message("test (verify tests)", "pytest failed");
    assert!(message.contains("test (verify tests)"));
    assert!(message.contains("pytest failed"));
    assert!(!message.contains('\n'));

    let message = failure_message("prepare (validate PR and rebase)", "");
    assert!(message.contains("prepare (validate PR and rebase) failed"));
    assert!(message.contains(".git/dependabot-state.json"));

    assert_eq!(
        failure_message("", "the sandbox is unavailable"),
        "the sandbox is unavailable"
    );
    assert!(failure_message("", "").contains("sandbox setup"));
    let message = failure_message(" fix \n (fix failures) ", " two\nlines ");
    assert!(!message.contains('\n'));
    assert!(message.contains("fix (fix failures)"));
    assert!(message.contains("two lines"));
}

#[test]
fn fail_command_exits_one_with_stage_and_detail() {
    let mut child = Command::new(BIN)
        .args(["dependabot", "fail", "test (verify tests)"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"pytest failed")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("dependabot:"));
    assert!(stderr.contains("test (verify tests)"));
    assert!(stderr.contains("pytest failed"));
}

#[test]
fn refresh_hashes_delegates_to_nix_config_with_the_rebased_base() {
    let base = std::env::temp_dir().join(format!(
        "fabro-dependabot-refresh-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let scripts = base.join(".git/dependabot-scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(
        base.join(".git/dependabot-state.json"),
        "{\"trunk\":\"main\",\"branch\":\"dependabot/test\"}",
    )
    .unwrap();
    let log = base.join("nix-config-args.log");
    let nix_config = scripts.join("nix-config");
    std::fs::write(
        &nix_config,
        format!(
            "#!/usr/bin/env bash\nset -euo pipefail\nprintf '%s\\n' \"$*\" > \"{}\"\nexit 0\n",
            log.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&nix_config, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = Command::new(BIN)
        .args(["dependabot", "refresh-hashes"])
        .current_dir(&base)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("\"hashes_refreshed\":\"true\""));
    let logged = std::fs::read_to_string(&log).unwrap();
    assert!(logged.contains("update-lockfile-hashes"));
    assert!(logged.contains("--base origin/main --head HEAD"));
    assert!(logged.contains("--system aarch64-linux"));
    let _ = std::fs::remove_dir_all(&base);
}
