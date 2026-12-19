use std::process::{Command, Stdio};

#[test]
fn entry_points_fail_without_runtime_setup() {
    for binary in [
        env!("CARGO_BIN_EXE_sandbox-podman"),
        env!("CARGO_BIN_EXE_sandbox-helper"),
    ] {
        let output = Command::new(binary)
            .env_clear()
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(
            output.status.code().is_some_and(|code| code != 0),
            "{binary}: {}",
            output.status
        );
        assert!(output.stdout.is_empty(), "{binary} wrote to stdout");
        assert!(!output.stderr.is_empty(), "{binary} gave no diagnostic");
    }
}
