use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const HELPER: &str = env!("CARGO_BIN_EXE_secure-boot-textfile");
const GUID: &str = "8be4df61-93ca-11d2-aa0d-00e098032b8c";

struct TestDir(PathBuf);

impl TestDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "secure-boot-textfile-test-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn var(&self, name: &str, bytes: &[u8]) {
        fs::write(self.0.join(format!("{name}-{GUID}")), bytes).unwrap();
    }

    fn run(&self) -> std::process::Output {
        Command::new(HELPER)
            .args(["--efivars"])
            .arg(&self.0)
            .args(["--output"])
            .arg(self.0.join("secure-boot.prom"))
            .output()
            .unwrap()
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn assert_metrics(output: &Path, enabled: u8, setup_mode: u8) {
    let contents = fs::read_to_string(output).unwrap();
    assert!(contents.contains(&format!("node_secure_boot_enabled {enabled}\n")));
    assert!(contents.contains(&format!("node_secure_boot_setup_mode {setup_mode}\n")));
}

#[test]
fn writes_enabled_and_disabled_states_from_efi_variables() {
    let dir = TestDir::new("states");
    dir.var("SecureBoot", &[0x06, 0, 0, 0, 1]);
    dir.var("SetupMode", &[0x06, 0, 0, 0, 0]);
    let output = dir.run();
    assert!(output.status.success(), "{output:?}");
    assert_metrics(&dir.0.join("secure-boot.prom"), 1, 0);

    dir.var("SecureBoot", &[0x06, 0, 0, 0, 0]);
    dir.var("SetupMode", &[0x06, 0, 0, 0, 1]);
    let output = dir.run();
    assert!(output.status.success(), "{output:?}");
    assert_metrics(&dir.0.join("secure-boot.prom"), 0, 1);
}

#[test]
fn accepts_one_byte_payloads_and_missing_variables() {
    let dir = TestDir::new("one-byte");
    dir.var("SecureBoot", &[1]);
    dir.var("SetupMode", &[0]);
    let output = dir.run();
    assert!(output.status.success(), "{output:?}");
    assert_metrics(&dir.0.join("secure-boot.prom"), 1, 0);

    let empty = TestDir::new("missing");
    let output = empty.run();
    assert!(output.status.success(), "{output:?}");
    assert_metrics(&empty.0.join("secure-boot.prom"), 0, 0);
}

#[test]
fn malformed_efi_variable_fails_without_replacing_existing_output() {
    let dir = TestDir::new("malformed");
    dir.var("SecureBoot", &[0x06, 0, 0, 0, 2]);
    let output_path = dir.0.join("secure-boot.prom");
    fs::write(&output_path, "previous\n").unwrap();

    let output = dir.run();
    assert!(!output.status.success());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("invalid")
    );
    assert_eq!(fs::read_to_string(&output_path).unwrap(), "previous\n");
}

#[test]
fn rejects_unknown_arguments_and_uses_help_usage() {
    let output = Command::new(HELPER).arg("--bogus").output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8(output.stderr).unwrap().contains("usage:"));
}
