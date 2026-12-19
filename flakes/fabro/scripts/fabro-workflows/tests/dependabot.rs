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
