use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_linux-builder-live-validate");

fn temp_dir(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "linux-builder-live-validate-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn run(args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(BIN)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut index = 0;
    while index < bytes.len() {
        let a = bytes[index] as u32;
        let b = if index + 1 < bytes.len() {
            bytes[index + 1] as u32
        } else {
            0
        };
        let c = if index + 2 < bytes.len() {
            bytes[index + 2] as u32
        } else {
            0
        };
        let triple = (a << 16) | (b << 8) | c;
        out.push(ALPHABET[((triple >> 18) & 0x3f) as usize] as char);
        out.push(ALPHABET[((triple >> 12) & 0x3f) as usize] as char);
        if index + 1 < bytes.len() {
            out.push(ALPHABET[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if index + 2 < bytes.len() {
            out.push(ALPHABET[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        index += 3;
    }
    out
}

fn ssh_key_blob() -> String {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&11u32.to_be_bytes());
    bytes.extend_from_slice(b"ssh-ed25519");
    bytes.extend_from_slice(&32u32.to_be_bytes());
    bytes.extend_from_slice(&[7u8; 32]);
    base64_encode(&bytes)
}

#[test]
fn validates_host_key_pins() {
    let root = temp_dir("pin");
    let blob = ssh_key_blob();
    let pin = root.join("pin.pub");
    fs::write(&pin, format!("ssh-ed25519 {blob} test@example\n")).unwrap();
    let output = run(&["--check-host-key-pin", pin.to_str().unwrap()], "");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("host-key pin: ssh-ed25519 SHA256:"));
    let fingerprint = stdout.split_whitespace().last().unwrap().trim_start_matches("SHA256:");
    assert_eq!(fingerprint.len(), 64);

    let bad_type = root.join("bad-type.pub");
    fs::write(&bad_type, format!("ssh-rsa {blob} test@example\n")).unwrap();
    let output = run(&["--check-host-key-pin", bad_type.to_str().unwrap()], "");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("host-key pin must be an ssh-ed25519 public key"));

    let bad_blob = root.join("bad-blob.pub");
    fs::write(&bad_blob, "ssh-ed25519 AAAA test@example\n").unwrap();
    let output = run(&["--check-host-key-pin", bad_blob.to_str().unwrap()], "");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("host-key pin is not a valid Ed25519 public key blob"));
}

#[test]
fn validates_machine_records_and_profiles() {
    let root = temp_dir("machines");
    let blob = ssh_key_blob();
    let host_key_field = base64_encode(format!("ssh-ed25519 {blob} test@example\n").as_bytes());
    let valid = root.join("machines");
    fs::write(
        &valid,
        format!(
            "ssh-ng://nix-builder@mac-builder.tuxedo-musical.ts.net aarch64-darwin /run/secrets/build-client-key 4 2 - - {host_key_field}\nssh-ng://builder@linux-builder.tuxedo-musical.ts.net aarch64-linux /run/secrets/linux-builder-client-key 4 1 - - {host_key_field}\n"
        ),
    )
    .unwrap();
    let output = run(&["--check-machine-record", valid.to_str().unwrap()], "");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("machine records (fabro profile)"));

    let output = run(
        &[
            "--check-machine-record",
            valid.to_str().unwrap(),
            "--profile",
            "personal",
        ],
        "",
    );
    assert!(!output.status.success());

    let bad = root.join("bad-machines");
    fs::write(
        &bad,
        format!(
            "ssh-ng://nix-builder@mac-builder.tuxedo-musical.ts.net aarch64-darwin /run/secrets/build-client-key 4 2 - - {host_key_field}\nssh-ng://builder@linux-builder.tuxedo-musical.ts.net x86_64-linux /run/secrets/linux-builder-client-key 4 1 - - {host_key_field}\n"
        ),
    )
    .unwrap();
    let output = run(&["--check-machine-record", bad.to_str().unwrap()], "");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("must advertise only aarch64-linux"));
}

#[test]
fn classifies_platform_and_no_fallback_diagnostics() {
    let output = run(
        &["--classify-unsupported-platform", "aarch64-linux"],
        "error: platform mismatch: x86_64-linux cannot be built on aarch64-linux\n",
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout)
        .contains("unsupported-platform rejection: x86_64-linux rejected on aarch64-linux"));

    let output = run(
        &["--classify-unsupported-platform", "aarch64-linux"],
        "error: unrelated failure\n",
    );
    assert!(!output.status.success());

    let output = run(
        &[
            "--classify-no-fallback",
            "linux-builder.tuxedo-musical.ts.net",
        ],
        "error: failed to start ssh connection to linux-builder; max-jobs = 0\n",
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout)
        .contains("no-local-fallback rejection: linux-builder.tuxedo-musical.ts.net"));

    let output = run(
        &[
            "--classify-no-fallback",
            "linux-builder.tuxedo-musical.ts.net",
        ],
        "error: failed to start ssh connection to linux-builder\n",
    );
    assert!(!output.status.success());
}

#[test]
fn gates_live_mode_and_validates_arguments() {
    let output = run(&[], "");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("live validation changes live state; pass --confirm-live-state-changes"));

    let output = run(&["--confirm-live-state-changes"], "");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("live validation requires an interactive TTY"));

    let output = run(&["--help"], "");
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("Usage: linux-builder-live-validate"));

    let output = run(&["--profile"], "");
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--profile requires a value"));

    let output = run(&["--bogus"], "");
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown argument: --bogus"));
}
