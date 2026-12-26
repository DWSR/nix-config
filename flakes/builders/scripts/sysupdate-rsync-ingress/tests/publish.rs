use std::ffi::CString;
use std::fs;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt, symlink};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use sysupdate_rsync_ingress::admission::{
    AdmissionConfig, AdmissionController, AdmissionError, AdmissionStage, VolumeProbe,
    VolumeSnapshot,
};
use sysupdate_rsync_ingress::publish::{
    DEFAULT_FINISH_RESPONSE_TIMEOUT, MAX_HANDOFF_REQUEST_BYTES, PublisherClient, PublisherConfig,
    PublisherError, PublisherService, PublisherStage, SessionId,
};
use sysupdate_rsync_ingress::release::{
    ArtifactKind, ReleaseManifest, envelope_sha256, sign_envelope,
};

const TARGET: &str = "hephaestus";
const VERSION: &str = "26.11.20261204.a9fa3df";
const DATA_UUID: &str = "b89af7d6-d21f-5872-448a-f32a8c029b5f";
const HASH_UUID: &str = "bf39d530-a8f4-8b1d-8bd3-ee4be99be5d8";

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        let base = std::env::temp_dir();
        let base = if base.as_os_str().len() <= 60 {
            base
        } else {
            PathBuf::from("/tmp")
        };
        let path = base.join(format!("sri-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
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

fn current_owner() -> (u32, u32) {
    unsafe { (libc::geteuid(), libc::getegid()) }
}

fn other_uid() -> u32 {
    let uid = current_owner().0;
    if uid == u32::MAX { 0 } else { uid + 1 }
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

fn sign_raw_manifest(manifest: &[u8], cert: &Path, key: &Path) -> Vec<u8> {
    let mut child = Command::new("openssl")
        .args([
            "cms",
            "-sign",
            "-binary",
            "-nodetach",
            "-outform",
            "DER",
            "-md",
            "sha256",
            "-signer",
            cert.to_str().unwrap(),
            "-inkey",
            key.to_str().unwrap(),
            "-in",
            "-",
            "-out",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run openssl cms -sign");
    child.stdin.as_mut().unwrap().write_all(manifest).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "openssl cms -sign failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

struct Fixture {
    dir: TestDir,
    staging_root: PathBuf,
    inbox_dir: PathBuf,
    pending_dir: PathBuf,
    ready_dir: PathBuf,
    accepted_dir: PathBuf,
    socket_path: PathBuf,
    cert: PathBuf,
    key: PathBuf,
    root_path: PathBuf,
    verity_path: PathBuf,
    uki_path: PathBuf,
    manifest: ReleaseManifest,
    envelope: Vec<u8>,
    artifact_bytes: [Vec<u8>; 3],
}

impl Fixture {
    fn new(label: &str) -> Self {
        let dir = TestDir::new(label);
        let staging_root = dir.join("volume");
        fs::create_dir_all(&staging_root).unwrap();
        fs::set_permissions(&staging_root, fs::Permissions::from_mode(0o750)).unwrap();
        let inbox_dir = staging_root.join("incoming");
        let pending_dir = staging_root.join("pending");
        let ready_dir = staging_root.join("ready");
        let accepted_dir = staging_root.join("accepted");
        let socket_path = dir.join("h.sock");
        let (cert, key) = generate_signer(&dir, "release-signer");
        let source = dir.join("source");
        fs::create_dir_all(&source).unwrap();
        let [root_name, verity_name, uki_name] = artifact_names();
        let root_path = source.join(root_name);
        let verity_path = source.join(verity_name);
        let uki_path = source.join(uki_name);
        let artifact_bytes = [
            b"root artifact actual bytes".to_vec(),
            b"verity tree actual bytes".to_vec(),
            b"uki actual bytes".to_vec(),
        ];
        fs::write(&root_path, &artifact_bytes[0]).unwrap();
        fs::write(&verity_path, &artifact_bytes[1]).unwrap();
        fs::write(&uki_path, &artifact_bytes[2]).unwrap();
        let manifest = ReleaseManifest::from_artifact_files(
            TARGET,
            VERSION,
            &root_path,
            &verity_path,
            &uki_path,
        )
        .unwrap();
        let envelope = sign_envelope(&manifest, &cert, &key).unwrap();
        Self {
            dir,
            staging_root,
            inbox_dir,
            pending_dir,
            ready_dir,
            accepted_dir,
            socket_path,
            cert,
            key,
            root_path,
            verity_path,
            uki_path,
            manifest,
            envelope,
            artifact_bytes,
        }
    }

    fn config(&self) -> PublisherConfig {
        PublisherConfig {
            admission: AdmissionConfig {
                staging_root: self.staging_root.clone(),
                inbox_dir: self.inbox_dir.clone(),
                inbox_gid: current_owner().1,
                expected_mount_point: self.staging_root.clone(),
                expected_device_id: 42,
                expected_filesystem: "ext4".to_owned(),
                minimum_capacity_bytes: 1_000_000,
                metadata_reserve_bytes: 500,
                headroom_bytes: 1000,
                expected_owner: Some(current_owner()),
                expected_target: TARGET.to_owned(),
                pinned_release_cert: self.cert.clone(),
            },
            pending_dir: self.pending_dir.clone(),
            handoff_socket: self.socket_path.clone(),
            socket_gid: current_owner().1,
            allowed_client_uids: vec![current_owner().0],
            session_timeout: Duration::from_secs(30),
        }
    }

    fn snapshot(&self) -> VolumeSnapshot {
        VolumeSnapshot {
            mount_point: self.staging_root.clone(),
            device_id: 42,
            filesystem: "ext4".to_owned(),
            block_size: 4096,
            total_bytes: 10_000_000,
            available_bytes: 10_000_000,
        }
    }

    fn write_artifact(&self, index: usize) {
        let names = artifact_names();
        fs::write(
            self.inbox_dir.join(&names[index]),
            &self.artifact_bytes[index],
        )
        .unwrap();
    }

    fn write_inbox_artifacts(&self) {
        for index in 0..3 {
            self.write_artifact(index);
        }
    }

    fn seed_trusted_state(&self) {
        fs::create_dir_all(&self.ready_dir).unwrap();
        fs::write(self.ready_dir.join("nixos_old.efi.zst"), b"old-ready").unwrap();
        fs::create_dir_all(&self.accepted_dir).unwrap();
        fs::write(self.accepted_dir.join("old.der"), b"old-receipt").unwrap();
    }
}

#[derive(Debug, Clone)]
struct FakeProbe {
    snapshot: VolumeSnapshot,
}

impl VolumeProbe for FakeProbe {
    fn inspect(&self, _staging_root: &Path) -> Result<VolumeSnapshot, AdmissionError> {
        Ok(self.snapshot.clone())
    }
}

#[derive(Debug, Clone)]
struct SlowProbe {
    snapshot: VolumeSnapshot,
    delay: Duration,
    calls: Arc<AtomicUsize>,
}

impl VolumeProbe for SlowProbe {
    fn inspect(&self, _staging_root: &Path) -> Result<VolumeSnapshot, AdmissionError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        thread::sleep(self.delay);
        Ok(self.snapshot.clone())
    }
}

fn wait_until(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !condition() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for test condition"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn started_service(fx: &Fixture) -> PublisherService<FakeProbe> {
    PublisherService::start(
        fx.config(),
        FakeProbe {
            snapshot: fx.snapshot(),
        },
    )
    .expect("start publisher service")
}

fn spawn_serving(fx: &Fixture, requests: usize) -> JoinHandle<Result<(), PublisherError>> {
    let mut service = started_service(fx);
    thread::spawn(move || {
        for _ in 0..requests {
            service.serve_one()?;
        }
        Ok(())
    })
}

fn join_server(handle: JoinHandle<Result<(), PublisherError>>) {
    handle.join().unwrap().expect("publisher serve loop");
}

fn assert_trusted_state_untouched(fx: &Fixture, context: &str) {
    assert_eq!(
        fs::read(fx.ready_dir.join("nixos_old.efi.zst")).unwrap(),
        b"old-ready",
        "{context}: existing ready release must be unchanged"
    );
    assert_eq!(
        fs::read(fx.accepted_dir.join("old.der")).unwrap(),
        b"old-receipt",
        "{context}: existing accepted receipt must be unchanged"
    );
}

fn walk_contains_name(dir: &Path, name: &str) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries {
        let entry = entry.unwrap();
        if entry.file_name() == name {
            return true;
        }
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.is_dir()
            && !metadata.file_type().is_symlink()
            && walk_contains_name(&path, name)
        {
            return true;
        }
    }
    false
}

fn assert_no_published_candidate_names(fx: &Fixture) {
    for name in artifact_names() {
        assert!(
            !walk_contains_name(&fx.staging_root, &name),
            "candidate artifact name must not be published: {name}"
        );
    }
    let receipt_name = format!("{VERSION}.der");
    assert!(
        !walk_contains_name(&fx.staging_root, &receipt_name),
        "receipt must not be written by admission verification: {receipt_name}"
    );
}

fn assert_pending_empty(fx: &Fixture, context: &str) {
    let digest = envelope_sha256(&fx.envelope);
    assert!(
        !fx.config().pending_path(digest).exists(),
        "{context}: rejected transfer must not leave a pending record"
    );
    let entries: Vec<_> = fs::read_dir(&fx.pending_dir)
        .map(|entries| entries.map(|entry| entry.unwrap().file_name()).collect())
        .unwrap_or_default();
    assert!(
        entries.is_empty(),
        "{context}: pending storage must be empty, found {entries:?}"
    );
}

fn run_rejected_successful_finish(
    label: &str,
    expected_stage: PublisherStage,
    setup: impl FnOnce(&Fixture),
) -> PublisherError {
    let fx = Fixture::new(label);
    fx.seed_trusted_state();
    let server = spawn_serving(&fx, 2);
    let client = PublisherClient::new(fx.socket_path.clone());
    let session = client.begin(&fx.envelope).expect("admission");
    setup(&fx);
    let err = client
        .finish(session, true)
        .expect_err("verification must reject the inbox");
    assert_eq!(err.stage(), expected_stage, "{label}: {err}");
    assert!(!fx.inbox_dir.exists(), "{label}: inbox must be cleared");
    assert_pending_empty(&fx, label);
    assert_trusted_state_untouched(&fx, label);
    assert_no_published_candidate_names(&fx);
    join_server(server);
    err
}

#[test]
fn successful_session_copies_verified_artifacts_and_clears_inbox() {
    let fx = Fixture::new("success");
    let server = spawn_serving(&fx, 2);
    let client = PublisherClient::new(fx.socket_path.clone());

    let session = client.begin(&fx.envelope).expect("signed admission");
    assert!(fx.inbox_dir.is_dir());
    fx.write_inbox_artifacts();

    let verified = client.finish(session, true).expect("verified completion");
    let digest = envelope_sha256(&fx.envelope);
    assert_eq!(verified.envelope_sha256(), digest);

    let cfg = fx.config();
    let pending = cfg.pending_path(digest);
    assert!(pending.is_dir(), "publisher-owned pending record required");
    let pending_meta = fs::symlink_metadata(&pending).unwrap();
    assert_eq!(pending_meta.mode() & 0o777, 0o700);
    assert_eq!(
        fs::read(cfg.pending_envelope_path(digest)).unwrap(),
        fx.envelope
    );

    for (index, kind) in ArtifactKind::ALL.into_iter().enumerate() {
        let bytes = fs::read(cfg.pending_artifact_path(digest, kind)).unwrap();
        let artifact = &fx.manifest.artifacts()[index];
        assert_eq!(artifact.kind(), kind);
        assert_eq!(bytes, fx.artifact_bytes[index]);
        assert_eq!(bytes.len() as u64, artifact.length());
        assert_eq!(hex_digest(&bytes), artifact.sha256().to_hex());
    }

    assert!(!fx.inbox_dir.exists(), "consumed inbox must be cleared");
    assert!(!fx.ready_dir.exists(), "3.1 must not publish ready names");
    assert!(!fx.accepted_dir.exists(), "3.1 must not write receipts");
    assert_no_published_candidate_names(&fx);
    join_server(server);
    assert!(
        !fx.socket_path.exists(),
        "service removes its socket on drop"
    );

    // Admission lock was released after post-transfer cleanup; a fresh
    // admission succeeds and its cleanup leaves the pending record alone.
    let controller = AdmissionController::new(
        fx.config().admission,
        FakeProbe {
            snapshot: fx.snapshot(),
        },
    )
    .unwrap();
    let guard = controller
        .admit(&fx.envelope)
        .expect("admission lock released after cleanup");
    assert!(guard.inbox_path().is_dir());
    guard.cleanup().unwrap();
    assert!(!fx.inbox_dir.exists());
    assert!(
        pending.is_dir(),
        "new session cleanup must not delete pending"
    );
}

#[test]
fn server_failed_session_is_rejected_and_inbox_cleared_without_pending() {
    let fx = Fixture::new("failed");
    fx.seed_trusted_state();
    let server = spawn_serving(&fx, 2);
    let client = PublisherClient::new(fx.socket_path.clone());

    let session = client.begin(&fx.envelope).expect("admission");
    fx.write_inbox_artifacts();
    let err = client.finish(session, false).expect_err("failure rejected");
    assert_eq!(err.stage(), PublisherStage::Transfer, "{err}");
    let text = err.to_string();
    assert!(
        text.contains("successful") || text.contains("transfer"),
        "{text}"
    );
    assert!(!fx.inbox_dir.exists());
    assert_pending_empty(&fx, "failed");
    assert_trusted_state_untouched(&fx, "failed");
    assert_no_published_candidate_names(&fx);
    join_server(server);
}

#[test]
fn rejects_incomplete_extra_unexpected_and_nonregular_inbox_entries() {
    // Missing artifact.
    run_rejected_successful_finish("missing", PublisherStage::Inbox, |fx| {
        fx.write_artifact(0);
        fx.write_artifact(1);
    });

    // Unexpected extra file.
    run_rejected_successful_finish("extra", PublisherStage::Inbox, |fx| {
        fx.write_inbox_artifacts();
        fs::write(fx.inbox_dir.join("extra.bin"), b"extra").unwrap();
    });

    // Symlink where a regular artifact belongs. The link targets an existing
    // accepted data file; cleanup must remove only the link, not its target.
    run_rejected_successful_finish("symlink", PublisherStage::Inbox, |fx| {
        let names = artifact_names();
        let target = fx.ready_dir.join("nixos_old.efi.zst");
        symlink(&target, fx.inbox_dir.join(&names[0])).unwrap();
        fx.write_artifact(1);
        fx.write_artifact(2);
    });

    // Directory entry.
    run_rejected_successful_finish("dir", PublisherStage::Inbox, |fx| {
        let names = artifact_names();
        fs::create_dir(fx.inbox_dir.join(&names[0])).unwrap();
        fx.write_artifact(1);
        fx.write_artifact(2);
    });

    // FIFO entry must be rejected without blocking on open.
    run_rejected_successful_finish("fifo", PublisherStage::Inbox, |fx| {
        let names = artifact_names();
        let fifo_path = fx.inbox_dir.join(&names[2]);
        let c_path = CString::new(fifo_path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
        fx.write_artifact(0);
        fx.write_artifact(1);
    });

    // Declared length shorter than actual file (extra bytes).
    run_rejected_successful_finish("oversize", PublisherStage::Inbox, |fx| {
        let names = artifact_names();
        let mut oversized = fx.artifact_bytes[0].clone();
        oversized.extend_from_slice(b"extra");
        fs::write(fx.inbox_dir.join(&names[0]), oversized).unwrap();
        fx.write_artifact(1);
        fx.write_artifact(2);
    });

    // Declared length longer than actual file (truncated file).
    run_rejected_successful_finish("undersize", PublisherStage::Inbox, |fx| {
        let names = artifact_names();
        let shorter = &fx.artifact_bytes[0][..fx.artifact_bytes[0].len() - 1];
        fs::write(fx.inbox_dir.join(&names[0]), shorter).unwrap();
        fx.write_artifact(1);
        fx.write_artifact(2);
    });

    // Same-length changed content is caught only after copying into
    // publisher-owned storage and hashing the copied bytes.
    run_rejected_successful_finish("changed", PublisherStage::Digest, |fx| {
        let names = artifact_names();
        let mut changed = fx.artifact_bytes[0].clone();
        changed[0] ^= 0xff;
        fs::write(fx.inbox_dir.join(&names[0]), changed).unwrap();
        fx.write_artifact(1);
        fx.write_artifact(2);
    });
}

#[test]
fn re_verifies_envelope_at_finish_and_rejects_wrong_signer_or_target() {
    // Swap the pinned certificate after admission succeeds: the publisher
    // must independently re-verify the envelope at finish.
    let fx = Fixture::new("reverify");
    fx.seed_trusted_state();
    let server = spawn_serving(&fx, 2);
    let client = PublisherClient::new(fx.socket_path.clone());
    let session = client.begin(&fx.envelope).expect("admission");
    let (attacker_cert, _attacker_key) = generate_signer(&fx.dir, "attacker-finish");
    fs::copy(&attacker_cert, &fx.cert).unwrap();
    fx.write_inbox_artifacts();
    let err = client.finish(session, true).unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Verification, "{err}");
    assert!(!fx.inbox_dir.exists());
    assert_pending_empty(&fx, "reverify");
    assert_trusted_state_untouched(&fx, "reverify");
    assert_no_published_candidate_names(&fx);
    join_server(server);

    // Envelope signed by an untrusted key is rejected at admission.
    let fx_wrong_signer = Fixture::new("wrongsign");
    let server = spawn_serving(&fx_wrong_signer, 1);
    let (attacker_cert, attacker_key) = generate_signer(&fx_wrong_signer.dir, "attacker-sign");
    let wrong_signer =
        sign_envelope(&fx_wrong_signer.manifest, &attacker_cert, &attacker_key).unwrap();
    let err = PublisherClient::new(fx_wrong_signer.socket_path.clone())
        .begin(&wrong_signer)
        .unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Verification, "{err}");
    assert!(!fx_wrong_signer.inbox_dir.exists());
    assert_pending_empty(&fx_wrong_signer, "wrongsign");
    join_server(server);

    // A pinned signer bound to another target is rejected.
    let fx_wrong_target = Fixture::new("wrongtarget");
    let server = spawn_serving(&fx_wrong_target, 1);
    let other_manifest = ReleaseManifest::from_artifact_files(
        "other-host",
        VERSION,
        &fx_wrong_target.root_path,
        &fx_wrong_target.verity_path,
        &fx_wrong_target.uki_path,
    )
    .unwrap();
    let wrong_target =
        sign_envelope(&other_manifest, &fx_wrong_target.cert, &fx_wrong_target.key).unwrap();
    let err = PublisherClient::new(fx_wrong_target.socket_path.clone())
        .begin(&wrong_target)
        .unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Verification, "{err}");
    assert!(!fx_wrong_target.inbox_dir.exists());
    assert_pending_empty(&fx_wrong_target, "wrongtarget");
    join_server(server);

    // Signed but non-canonical manifest content is rejected.
    let fx_bad_manifest = Fixture::new("badmanifest");
    let server = spawn_serving(&fx_bad_manifest, 1);
    let bad_wire = fx_bad_manifest
        .manifest
        .to_wire()
        .replace("format 1", "format 2");
    let bad_envelope = sign_raw_manifest(
        bad_wire.as_bytes(),
        &fx_bad_manifest.cert,
        &fx_bad_manifest.key,
    );
    let err = PublisherClient::new(fx_bad_manifest.socket_path.clone())
        .begin(&bad_envelope)
        .unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Verification, "{err}");
    assert!(!fx_bad_manifest.inbox_dir.exists());
    assert_pending_empty(&fx_bad_manifest, "badmanifest");
    join_server(server);
}

fn framed(body: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(body.len() + 4);
    frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
    frame.extend_from_slice(body);
    frame
}

fn raw_begin_body(envelope: &[u8]) -> Vec<u8> {
    let mut body = vec![1u8, 1u8];
    body.extend_from_slice(&(envelope.len() as u32).to_be_bytes());
    body.extend_from_slice(envelope);
    body
}

fn raw_error_exchange(socket: &Path, bytes: &[u8]) -> (String, String) {
    let mut stream = UnixStream::connect(socket).expect("connect raw handoff client");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    if !bytes.is_empty() {
        stream.write_all(bytes).unwrap();
    }
    stream.shutdown(Shutdown::Write).unwrap();
    let mut header = [0u8; 4];
    stream
        .read_exact(&mut header)
        .expect("response frame header");
    let length = u32::from_be_bytes(header) as usize;
    assert!(length > 0 && length <= 8192, "bounded response frame");
    let mut body = vec![0u8; length];
    stream.read_exact(&mut body).unwrap();
    assert_eq!(body[0], 1, "expected error response status");
    let stage_len = body[1] as usize;
    assert!(body.len() >= 2 + stage_len + 4);
    let stage = String::from_utf8(body[2..2 + stage_len].to_vec()).unwrap();
    let reason_len =
        u32::from_be_bytes(body[2 + stage_len..6 + stage_len].try_into().unwrap()) as usize;
    assert_eq!(body.len(), 6 + stage_len + reason_len);
    let reason = String::from_utf8(body[6 + stage_len..].to_vec()).unwrap();
    (stage, reason)
}

#[test]
fn rejects_malformed_oversized_truncated_and_path_injecting_frames() {
    let fx = Fixture::new("protocol");
    fx.seed_trusted_state();
    let server = spawn_serving(&fx, 9);
    let sentinel = b"SECRET-ENVELOPE-INPUT-1234";
    let socket = fx.socket_path.clone();

    // Empty connection / truncated frame header.
    let (stage, reason) = raw_error_exchange(&socket, &[]);
    assert_eq!(stage, "handoff", "{reason}");
    assert!(
        reason.contains("truncated") || reason.contains("header"),
        "{reason}"
    );

    // Zero-length frame.
    let (stage, reason) = raw_error_exchange(&socket, &0u32.to_be_bytes());
    assert_eq!(stage, "handoff", "{reason}");
    assert!(
        reason.contains("empty") || reason.contains("frame"),
        "{reason}"
    );

    // Oversized frame header is rejected before allocating or reading a body.
    let oversized = (MAX_HANDOFF_REQUEST_BYTES as u32 + 1).to_be_bytes();
    let (stage, reason) = raw_error_exchange(&socket, &oversized);
    assert_eq!(stage, "handoff", "{reason}");
    assert!(
        reason.contains("exceeds") || reason.contains("size"),
        "{reason}"
    );

    // Truncated frame body.
    let mut truncated = Vec::new();
    truncated.extend_from_slice(&10u32.to_be_bytes());
    truncated.extend_from_slice(b"abc");
    let (stage, reason) = raw_error_exchange(&socket, &truncated);
    assert_eq!(stage, "handoff", "{reason}");
    assert!(reason.contains("truncated"), "{reason}");

    // Unknown protocol version.
    let (stage, reason) = raw_error_exchange(&socket, &framed(&[9, 1]));
    assert_eq!(stage, "handoff", "{reason}");
    assert!(reason.contains("version"), "{reason}");

    // Empty envelope in a begin request.
    let (stage, reason) = raw_error_exchange(&socket, &framed(&raw_begin_body(&[])));
    assert_eq!(stage, "handoff", "{reason}");
    assert!(reason.contains("envelope"), "{reason}");

    // Extra bytes in the frame cannot inject a path or be silently ignored.
    let mut trailing = raw_begin_body(sentinel);
    trailing.extend_from_slice(b"/etc/passwd");
    let (stage, reason) = raw_error_exchange(&socket, &framed(&trailing));
    assert_eq!(stage, "handoff", "{reason}");
    assert!(
        reason.contains("trailing") || reason.contains("extra"),
        "{reason}"
    );
    assert!(
        !reason.contains("SECRET"),
        "reason must not echo raw envelope data: {reason}"
    );

    // Finish request with an invalid server-success flag.
    let mut bad_flag = vec![1u8, 2u8];
    bad_flag.extend_from_slice(&[0x5a; 16]);
    bad_flag.push(2);
    let (stage, reason) = raw_error_exchange(&socket, &framed(&bad_flag));
    assert_eq!(stage, "handoff", "{reason}");
    assert!(
        reason.contains("success") || reason.contains("flag"),
        "{reason}"
    );

    // A malformed frame containing path-like content is rejected again with
    // the same sanitized shape (the server keeps serving).
    let mut path_frame = raw_begin_body(b"../../pending");
    path_frame.push(0);
    let (stage, reason) = raw_error_exchange(&socket, &framed(&path_frame));
    assert_eq!(stage, "handoff", "{reason}");
    assert!(!reason.contains("pending"), "{reason}");

    assert!(
        !fx.inbox_dir.exists(),
        "failed requests must not leave inbox"
    );
    assert_pending_empty(&fx, "protocol");
    assert_trusted_state_untouched(&fx, "protocol");
    assert_no_published_candidate_names(&fx);
    join_server(server);
}

#[test]
fn enforces_single_session_socket_permissions_and_session_mismatch() {
    let fx = Fixture::new("session");
    fx.seed_trusted_state();
    let mut service = started_service(&fx);

    let meta = fs::symlink_metadata(&fx.socket_path).unwrap();
    assert!(
        meta.file_type().is_socket(),
        "handoff must be a Unix socket"
    );
    assert_eq!(
        meta.mode() & 0o777,
        0o660,
        "socket must be shared-group writable"
    );
    assert_eq!(meta.uid(), current_owner().0);
    assert_eq!(meta.gid(), current_owner().1);
    assert_eq!(
        meta.mode() & 0o007,
        0,
        "unrelated users must have no socket access"
    );

    // A second publisher cannot take over an existing handoff socket, and
    // must not clean up state owned by the live publisher.
    fs::create_dir(&fx.inbox_dir).unwrap();
    fs::set_permissions(&fx.inbox_dir, fs::Permissions::from_mode(0o770)).unwrap();
    let active_marker = fx.inbox_dir.join("active-upload");
    fs::write(&active_marker, b"active partial upload").unwrap();
    let second = PublisherService::start(
        fx.config(),
        FakeProbe {
            snapshot: fx.snapshot(),
        },
    );
    let err = match second {
        Ok(_) => panic!("second publisher must be refused"),
        Err(err) => err,
    };
    assert_eq!(err.stage(), PublisherStage::Handoff, "{err}");
    let meta = fs::symlink_metadata(&fx.socket_path).unwrap();
    assert!(meta.file_type().is_socket());
    assert_eq!(meta.mode() & 0o777, 0o660);
    assert_eq!(
        fs::read(&active_marker).unwrap(),
        b"active partial upload",
        "refused second publisher must not remove a live inbox"
    );
    assert!(fx.inbox_dir.is_dir());
    fs::remove_dir_all(&fx.inbox_dir).unwrap();

    let server = thread::spawn(move || -> Result<(), PublisherError> {
        for _ in 0..6 {
            service.serve_one()?;
        }
        Ok(())
    });
    let client = PublisherClient::new(fx.socket_path.clone());

    let session = client.begin(&fx.envelope).expect("first admission");
    let err = client
        .begin(&fx.envelope)
        .expect_err("concurrent admission");
    assert_eq!(err.stage(), PublisherStage::Admission, "{err}");
    let text = err.to_string();
    assert!(
        text.contains("active") || text.contains("concurrent"),
        "{text}"
    );
    assert!(fx.inbox_dir.is_dir(), "active inbox must remain intact");

    // The exclusive admission lock is held in the publisher process for the
    // whole transfer, so another controller also fails admission.
    let controller = AdmissionController::new(
        fx.config().admission,
        FakeProbe {
            snapshot: fx.snapshot(),
        },
    )
    .unwrap();
    let err = controller.admit(&fx.envelope).unwrap_err();
    assert_eq!(err.stage(), AdmissionStage::Admission, "{err}");
    assert!(fx.inbox_dir.is_dir());

    // A mismatched session token is rejected without clearing the real session.
    let err = client
        .finish(SessionId::from_bytes([0x11; 16]), true)
        .unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Session, "{err}");
    assert!(fx.inbox_dir.is_dir());

    fx.write_inbox_artifacts();
    let verified = client.finish(session, true).expect("real finish");
    assert!(!fx.inbox_dir.exists());
    assert!(
        fx.config()
            .pending_path(verified.envelope_sha256())
            .is_dir()
    );

    // After cleanup, a new session is admitted; failed cleanup still clears.
    let session = client.begin(&fx.envelope).expect("admission after cleanup");
    let err = client.finish(session, false).expect_err("failed transfer");
    assert_eq!(err.stage(), PublisherStage::Transfer, "{err}");
    assert!(!fx.inbox_dir.exists());
    assert_trusted_state_untouched(&fx, "session");
    assert_no_published_candidate_names(&fx);
    join_server(server);
    assert!(
        !fx.socket_path.exists(),
        "service removes socket on shutdown"
    );
}

#[test]
fn startup_cleanup_clears_abandoned_inbox_without_touching_trusted_state() {
    let fx = Fixture::new("startup");
    fx.seed_trusted_state();

    // Pre-existing pending journal data and an abandoned unverified inbox.
    let digest = envelope_sha256(&fx.envelope);
    let pending_existing = fx.config().pending_path(digest);
    fs::create_dir_all(&pending_existing).unwrap();
    fs::set_permissions(&fx.pending_dir, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(pending_existing.join("root"), b"trusted-pending").unwrap();
    let abandoned_staging = fx.pending_dir.join(".incoming-deadbeef-session");
    fs::create_dir(&abandoned_staging).unwrap();
    fs::set_permissions(&abandoned_staging, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(abandoned_staging.join("root"), b"partial-copy").unwrap();

    fs::create_dir(&fx.inbox_dir).unwrap();
    fs::set_permissions(&fx.inbox_dir, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(fx.inbox_dir.join("partial"), b"abandoned").unwrap();

    let service = started_service(&fx);

    assert!(!fx.inbox_dir.exists(), "abandoned inbox must be removed");
    assert!(
        !abandoned_staging.exists(),
        "abandoned uncommitted pending staging must be removed"
    );
    assert_eq!(
        fs::read(pending_existing.join("root")).unwrap(),
        b"trusted-pending",
        "startup cleanup must not touch pending journal data"
    );
    assert_trusted_state_untouched(&fx, "startup");
    let meta = fs::symlink_metadata(&fx.socket_path).unwrap();
    assert!(meta.file_type().is_socket());
    assert_eq!(meta.mode() & 0o777, 0o660);
    assert_eq!(meta.uid(), current_owner().0);
    assert_eq!(meta.gid(), current_owner().1);
    drop(service);
    assert!(!fx.socket_path.exists());
}

#[test]
fn config_rejects_unsafe_pending_and_socket_paths() {
    let fx = Fixture::new("config");
    assert!(fx.config().validate().is_ok());

    let mut cfg = fx.config();
    cfg.pending_dir = fx.inbox_dir.clone();
    let err = cfg.validate().unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Config, "{err}");

    let mut cfg = fx.config();
    cfg.pending_dir = fx.dir.join("outside-pending");
    let err = cfg.validate().unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Config, "{err}");

    let mut cfg = fx.config();
    cfg.handoff_socket = fx.inbox_dir.join("publisher.sock");
    let err = cfg.validate().unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Config, "{err}");

    let mut cfg = fx.config();
    cfg.handoff_socket = fx.pending_dir.join("publisher.sock");
    let err = cfg.validate().unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Config, "{err}");

    let mut cfg = fx.config();
    cfg.handoff_socket = fx.staging_root.join(".publisher.lock");
    let err = cfg.validate().unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Config, "{err}");
    assert!(err.to_string().contains("lock"), "{err}");

    let mut cfg = fx.config();
    cfg.pending_dir = fx.staging_root.join(".publisher.lock");
    let err = cfg.validate().unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Config, "{err}");
    assert!(err.to_string().contains("lock"), "{err}");

    let mut cfg = fx.config();
    cfg.allowed_client_uids.clear();
    let err = cfg.validate().unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Config, "{err}");
    assert!(
        err.to_string().contains("client") || err.to_string().contains("allowed"),
        "{err}"
    );

    let mut cfg = fx.config();
    cfg.session_timeout = Duration::ZERO;
    let err = cfg.validate().unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Config, "{err}");
    assert!(err.to_string().contains("timeout"), "{err}");

    let mut cfg = fx.config();
    cfg.session_timeout = Duration::from_secs(25 * 60 * 60);
    let err = cfg.validate().unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Config, "{err}");
    assert!(err.to_string().contains("timeout"), "{err}");

    // A symlinked intermediate pending component must not be accepted as a
    // publisher-owned storage location even if it currently exists.
    let outside = fx.dir.join("outside-pending-target");
    fs::create_dir_all(&outside).unwrap();
    let link = fx.staging_root.join("pending-link");
    symlink(&outside, &link).unwrap();
    let mut cfg = fx.config();
    cfg.pending_dir = link.join("pending");
    let err = cfg.validate().unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Config, "{err}");
    assert!(
        err.to_string().contains("symlink") || err.to_string().contains("storage"),
        "{err}"
    );
    assert!(!outside.join("pending").exists());
    fs::remove_file(&link).unwrap();
    fs::remove_dir_all(&outside).unwrap();

    // A symlink at the pending directory itself is also refused.
    let outside_dir = fx.dir.join("outside-pending-dir");
    fs::create_dir_all(&outside_dir).unwrap();
    let pending_link = fx.staging_root.join("pending-link-target");
    symlink(&outside_dir, &pending_link).unwrap();
    let mut cfg = fx.config();
    cfg.pending_dir = pending_link.clone();
    let err = cfg.validate().unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Config, "{err}");
    assert!(
        err.to_string().contains("symlink") || err.to_string().contains("storage"),
        "{err}"
    );
    fs::remove_file(&pending_link).unwrap();
    fs::remove_dir_all(&outside_dir).unwrap();
}

#[test]
fn handoff_requires_configured_allowed_peer_uid() {
    let fx = Fixture::new("peer-allowed");
    fx.seed_trusted_state();
    let server = spawn_serving(&fx, 2);
    let client = PublisherClient::new(fx.socket_path.clone());
    let session = client.begin(&fx.envelope).expect("current uid is allowed");
    let err = client.finish(session, false).expect_err("failed transfer");
    assert_eq!(err.stage(), PublisherStage::Transfer, "{err}");
    assert!(!fx.inbox_dir.exists());
    assert_pending_empty(&fx, "peer-allowed");
    assert_trusted_state_untouched(&fx, "peer-allowed");
    assert_no_published_candidate_names(&fx);
    join_server(server);

    let fx_denied = Fixture::new("peer-denied");
    fx_denied.seed_trusted_state();
    let mut denied_config = fx_denied.config();
    denied_config.allowed_client_uids = vec![other_uid()];
    let mut service = PublisherService::start(
        denied_config,
        FakeProbe {
            snapshot: fx_denied.snapshot(),
        },
    )
    .unwrap();
    let handle = thread::spawn(move || -> Result<(), PublisherError> {
        service.serve_one()?;
        Ok(())
    });
    let err = PublisherClient::new(fx_denied.socket_path.clone())
        .begin(&fx_denied.envelope)
        .err()
        .expect("disallowed peer uid must be rejected");
    assert_eq!(err.stage(), PublisherStage::Handoff, "{err}");
    let text = err.to_string();
    assert!(
        text.contains("peer") || text.contains("allowed") || text.contains("client"),
        "{text}"
    );
    assert!(!fx_denied.inbox_dir.exists());
    assert_pending_empty(&fx_denied, "peer-denied");
    assert_trusted_state_untouched(&fx_denied, "peer-denied");
    assert_no_published_candidate_names(&fx_denied);
    join_server(handle);
    assert!(!fx_denied.socket_path.exists());
}

#[test]
fn reaps_abandoned_session_after_timeout_and_remains_responsive() {
    let fx = Fixture::new("reap");
    fx.seed_trusted_state();
    let mut config = fx.config();
    config.session_timeout = Duration::from_millis(80);
    let mut service = PublisherService::start(
        config,
        FakeProbe {
            snapshot: fx.snapshot(),
        },
    )
    .unwrap();
    let server = thread::spawn(move || -> Result<(), PublisherError> {
        for _ in 0..3 {
            service.serve_one()?;
        }
        Ok(())
    });
    let client = PublisherClient::new(fx.socket_path.clone());

    let abandoned = client.begin(&fx.envelope).expect("first admission");
    assert!(fx.inbox_dir.is_dir());
    thread::sleep(Duration::from_millis(160));

    let session = client
        .begin(&fx.envelope)
        .expect("expired session must be reaped before a new admission");
    assert_ne!(session, abandoned);
    let err = client.finish(session, false).expect_err("failed transfer");
    assert_eq!(err.stage(), PublisherStage::Transfer, "{err}");
    assert!(!fx.inbox_dir.exists());
    assert_pending_empty(&fx, "reap");
    assert_trusted_state_untouched(&fx, "reap");
    assert_no_published_candidate_names(&fx);
    join_server(server);
}

#[test]
fn explicit_reap_expired_clears_abandoned_session_and_releases_lock() {
    let fx = Fixture::new("reap-api");
    fx.seed_trusted_state();
    let mut config = fx.config();
    config.session_timeout = Duration::from_millis(50);
    let mut service = PublisherService::start(
        config,
        FakeProbe {
            snapshot: fx.snapshot(),
        },
    )
    .unwrap();
    let handle = thread::spawn(move || {
        let result = service.serve_one();
        (service, result)
    });
    let _session = PublisherClient::new(fx.socket_path.clone())
        .begin(&fx.envelope)
        .expect("admission");
    let (mut service, result) = handle.join().unwrap();
    result.expect("serve_one");
    assert!(fx.inbox_dir.is_dir());
    thread::sleep(Duration::from_millis(90));

    assert!(
        service.reap_expired().expect("reap expired session"),
        "expired session must be reaped"
    );
    assert!(!fx.inbox_dir.exists(), "reaped inbox must be cleared");
    assert!(
        !service.reap_expired().expect("second reap"),
        "no active session remains"
    );
    let controller = AdmissionController::new(
        fx.config().admission,
        FakeProbe {
            snapshot: fx.snapshot(),
        },
    )
    .unwrap();
    let guard = controller
        .admit(&fx.envelope)
        .expect("admission lock released after reap");
    guard.cleanup().unwrap();
    assert_pending_empty(&fx, "reap-api");
    assert_trusted_state_untouched(&fx, "reap-api");
    drop(service);
    assert!(!fx.socket_path.exists());
}

#[test]
fn pending_commit_never_replaces_existing_record() {
    let fx = Fixture::new("pending-noreplace");
    fx.seed_trusted_state();
    let server = spawn_serving(&fx, 4);
    let client = PublisherClient::new(fx.socket_path.clone());
    let digest = envelope_sha256(&fx.envelope);
    let cfg = fx.config();

    let first = client.begin(&fx.envelope).expect("first begin");
    fx.write_inbox_artifacts();
    client.finish(first, true).expect("first pending commit");
    let envelope_copy = fs::read(cfg.pending_envelope_path(digest)).unwrap();
    let artifact_copy = fs::read(cfg.pending_artifact_path(digest, ArtifactKind::Root)).unwrap();

    let second = client.begin(&fx.envelope).expect("second begin");
    fx.write_inbox_artifacts();
    let err = client
        .finish(second, true)
        .expect_err("existing pending record must not be replaced");
    assert_eq!(err.stage(), PublisherStage::Pending, "{err}");
    assert!(
        err.to_string().contains("exists") || err.to_string().contains("replace"),
        "{err}"
    );
    assert_eq!(
        fs::read(cfg.pending_envelope_path(digest)).unwrap(),
        envelope_copy
    );
    assert_eq!(
        fs::read(cfg.pending_artifact_path(digest, ArtifactKind::Root)).unwrap(),
        artifact_copy
    );
    assert!(!fx.inbox_dir.exists());
    let entries: Vec<_> = fs::read_dir(&fx.pending_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(
        entries.len(),
        1,
        "no pending temp staging directories may remain: {entries:?}"
    );
    assert_eq!(entries[0], std::ffi::OsString::from(digest.to_hex()));
    assert_trusted_state_untouched(&fx, "pending-noreplace");
    assert_no_published_candidate_names(&fx);
    join_server(server);
}

#[test]
fn socket_inbox_staging_and_pending_follow_the_shared_group_contract() {
    let fx = Fixture::new("group-contract");
    fx.seed_trusted_state();
    let mut service = started_service(&fx);

    let root = fs::symlink_metadata(&fx.staging_root).unwrap();
    assert_eq!(root.mode() & 0o777, 0o750);
    assert_eq!(root.uid(), current_owner().0);
    assert_eq!(root.gid(), current_owner().1);
    assert_eq!(
        root.mode() & 0o020,
        0,
        "staging root must not be group-writable"
    );

    let socket = fs::symlink_metadata(&fx.socket_path).unwrap();
    assert!(socket.file_type().is_socket());
    assert_eq!(socket.mode() & 0o777, 0o660);
    assert_eq!(socket.uid(), current_owner().0);
    assert_eq!(socket.gid(), current_owner().1);
    assert_eq!(socket.mode() & 0o007, 0);

    let pending = fs::symlink_metadata(&fx.pending_dir).unwrap();
    assert!(pending.is_dir());
    assert_eq!(pending.mode() & 0o777, 0o700);
    assert_eq!((pending.uid(), pending.gid()), current_owner());

    let server = thread::spawn(move || -> Result<(), PublisherError> {
        for _ in 0..2 {
            service.serve_one()?;
        }
        Ok(())
    });
    let client = PublisherClient::new(fx.socket_path.clone());
    let session = client.begin(&fx.envelope).expect("admission");
    let inbox = fs::symlink_metadata(&fx.inbox_dir).unwrap();
    assert!(inbox.is_dir());
    assert_eq!(inbox.mode() & 0o777, 0o770);
    assert_eq!(inbox.uid(), current_owner().0);
    assert_eq!(inbox.gid(), current_owner().1);
    assert_eq!(inbox.mode() & 0o007, 0);
    let err = client.finish(session, false).expect_err("failed transfer");
    assert_eq!(err.stage(), PublisherStage::Transfer, "{err}");
    assert!(!fx.inbox_dir.exists());
    assert_trusted_state_untouched(&fx, "group-contract");
    assert_no_published_candidate_names(&fx);
    join_server(server);
}

#[test]
fn response_write_failure_rolls_back_newly_admitted_session() {
    let fx = Fixture::new("write-failure");
    fx.seed_trusted_state();
    let calls = Arc::new(AtomicUsize::new(0));
    let mut service = PublisherService::start(
        fx.config(),
        SlowProbe {
            snapshot: fx.snapshot(),
            delay: Duration::from_millis(60),
            calls: Arc::clone(&calls),
        },
    )
    .unwrap();
    let server = thread::spawn(move || -> Result<(), PublisherError> {
        for _ in 0..3 {
            service.serve_one()?;
        }
        Ok(())
    });

    // Send a begin request and disconnect once dispatch is underway so the
    // server's response write fails after admission succeeded.
    let mut raw = UnixStream::connect(&fx.socket_path).unwrap();
    raw.write_all(&framed(&raw_begin_body(&fx.envelope)))
        .unwrap();
    wait_until(|| calls.load(Ordering::SeqCst) >= 1);
    drop(raw);

    let client = PublisherClient::new(fx.socket_path.clone());
    let session = client
        .begin(&fx.envelope)
        .expect("failed response write must release admission for the next session");
    fx.write_inbox_artifacts();
    let verified = client.finish(session, true).expect("subsequent session");
    assert_eq!(verified.envelope_sha256(), envelope_sha256(&fx.envelope));
    assert!(!fx.inbox_dir.exists());
    assert_trusted_state_untouched(&fx, "write-failure");
    assert_no_published_candidate_names(&fx);
    join_server(server);
}

#[test]
fn recovers_stale_handoff_socket_on_restart() {
    let fx = Fixture::new("stale-socket");
    fx.seed_trusted_state();
    {
        let stale = std::os::unix::net::UnixListener::bind(&fx.socket_path).unwrap();
        drop(stale);
    }
    assert!(
        fs::symlink_metadata(&fx.socket_path)
            .unwrap()
            .file_type()
            .is_socket(),
        "test setup must leave a stale socket path"
    );
    let service = started_service(&fx);
    let meta = fs::symlink_metadata(&fx.socket_path).unwrap();
    assert!(meta.file_type().is_socket());
    assert_eq!(meta.mode() & 0o777, 0o660);
    assert_eq!(meta.uid(), current_owner().0);
    assert_eq!(meta.gid(), current_owner().1);
    drop(service);
    assert!(!fx.socket_path.exists());
}

#[test]
fn refuses_non_socket_or_symlink_handoff_paths_without_replacing_them() {
    // Regular file at the socket path.
    let fx_file = Fixture::new("socket-file");
    fs::write(&fx_file.socket_path, b"not a socket").unwrap();
    let err = PublisherService::start(
        fx_file.config(),
        FakeProbe {
            snapshot: fx_file.snapshot(),
        },
    )
    .err()
    .expect("non-socket handoff path must be refused");
    assert_eq!(err.stage(), PublisherStage::Handoff, "{err}");
    assert_eq!(fs::read(&fx_file.socket_path).unwrap(), b"not a socket");
    assert!(!fx_file.socket_path.is_dir());

    // Directory at the socket path.
    let fx_dir = Fixture::new("socket-dir");
    fs::create_dir(&fx_dir.socket_path).unwrap();
    let err = PublisherService::start(
        fx_dir.config(),
        FakeProbe {
            snapshot: fx_dir.snapshot(),
        },
    )
    .err()
    .expect("directory handoff path must be refused");
    assert_eq!(err.stage(), PublisherStage::Handoff, "{err}");
    assert!(fx_dir.socket_path.is_dir());

    // Symlink at the socket path pointing at an existing file.
    let fx_link = Fixture::new("socket-link");
    let target = fx_link.dir.join("socket-link-target");
    fs::write(&target, b"symlink target").unwrap();
    symlink(&target, &fx_link.socket_path).unwrap();
    let err = PublisherService::start(
        fx_link.config(),
        FakeProbe {
            snapshot: fx_link.snapshot(),
        },
    )
    .err()
    .expect("symlink handoff path must be refused");
    assert_eq!(err.stage(), PublisherStage::Handoff, "{err}");
    assert!(
        fs::symlink_metadata(&fx_link.socket_path)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read(&target).unwrap(), b"symlink target");
}

#[test]
fn disallowed_peer_is_rejected_without_reading_a_request() {
    let fx = Fixture::new("peer-immediate");
    fx.seed_trusted_state();
    let mut config = fx.config();
    config.allowed_client_uids = vec![other_uid()];
    let mut service = PublisherService::start(
        config,
        FakeProbe {
            snapshot: fx.snapshot(),
        },
    )
    .unwrap();
    let handle = thread::spawn(move || -> Result<(), PublisherError> {
        service.serve_one()?;
        Ok(())
    });

    let mut stream = UnixStream::connect(&fx.socket_path).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_millis(800)))
        .unwrap();
    let started = Instant::now();
    // Send nothing: a disallowed peer must receive an error frame immediately
    // instead of holding the single-threaded publisher in a request read.
    let mut header = [0u8; 4];
    stream
        .read_exact(&mut header)
        .expect("disallowed peer must receive an immediate error response");
    let length = u32::from_be_bytes(header) as usize;
    assert!(length > 0 && length <= 8192);
    let mut body = vec![0u8; length];
    stream.read_exact(&mut body).unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "disallowed peer rejection must not wait for the request timeout"
    );
    assert_eq!(body[0], 1, "expected an error response frame");
    let stage_len = body[1] as usize;
    let stage = String::from_utf8(body[2..2 + stage_len].to_vec()).unwrap();
    let reason_len =
        u32::from_be_bytes(body[2 + stage_len..6 + stage_len].try_into().unwrap()) as usize;
    let reason = String::from_utf8(body[6 + stage_len..].to_vec()).unwrap();
    assert_eq!(stage, "handoff", "{reason}");
    assert!(
        reason.contains("peer") || reason.contains("allowed") || reason.contains("client"),
        "{reason}"
    );
    assert_eq!(body.len(), 6 + stage_len + reason_len);
    assert!(!fx.inbox_dir.exists());
    assert_pending_empty(&fx, "peer-immediate");
    assert_trusted_state_untouched(&fx, "peer-immediate");
    assert_no_published_candidate_names(&fx);
    join_server(handle);
    assert!(!fx.socket_path.exists());
}

#[test]
fn config_rejects_symlinked_inbox_or_socket_parent_components() {
    let fx = Fixture::new("config-symlink-paths");
    let outside = fx.dir.join("outside-link-target");
    fs::create_dir_all(&outside).unwrap();
    let link = fx.staging_root.join("link-parent");
    symlink(&outside, &link).unwrap();

    let mut cfg = fx.config();
    cfg.admission.inbox_dir = link.join("incoming");
    let err = cfg.validate().unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Config, "{err}");
    assert!(
        err.to_string().contains("symlink"),
        "inbox symlink component must be refused: {err}"
    );
    assert!(!outside.join("incoming").exists());

    let mut cfg = fx.config();
    cfg.handoff_socket = link.join("publisher.sock");
    let err = cfg.validate().unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Config, "{err}");
    assert!(
        err.to_string().contains("symlink"),
        "socket symlink component must be refused: {err}"
    );
    assert!(!outside.join("publisher.sock").exists());

    let outside_socket_dir = fx.dir.join("outside-socket-dir");
    fs::create_dir_all(&outside_socket_dir).unwrap();
    let socket_link = fx.dir.join("socket-link-parent");
    symlink(&outside_socket_dir, &socket_link).unwrap();
    let mut cfg = fx.config();
    cfg.handoff_socket = socket_link.join("publisher.sock");
    let err = cfg.validate().unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Config, "{err}");
    assert!(
        err.to_string().contains("symlink"),
        "socket symlink parent must be refused: {err}"
    );
    assert!(!outside_socket_dir.join("publisher.sock").exists());

    fs::remove_file(&socket_link).unwrap();
    fs::remove_dir_all(&outside_socket_dir).unwrap();
    fs::remove_file(&link).unwrap();
    fs::remove_dir_all(&outside).unwrap();
}

fn read_framed_request(stream: &mut UnixStream) -> Vec<u8> {
    let mut header = [0u8; 4];
    stream.read_exact(&mut header).unwrap();
    let length = u32::from_be_bytes(header) as usize;
    let mut body = vec![0u8; length];
    stream.read_exact(&mut body).unwrap();
    body
}

fn write_finish_ok(stream: &mut UnixStream, digest: [u8; 32]) -> std::io::Result<()> {
    let mut body = Vec::with_capacity(2 + 32);
    body.push(0);
    body.push(2);
    body.extend_from_slice(&digest);
    stream.write_all(&framed(&body))?;
    stream.flush()
}

#[test]
fn finish_waits_with_default_verification_timeout_not_short_request_timeout() {
    assert!(
        DEFAULT_FINISH_RESPONSE_TIMEOUT > Duration::from_secs(5),
        "finish response timeout must exceed the old fixed 5s request timeout"
    );
    let default_client = PublisherClient::new(PathBuf::from("/nonexistent.sock"));
    assert_eq!(
        default_client.finish_response_timeout(),
        DEFAULT_FINISH_RESPONSE_TIMEOUT
    );

    let dir = TestDir::new("ft-default");
    let socket = dir.join("a.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let session = SessionId::from_bytes([0x42; 16]);
    let digest = [0xab; 32];
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let body = read_framed_request(&mut stream);
        assert_eq!(body[0], 1);
        assert_eq!(body[1], 2);
        assert_eq!(&body[2..18], &[0x42; 16]);
        assert_eq!(body[18], 1);
        thread::sleep(Duration::from_millis(250));
        write_finish_ok(&mut stream, digest).unwrap();
    });

    let client = PublisherClient::new(socket).with_request_timeout(Duration::from_millis(40));
    let pending = client
        .finish(session, true)
        .expect("finish must wait past the short request timeout for verification");
    assert_eq!(pending.envelope_sha256().to_hex(), "ab".repeat(32));
    server.join().unwrap();
}

#[test]
fn finish_response_timeout_is_configurable_and_bounded() {
    let dir = TestDir::new("ft-cfg");
    let socket = dir.join("a.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let session = SessionId::from_bytes([0x43; 16]);
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = read_framed_request(&mut stream);
        thread::sleep(Duration::from_millis(250));
        write_finish_ok(&mut stream, [0xcd; 32]).unwrap();
    });
    let client = PublisherClient::new(socket)
        .with_request_timeout(Duration::from_millis(40))
        .with_finish_response_timeout(Duration::from_millis(800));
    assert_eq!(client.finish_response_timeout(), Duration::from_millis(800));
    let pending = client
        .finish(session, true)
        .expect("configured finish timeout covers the delayed response");
    assert_eq!(pending.envelope_sha256().to_hex(), "cd".repeat(32));
    server.join().unwrap();

    let timeout_socket = dir.join("b.sock");
    let listener = UnixListener::bind(&timeout_socket).unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = read_framed_request(&mut stream);
        thread::sleep(Duration::from_millis(300));
        let _ = write_finish_ok(&mut stream, [0xef; 32]);
    });
    let client = PublisherClient::new(timeout_socket)
        .with_request_timeout(Duration::from_millis(40))
        .with_finish_response_timeout(Duration::from_millis(50));
    let started = Instant::now();
    let err = client
        .finish(session, true)
        .expect_err("finish must time out after the configured bound");
    assert_eq!(err.stage(), PublisherStage::Handoff, "{err}");
    assert!(err.reason().contains("timed out"), "{err}");
    assert!(started.elapsed() < Duration::from_secs(2), "{err}");
    server.join().unwrap();
}
