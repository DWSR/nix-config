use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use sha2::{Digest, Sha256};

const BIN: &str = env!("CARGO_BIN_EXE_sysupdate-rsync-ingress");
const TARGET: &str = "hephaestus";
const VERSION: &str = "26.11.20261204.a9fa3df";
const DATA_UUID: &str = "b89af7d6-d21f-5872-448a-f32a8c029b5f";
const HASH_UUID: &str = "bf39d530-a8f4-8b1d-8bd3-ee4be99be5d8";
const ROOT_BYTES: &[u8] = b"root artifact actual bytes";
const VERITY_BYTES: &[u8] = b"verity tree actual bytes";
const UKI_BYTES: &[u8] = b"uki actual bytes";

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "sysupdate-rsync-ingress-cli-{label}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run sysupdate-rsync-ingress")
}

fn hex_digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn artifact_names() -> [String; 3] {
    [
        format!("nixos_{VERSION}_{DATA_UUID}.root.zst"),
        format!("nixos_{VERSION}_{HASH_UUID}.verity.zst"),
        format!("nixos_{VERSION}.efi.zst"),
    ]
}

fn write_release(dir: &TestDir) -> (PathBuf, PathBuf, PathBuf) {
    let [root_name, verity_name, uki_name] = artifact_names();
    let root = dir.join(&root_name);
    let verity = dir.join(&verity_name);
    let uki = dir.join(&uki_name);
    fs::write(&root, ROOT_BYTES).unwrap();
    fs::write(&verity, VERITY_BYTES).unwrap();
    fs::write(&uki, UKI_BYTES).unwrap();
    (root, verity, uki)
}

fn generate_signer(dir: &TestDir, name: &str) -> (PathBuf, PathBuf) {
    let key = dir.join(&format!("{name}.key"));
    let cert = dir.join(&format!("{name}.cert"));
    let output = Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:prime256v1",
            "-nodes",
            "-keyout",
            key.to_str().unwrap(),
            "-out",
            cert.to_str().unwrap(),
            "-subj",
            &format!("/CN={name}"),
            "-days",
            "365",
        ])
        .output()
        .expect("run openssl req");
    assert!(
        output.status.success(),
        "openssl req failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    (cert, key)
}

fn expected_manifest_wire() -> String {
    let [root_name, verity_name, uki_name] = artifact_names();
    format!(
        "format 1\ntarget {TARGET}\nversion {VERSION}\n{} {} {root_name}\n{} {} {verity_name}\n{} {} {uki_name}\n",
        ROOT_BYTES.len(),
        hex_digest(ROOT_BYTES),
        VERITY_BYTES.len(),
        hex_digest(VERITY_BYTES),
        UKI_BYTES.len(),
        hex_digest(UKI_BYTES),
    )
}

#[test]
fn signs_and_verifies_release_envelope_without_private_key() {
    let dir = TestDir::new("roundtrip");
    let (cert, key) = generate_signer(&dir, "release-signer");
    let (root, verity, uki) = write_release(&dir);
    let envelope_path = dir.join("release.der");

    let sign = run(&[
        "sign",
        "--target",
        TARGET,
        "--version",
        VERSION,
        "--root",
        root.to_str().unwrap(),
        "--verity",
        verity.to_str().unwrap(),
        "--uki",
        uki.to_str().unwrap(),
        "--cert",
        cert.to_str().unwrap(),
        "--key",
        key.to_str().unwrap(),
        "--out",
        envelope_path.to_str().unwrap(),
    ]);
    assert!(
        sign.status.success(),
        "sign failed: {}",
        String::from_utf8_lossy(&sign.stderr)
    );
    let envelope = fs::read(&envelope_path).unwrap();
    assert!(envelope.len() <= 5000);
    assert_eq!(
        String::from_utf8_lossy(&sign.stdout).trim(),
        hex_digest(&envelope)
    );

    fs::remove_file(&key).unwrap();
    let verify = run(&[
        "verify",
        "--target",
        TARGET,
        "--pinned-cert",
        cert.to_str().unwrap(),
        "--envelope",
        envelope_path.to_str().unwrap(),
    ]);
    assert!(
        verify.status.success(),
        "verify failed: {}",
        String::from_utf8_lossy(&verify.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&verify.stdout),
        expected_manifest_wire()
    );

    let wrong_target = run(&[
        "verify",
        "--target",
        "other-host",
        "--pinned-cert",
        cert.to_str().unwrap(),
        "--envelope",
        envelope_path.to_str().unwrap(),
    ]);
    assert!(!wrong_target.status.success());

    let (attacker_cert, _) = generate_signer(&dir, "attacker");
    let wrong_signer = run(&[
        "verify",
        "--target",
        TARGET,
        "--pinned-cert",
        attacker_cert.to_str().unwrap(),
        "--envelope",
        envelope_path.to_str().unwrap(),
    ]);
    assert!(!wrong_signer.status.success());
}

#[test]
fn rejects_invalid_sign_and_verify_invocations() {
    let dir = TestDir::new("invalid");
    let (cert, key) = generate_signer(&dir, "release-signer");
    let (root, verity, uki) = write_release(&dir);
    let envelope_path = dir.join("release.der");

    let missing_flag = run(&[
        "sign",
        "--target",
        TARGET,
        "--version",
        VERSION,
        "--root",
        root.to_str().unwrap(),
        "--verity",
        verity.to_str().unwrap(),
        "--uki",
        uki.to_str().unwrap(),
        "--cert",
        cert.to_str().unwrap(),
        "--key",
        key.to_str().unwrap(),
    ]);
    assert_eq!(missing_flag.status.code(), Some(2));

    let wrong_name = dir.join("not-a-release.root.zst");
    fs::copy(&root, &wrong_name).unwrap();
    let bad_manifest = run(&[
        "sign",
        "--target",
        TARGET,
        "--version",
        VERSION,
        "--root",
        wrong_name.to_str().unwrap(),
        "--verity",
        verity.to_str().unwrap(),
        "--uki",
        uki.to_str().unwrap(),
        "--cert",
        cert.to_str().unwrap(),
        "--key",
        key.to_str().unwrap(),
        "--out",
        envelope_path.to_str().unwrap(),
    ]);
    assert!(!bad_manifest.status.success());

    fs::write(&envelope_path, b"not a cms envelope").unwrap();
    let unsigned = run(&[
        "verify",
        "--target",
        TARGET,
        "--pinned-cert",
        cert.to_str().unwrap(),
        "--envelope",
        envelope_path.to_str().unwrap(),
    ]);
    assert!(!unsigned.status.success());
}

#[test]
fn help_documents_signing_and_verification() {
    let output = run(&["--help"]);
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    for needle in ["sign", "verify", "measure", "--staging-root", "format 1"] {
        assert!(stdout.contains(needle), "help missing {needle}: {stdout}");
    }
}

#[test]
fn measure_reports_artifact_sizes_and_fails_for_non_ext4_staging() {
    let dir = TestDir::new("measure");
    let mut artifacts = Vec::new();
    for name in ["root", "verity", "uki"] {
        let source = dir.join(&format!("{name}.source"));
        let compressed = dir.join(&format!("{name}.zst"));
        fs::write(&source, vec![name.as_bytes()[0]; 4096]).unwrap();
        let status = Command::new("zstd")
            .args(["--quiet", "--force", "-o"])
            .arg(&compressed)
            .arg(&source)
            .status()
            .expect("run zstd");
        assert!(status.success());
        artifacts.push(compressed);
    }
    let output = run(&[
        "measure",
        "--root",
        artifacts[0].to_str().unwrap(),
        "--verity",
        artifacts[1].to_str().unwrap(),
        "--uki",
        artifacts[2].to_str().unwrap(),
        "--staging-root",
        dir.0.to_str().unwrap(),
        "--esp",
        dir.0.to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(1));
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(
        report.contains("artifact root: compressed_bytes="),
        "{report}"
    );
    assert!(report.contains("expanded_bytes=4096"), "{report}");
    assert!(
        report.contains("filesystem=") && report.contains("FAIL"),
        "{report}"
    );
}
