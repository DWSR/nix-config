use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_fabro-darwin-machines");
const LINUX_HOST_KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHMkACtbq8b+1rCy//ChomzEzq/+O9SwKGXPCGPvyPR5 fixture\n";

struct Fixture {
    root: PathBuf,
    output: PathBuf,
    client_key: PathBuf,
    host_key: PathBuf,
    linux_host_key: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn fixture(name: &str) -> Fixture {
    let root = std::env::temp_dir().join(format!(
        "fabro-darwin-machines-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&root).unwrap();
    let output = root.join("machines");
    let client_key = root.join("client.key");
    let host_key = root.join("host.pub");
    let linux_host_key = root.join("linux-host.pub");
    fs::write(&client_key, b"client private key fixture").unwrap();
    fs::write(&host_key, b"darwin host public key fixture\n").unwrap();
    fs::write(&linux_host_key, LINUX_HOST_KEY).unwrap();
    Fixture {
        root,
        output,
        client_key,
        host_key,
        linux_host_key,
    }
}

fn run(fixture: &Fixture, linux_host_name: &str) -> Output {
    Command::new(BIN)
        .args([
            "--expected-linux-host-name",
            "linux-builder.tuxedo-musical.ts.net",
        ])
        .args(["--output", fixture.output.to_str().unwrap()])
        .args(["--host-name", "mac-builder.example"])
        .args(["--ssh-user", "operator"])
        .args(["--system", "aarch64-darwin"])
        .args(["--max-jobs", "8"])
        .args(["--speed-factor", "4"])
        .arg("--client-key")
        .arg(&fixture.client_key)
        .arg("--host-key")
        .arg(&fixture.host_key)
        .arg("--linux-host-name")
        .arg(linux_host_name)
        .args(["--linux-system", "aarch64-linux"])
        .args(["--linux-max-jobs", "4"])
        .args(["--linux-client-key", "/run/secrets/builder-client-key"])
        .arg("--linux-host-key")
        .arg(&fixture.linux_host_key)
        .output()
        .unwrap()
}

#[test]
fn writes_two_builder_entries_atomically_with_private_permissions() {
    let fixture = fixture("valid");
    let output = run(&fixture, "linux-builder.tuxedo-musical.ts.net");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let contents = fs::read_to_string(&fixture.output).unwrap();
    assert!(contents.starts_with(&format!(
        "ssh-ng://operator@mac-builder.example aarch64-darwin {} 8 4 - - ",
        fixture.client_key.display()
    )));
    assert!(contents.contains("\nssh-ng://builder@linux-builder.tuxedo-musical.ts.net aarch64-linux /run/secrets/builder-client-key 4 1 - - "));
    assert!(contents.ends_with('\n'));
    assert_eq!(
        fs::metadata(&fixture.output).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn invalid_linux_host_key_preserves_existing_output() {
    let fixture = fixture("invalid-key");
    fs::write(&fixture.output, b"existing machine config\n").unwrap();
    fs::write(&fixture.linux_host_key, b"ssh-rsa invalid\n").unwrap();
    let output = run(&fixture, "linux-builder.tuxedo-musical.ts.net");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("invalid pinned Linux Ed25519"));
    assert_eq!(
        fs::read_to_string(&fixture.output).unwrap(),
        "existing machine config\n"
    );
}

#[test]
fn rejects_attempts_to_override_the_wrapper_pinned_host_name() {
    let output = Command::new(BIN)
        .args([
            "--expected-linux-host-name",
            "linux-builder.tuxedo-musical.ts.net",
            "--expected-linux-host-name",
            "unexpected.example",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("may only be set once"));
}

#[test]
fn rejects_unexpected_linux_host_name_before_writing() {
    let fixture = fixture("host-name");
    let output = run(&fixture, "unexpected.example");
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--linux-host-name must be"));
    assert!(!fixture.output.exists());
}
