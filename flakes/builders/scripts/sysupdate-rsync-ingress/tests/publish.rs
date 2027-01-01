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

use sysupdate_rsync_ingress::admission::{
    AdmissionConfig, AdmissionController, AdmissionError, AdmissionStage, VolumeProbe,
    VolumeSnapshot,
};
use sysupdate_rsync_ingress::publish::{
    DEFAULT_FINISH_RESPONSE_TIMEOUT, MAX_HANDOFF_REQUEST_BYTES, PublisherClient, PublisherConfig,
    PublisherError, PublisherService, PublisherStage, SessionId,
};
use sysupdate_rsync_ingress::release::{
    ArtifactKind, ReleaseManifest, Sha256Digest, envelope_sha256, sign_envelope,
};

const TARGET: &str = "hephaestus";
const VERSION: &str = "26.11.20261204.a9fa3df";
const RUNNING_VERSION: &str = "26.11.20261001.0000000";
const ACCEPTED_VERSION: &str = "26.11.20261101.0000000";
const HIGHER_VERSION: &str = "26.11.20261205.0000000";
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

fn artifact_names_for(version: &str) -> [String; 3] {
    [
        format!("nixos_{version}_{DATA_UUID}.root.zst"),
        format!("nixos_{version}_{HASH_UUID}.verity.zst"),
        format!("nixos_{version}.efi.zst"),
    ]
}

fn artifact_names() -> [String; 3] {
    artifact_names_for(VERSION)
}

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn happy_comparator_script(log: Option<&Path>) -> String {
    let log_line = match log {
        Some(path) => format!("printf '%s\\n' \"$*\" >> '{}'\n", path.display()),
        None => String::new(),
    };
    format!(
        "#!/bin/sh\n\
         [ \"$#\" -eq 4 ] && [ \"$1\" = \"compare-versions\" ] || exit 2\n\
         a=\"$2\"; op=\"$3\"; b=\"$4\"\n\
         {log_line}\
\
         res=$(awk -v a=\"$a\" -v b=\"$b\" 'BEGIN {{ if (a == b) print \"eq\"; else if (a > b) print \"gt\"; else print \"lt\" }}')\n\
         case \"$op:$res\" in\n\
           gt:gt|ge:gt|ge:eq|lt:lt|le:lt|le:eq|eq:eq|ne:gt|ne:lt) exit 0 ;;\n\
           *) exit 1 ;;\n\
         esac\n"
    )
}

fn write_fake_program(dir: &TestDir, name: &str, contents: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, contents).unwrap();
    set_mode(&path, 0o755);
    path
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
    systemd_analyze: PathBuf,
    comparator_log: PathBuf,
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
        let comparator_log = dir.join("systemd-analyze.log");
        let systemd_analyze = write_fake_program(
            &dir,
            "systemd-analyze",
            &happy_comparator_script(Some(&comparator_log)),
        );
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
            systemd_analyze,
            comparator_log,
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
            ready_dir: self.ready_dir.clone(),
            accepted_dir: self.accepted_dir.clone(),
            handoff_socket: self.socket_path.clone(),
            socket_gid: current_owner().1,
            allowed_client_uids: vec![current_owner().0],
            session_timeout: Duration::from_secs(30),
            running_version: RUNNING_VERSION.to_owned(),
            systemd_analyze: self.systemd_analyze.clone(),
        }
    }

    fn receipt_path(&self, version: &str) -> PathBuf {
        self.accepted_dir.join(format!("{version}.der"))
    }

    fn snapshot(&self) -> VolumeSnapshot {
        VolumeSnapshot {
            mount_point: self.staging_root.clone(),
            device_id: 42,
            filesystem: "ext4".to_owned(),
            block_size: 4096,
            total_bytes: 10_000_000,
            available_bytes: 10_000_000,
            filesystem_total_bytes: 10_000_000,
            filesystem_available_bytes: 10_000_000,
            project_quota: None,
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
        set_mode(&self.ready_dir, 0o750);
        fs::write(self.ready_dir.join("nixos_old.efi.zst"), b"old-ready").unwrap();
        fs::create_dir_all(&self.accepted_dir).unwrap();
        set_mode(&self.accepted_dir, 0o750);
        let receipt = self.receipt_path(ACCEPTED_VERSION);
        fs::write(&receipt, b"old-receipt").unwrap();
        set_mode(&receipt, 0o440);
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

fn started_service_with_config(
    fx: &Fixture,
    config: PublisherConfig,
) -> PublisherService<FakeProbe> {
    PublisherService::start(
        config,
        FakeProbe {
            snapshot: fx.snapshot(),
        },
    )
    .expect("start publisher service")
}

fn started_service(fx: &Fixture) -> PublisherService<FakeProbe> {
    started_service_with_config(fx, fx.config())
}

fn spawn_serving_with_config(
    fx: &Fixture,
    config: PublisherConfig,
    requests: usize,
) -> JoinHandle<Result<(), PublisherError>> {
    let mut service = started_service_with_config(fx, config);
    thread::spawn(move || {
        for _ in 0..requests {
            service.serve_one()?;
        }
        Ok(())
    })
}

fn spawn_serving(fx: &Fixture, requests: usize) -> JoinHandle<Result<(), PublisherError>> {
    spawn_serving_with_config(fx, fx.config(), requests)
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
        fs::read(fx.receipt_path(ACCEPTED_VERSION)).unwrap(),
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

fn assert_dir_contract(path: &Path) {
    let metadata = fs::symlink_metadata(path).unwrap();
    assert!(metadata.is_dir() && !metadata.file_type().is_symlink());
    assert_eq!(metadata.mode() & 0o777, 0o750);
    assert_eq!(metadata.uid(), current_owner().0);
    assert_eq!(metadata.gid(), current_owner().1);
}

fn assert_ready_artifacts(fx: &Fixture, manifest: &ReleaseManifest, artifact_bytes: &[Vec<u8>; 3]) {
    for (index, artifact) in manifest.artifacts().iter().enumerate() {
        let path = fx.ready_dir.join(artifact.basename());
        let metadata = fs::symlink_metadata(&path).unwrap();
        assert!(metadata.is_file() && !metadata.file_type().is_symlink());
        assert_eq!(metadata.uid(), current_owner().0);
        assert_eq!(
            metadata.mode() & 0o022,
            0,
            "ready name must not be writable by group or other"
        );
        assert_eq!(metadata.len(), artifact.length());
        assert_eq!(fs::read(&path).unwrap(), artifact_bytes[index]);
    }
}

fn assert_receipt_contract(fx: &Fixture, version: &str, envelope: &[u8]) {
    let path = fx.receipt_path(version);
    let metadata = fs::symlink_metadata(&path).unwrap();
    assert!(metadata.is_file() && !metadata.file_type().is_symlink());
    assert_eq!(metadata.mode() & 0o777, 0o440);
    assert_eq!(metadata.uid(), current_owner().0);
    assert_eq!(metadata.gid(), current_owner().1);
    assert_eq!(fs::read(&path).unwrap(), envelope);
}

fn ensure_pending_dir(fx: &Fixture) {
    if !fx.pending_dir.exists() {
        fs::create_dir_all(&fx.pending_dir).unwrap();
        set_mode(&fx.pending_dir, 0o700);
    }
}

fn seed_committed_pending(fx: &Fixture, digest: Sha256Digest) {
    let cfg = fx.config();
    ensure_pending_dir(fx);
    let pending = cfg.pending_path(digest);
    fs::create_dir_all(&pending).unwrap();
    set_mode(&pending, 0o700);
    fs::write(cfg.pending_envelope_path(digest), &fx.envelope).unwrap();
    for (index, kind) in ArtifactKind::ALL.into_iter().enumerate() {
        fs::write(
            cfg.pending_artifact_path(digest, kind),
            &fx.artifact_bytes[index],
        )
        .unwrap();
    }
    fs::write(cfg.pending_commit_path(digest), b"").unwrap();
}

fn seed_ready_link(fx: &Fixture, digest: Sha256Digest, kind: ArtifactKind) {
    let cfg = fx.config();
    if !fx.ready_dir.exists() {
        fs::create_dir_all(&fx.ready_dir).unwrap();
        set_mode(&fx.ready_dir, 0o750);
    }
    let index = ArtifactKind::ALL
        .into_iter()
        .position(|candidate| candidate == kind)
        .unwrap();
    let artifact = &fx.manifest.artifacts()[index];
    fs::hard_link(
        cfg.pending_artifact_path(digest, kind),
        fx.ready_dir.join(artifact.basename()),
    )
    .unwrap();
}

fn write_inbox_release(fx: &Fixture, names: &[String; 3], artifact_bytes: &[Vec<u8>; 3]) {
    for index in 0..3 {
        fs::write(fx.inbox_dir.join(&names[index]), &artifact_bytes[index]).unwrap();
    }
}

fn sign_release_with_bytes(
    fx: &Fixture,
    label: &str,
    version: &str,
    artifact_bytes: &[Vec<u8>; 3],
) -> (Vec<u8>, ReleaseManifest, [String; 3]) {
    let source = fx.dir.join(label);
    fs::create_dir_all(&source).unwrap();
    let names = artifact_names_for(version);
    for index in 0..3 {
        fs::write(source.join(&names[index]), &artifact_bytes[index]).unwrap();
    }
    let manifest = ReleaseManifest::from_artifact_files(
        TARGET,
        version,
        &source.join(&names[0]),
        &source.join(&names[1]),
        &source.join(&names[2]),
    )
    .unwrap();
    let envelope = sign_envelope(&manifest, &fx.cert, &fx.key).unwrap();
    (envelope, manifest, names)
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
fn successful_session_publishes_verified_artifacts_and_clears_inbox() {
    let fx = Fixture::new("success");
    let server = spawn_serving(&fx, 2);
    let client = PublisherClient::new(fx.socket_path.clone());

    let session = client.begin(&fx.envelope).expect("signed admission");
    assert!(fx.inbox_dir.is_dir());
    fx.write_inbox_artifacts();

    let published = client.finish(session, true).expect("verified publication");
    let digest = envelope_sha256(&fx.envelope);
    assert_eq!(published.envelope_sha256(), digest);
    assert_eq!(published.version(), VERSION);
    assert_eq!(published.receipt_path(), fx.receipt_path(VERSION));

    assert!(!fx.inbox_dir.exists(), "consumed inbox must be cleared");
    assert_pending_empty(&fx, "success");
    assert_dir_contract(&fx.ready_dir);
    assert_dir_contract(&fx.accepted_dir);
    assert_ready_artifacts(&fx, &fx.manifest, &fx.artifact_bytes);
    assert_receipt_contract(&fx, VERSION, &fx.envelope);
    let ready_entries: Vec<_> = fs::read_dir(&fx.ready_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(
        ready_entries.len(),
        3,
        "only the three verified artifact names may be published: {ready_entries:?}"
    );
    join_server(server);
    assert!(
        !fx.socket_path.exists(),
        "service removes its socket on drop"
    );

    // The comparator received the pinned systemd-analyze OP-mode syntax.
    let comparator_log = fs::read_to_string(&fx.comparator_log).unwrap();
    assert!(
        comparator_log.contains(&format!("compare-versions {VERSION} gt {RUNNING_VERSION}")),
        "unexpected comparator invocation: {comparator_log}"
    );

    // Admission lock was released after post-transfer cleanup; a fresh
    // admission succeeds and its cleanup leaves published state alone.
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
    assert_dir_contract(&fx.ready_dir);
    assert_receipt_contract(&fx, VERSION, &fx.envelope);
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
    // The server may have already rejected the frame and closed its end, in
    // which case macOS reports ENOTCONN for the client write-side shutdown.
    if let Err(error) = stream.shutdown(Shutdown::Write) {
        assert!(
            matches!(
                error.kind(),
                std::io::ErrorKind::NotConnected
                    | std::io::ErrorKind::BrokenPipe
                    | std::io::ErrorKind::ConnectionReset
            ),
            "shutdown raw handoff client write side: {error}"
        );
    }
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
    let published = client.finish(session, true).expect("real finish");
    assert_eq!(published.envelope_sha256(), envelope_sha256(&fx.envelope));
    assert_eq!(published.version(), VERSION);
    assert_eq!(published.receipt_path(), fx.receipt_path(VERSION));
    assert!(!fx.inbox_dir.exists());
    assert_pending_empty(&fx, "session-published");
    assert_ready_artifacts(&fx, &fx.manifest, &fx.artifact_bytes);
    assert_receipt_contract(&fx, VERSION, &fx.envelope);
    let ready_root_before = fs::symlink_metadata(fx.ready_dir.join(&artifact_names()[0]))
        .unwrap()
        .ino();
    let receipt_before = fs::symlink_metadata(fx.receipt_path(VERSION))
        .unwrap()
        .ino();

    // After cleanup, a new session is admitted; failed cleanup still clears
    // without touching the already accepted release.
    let session = client.begin(&fx.envelope).expect("admission after cleanup");
    let err = client.finish(session, false).expect_err("failed transfer");
    assert_eq!(err.stage(), PublisherStage::Transfer, "{err}");
    assert!(!fx.inbox_dir.exists());
    assert_trusted_state_untouched(&fx, "session");
    assert_eq!(
        fs::symlink_metadata(fx.ready_dir.join(&artifact_names()[0]))
            .unwrap()
            .ino(),
        ready_root_before,
        "failed transfer must not replace published ready files"
    );
    assert_eq!(
        fs::symlink_metadata(fx.receipt_path(VERSION))
            .unwrap()
            .ino(),
        receipt_before,
        "failed transfer must not replace the accepted receipt"
    );
    join_server(server);
    assert!(
        !fx.socket_path.exists(),
        "service removes socket on shutdown"
    );
}

#[test]
fn startup_removes_abandoned_inbox_and_uncommitted_pending_without_touching_trusted_state() {
    let fx = Fixture::new("startup");
    fx.seed_trusted_state();

    // Pre-existing uncommitted pending data (no commit marker) and an
    // abandoned unverified inbox.
    let digest = envelope_sha256(&fx.envelope);
    ensure_pending_dir(&fx);
    let pending_uncommitted = fx.config().pending_path(digest);
    fs::create_dir_all(&pending_uncommitted).unwrap();
    set_mode(&pending_uncommitted, 0o700);
    fs::write(pending_uncommitted.join("root"), b"trusted-pending").unwrap();
    let abandoned_staging = fx.pending_dir.join(".incoming-deadbeef-session");
    fs::create_dir(&abandoned_staging).unwrap();
    set_mode(&abandoned_staging, 0o700);
    fs::write(abandoned_staging.join("root"), b"partial-copy").unwrap();

    fs::create_dir(&fx.inbox_dir).unwrap();
    set_mode(&fx.inbox_dir, 0o770);
    fs::write(fx.inbox_dir.join("partial"), b"abandoned").unwrap();

    let service = started_service(&fx);

    assert!(!fx.inbox_dir.exists(), "abandoned inbox must be removed");
    assert!(
        !abandoned_staging.exists(),
        "abandoned uncommitted pending staging must be removed"
    );
    assert!(
        !pending_uncommitted.exists(),
        "uncommitted pending record without a commit marker must be removed"
    );
    assert_pending_empty(&fx, "startup");
    assert_trusted_state_untouched(&fx, "startup");
    assert_no_published_candidate_names(&fx);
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
    let server = spawn_serving(&fx, 2);
    let client = PublisherClient::new(fx.socket_path.clone());
    let digest = envelope_sha256(&fx.envelope);
    let cfg = fx.config();

    // An existing pending record that is neither replayed nor accepted must
    // never be replaced by a new staging commit.
    ensure_pending_dir(&fx);
    let existing = cfg.pending_path(digest);
    fs::create_dir(&existing).unwrap();
    set_mode(&existing, 0o700);
    fs::write(existing.join("root"), b"existing-pending").unwrap();

    let session = client.begin(&fx.envelope).expect("begin");
    fx.write_inbox_artifacts();
    let err = client
        .finish(session, true)
        .expect_err("existing pending record must not be replaced");
    assert_eq!(err.stage(), PublisherStage::Pending, "{err}");
    assert!(
        err.to_string().contains("exists") || err.to_string().contains("replace"),
        "{err}"
    );
    assert_eq!(
        fs::read(existing.join("root")).unwrap(),
        b"existing-pending"
    );
    assert!(!cfg.pending_commit_path(digest).exists());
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
    assert_dir_contract(&fx.ready_dir);
    assert_dir_contract(&fx.accepted_dir);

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
    let published = client.finish(session, true).expect("subsequent session");
    assert_eq!(published.envelope_sha256(), envelope_sha256(&fx.envelope));
    assert_eq!(published.version(), VERSION);
    assert!(!fx.inbox_dir.exists());
    assert_pending_empty(&fx, "write-failure");
    assert_ready_artifacts(&fx, &fx.manifest, &fx.artifact_bytes);
    assert_receipt_contract(&fx, VERSION, &fx.envelope);
    assert_trusted_state_untouched(&fx, "write-failure");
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
    // A disallowed peer can be rejected and disconnected before this thread
    // sets the read timeout; macOS then reports ENOTCONN or EINVAL from
    // SO_RCVTIMEO, while the error frame is still queued for reading.
    if let Err(error) = stream.set_read_timeout(Some(Duration::from_secs(2))) {
        assert!(
            matches!(
                error.kind(),
                std::io::ErrorKind::NotConnected | std::io::ErrorKind::InvalidInput
            ),
            "set disallowed peer read timeout: {error}"
        );
    }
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

fn assert_config_rejected(fx: &Fixture, label: &str, mutate: impl FnOnce(&mut PublisherConfig)) {
    let mut cfg = fx.config();
    mutate(&mut cfg);
    let err = cfg.validate().unwrap_err();
    assert_eq!(err.stage(), PublisherStage::Config, "{label}: {err}");
}

#[test]
fn config_rejects_unsafe_ready_accepted_paths_and_comparator() {
    let fx = Fixture::new("config-state");
    assert!(fx.config().validate().is_ok());

    let outside = fx.dir.join("outside-state");
    assert_config_rejected(&fx, "ready outside root", |cfg| {
        cfg.ready_dir = outside.clone()
    });
    assert_config_rejected(&fx, "accepted outside root", |cfg| {
        cfg.accepted_dir = outside.clone()
    });
    assert_config_rejected(&fx, "ready equals inbox", |cfg| {
        cfg.ready_dir = fx.inbox_dir.clone()
    });
    assert_config_rejected(&fx, "accepted equals pending", |cfg| {
        cfg.accepted_dir = fx.pending_dir.clone()
    });
    assert_config_rejected(&fx, "accepted equals ready", |cfg| {
        cfg.accepted_dir = cfg.ready_dir.clone()
    });
    assert_config_rejected(&fx, "socket inside ready", |cfg| {
        cfg.handoff_socket = cfg.ready_dir.join("publisher.sock")
    });
    assert_config_rejected(&fx, "socket inside accepted", |cfg| {
        cfg.handoff_socket = cfg.accepted_dir.join("publisher.sock")
    });
    assert_config_rejected(&fx, "invalid running version", |cfg| {
        cfg.running_version = "bad version".to_owned()
    });
    assert_config_rejected(&fx, "empty running version", |cfg| {
        cfg.running_version = String::new()
    });
    assert_config_rejected(&fx, "relative comparator", |cfg| {
        cfg.systemd_analyze = PathBuf::from("bin/systemd-analyze")
    });
    assert_config_rejected(&fx, "comparator parent component", |cfg| {
        cfg.systemd_analyze = fx.dir.join("..").join("systemd-analyze")
    });

    let outside_dir = fx.dir.join("outside-state-target");
    fs::create_dir_all(&outside_dir).unwrap();
    let link = fx.staging_root.join("state-link");
    symlink(&outside_dir, &link).unwrap();
    assert_config_rejected(&fx, "ready symlink component", |cfg| {
        cfg.ready_dir = link.join("ready")
    });
    assert_config_rejected(&fx, "accepted symlink component", |cfg| {
        cfg.accepted_dir = link.join("accepted")
    });
    let err = {
        let mut cfg = fx.config();
        cfg.ready_dir = link.join("ready");
        cfg.validate().unwrap_err()
    };
    assert!(err.to_string().contains("symlink"), "{err}");
    assert!(!outside_dir.join("ready").exists());
    assert!(!outside_dir.join("accepted").exists());
    fs::remove_file(&link).unwrap();
    fs::remove_dir_all(&outside_dir).unwrap();

    let fx_ready = Fixture::new("state-ready-mode");
    fs::create_dir_all(&fx_ready.ready_dir).unwrap();
    set_mode(&fx_ready.ready_dir, 0o755);
    let err = PublisherService::start(
        fx_ready.config(),
        FakeProbe {
            snapshot: fx_ready.snapshot(),
        },
    )
    .err()
    .expect("unsafe ready directory permissions must be refused");
    assert_eq!(err.stage(), PublisherStage::Publication, "{err}");
    assert!(!fx_ready.socket_path.exists());

    let fx_accepted = Fixture::new("state-accepted-mode");
    fs::create_dir_all(&fx_accepted.ready_dir).unwrap();
    set_mode(&fx_accepted.ready_dir, 0o750);
    fs::create_dir_all(&fx_accepted.accepted_dir).unwrap();
    set_mode(&fx_accepted.accepted_dir, 0o755);
    let err = PublisherService::start(
        fx_accepted.config(),
        FakeProbe {
            snapshot: fx_accepted.snapshot(),
        },
    )
    .err()
    .expect("unsafe accepted directory permissions must be refused");
    assert_eq!(err.stage(), PublisherStage::Receipt, "{err}");
    assert!(!fx_accepted.socket_path.exists());
}

#[test]
fn rejects_stale_or_equal_running_version_before_publication() {
    for (label, running) in [("equal", VERSION), ("stale", HIGHER_VERSION)] {
        let fx = Fixture::new(&format!("running-{label}"));
        fx.seed_trusted_state();
        let mut cfg = fx.config();
        cfg.running_version = running.to_owned();
        let server = spawn_serving_with_config(&fx, cfg, 2);
        let client = PublisherClient::new(fx.socket_path.clone());
        let session = client.begin(&fx.envelope).expect("admission");
        fx.write_inbox_artifacts();
        let err = client
            .finish(session, true)
            .expect_err("stale or equal running version must be refused");
        assert_eq!(err.stage(), PublisherStage::Version, "{label}: {err}");
        assert!(err.reason().contains(VERSION), "{label}: {err}");
        assert!(
            err.reason().contains("running") || err.reason().contains("newer"),
            "{label}: {err}"
        );
        assert!(!fx.inbox_dir.exists());
        assert_pending_empty(&fx, label);
        assert_trusted_state_untouched(&fx, label);
        assert_no_published_candidate_names(&fx);
        join_server(server);
    }
}

#[test]
fn enforces_highest_accepted_version_floor_before_publication() {
    let fx = Fixture::new("accepted-floor");
    fx.seed_trusted_state();
    let higher_receipt = fx.receipt_path(HIGHER_VERSION);
    fs::write(&higher_receipt, b"higher-receipt").unwrap();
    set_mode(&higher_receipt, 0o440);

    let server = spawn_serving(&fx, 2);
    let client = PublisherClient::new(fx.socket_path.clone());
    let session = client.begin(&fx.envelope).expect("admission");
    fx.write_inbox_artifacts();
    let err = client
        .finish(session, true)
        .expect_err("candidate below highest accepted version must be refused");
    assert_eq!(err.stage(), PublisherStage::Version, "{err}");
    assert!(err.reason().contains(VERSION), "{err}");
    assert!(err.reason().contains(HIGHER_VERSION), "{err}");
    assert!(
        err.reason().contains("accepted") || err.reason().contains("newer"),
        "{err}"
    );
    assert!(!fx.inbox_dir.exists());
    assert_pending_empty(&fx, "accepted-floor");
    assert_eq!(fs::read(&higher_receipt).unwrap(), b"higher-receipt");
    assert_trusted_state_untouched(&fx, "accepted-floor");
    assert_no_published_candidate_names(&fx);
    join_server(server);
}

#[test]
fn exact_replay_returns_earlier_receipt_without_replacing_files() {
    let fx = Fixture::new("replay");
    let server = spawn_serving(&fx, 2);
    let client = PublisherClient::new(fx.socket_path.clone());
    let session = client.begin(&fx.envelope).expect("first admission");
    fx.write_inbox_artifacts();
    let first = client.finish(session, true).expect("first publication");
    assert_eq!(first.version(), VERSION);
    assert_eq!(first.envelope_sha256(), envelope_sha256(&fx.envelope));
    assert_eq!(first.receipt_path(), fx.receipt_path(VERSION));
    let ready_names = artifact_names();
    let ready_inodes: Vec<u64> = ready_names
        .iter()
        .map(|name| fs::symlink_metadata(fx.ready_dir.join(name)).unwrap().ino())
        .collect();
    let receipt_ino = fs::symlink_metadata(fx.receipt_path(VERSION))
        .unwrap()
        .ino();
    join_server(server);

    // Replay the exact envelope after the running version has moved past it:
    // the earlier receipt must still be returned without replacing any file.
    let mut cfg = fx.config();
    cfg.running_version = HIGHER_VERSION.to_owned();
    let server = spawn_serving_with_config(&fx, cfg, 2);
    let client = PublisherClient::new(fx.socket_path.clone());
    let session = client.begin(&fx.envelope).expect("replay admission");
    fx.write_inbox_artifacts();
    let replay = client
        .finish(session, true)
        .expect("exact replay must return the earlier receipt");
    assert_eq!(replay.envelope_sha256(), first.envelope_sha256());
    assert_eq!(replay.version(), VERSION);
    assert_eq!(replay.receipt_path(), first.receipt_path());
    assert!(!fx.inbox_dir.exists());
    assert_pending_empty(&fx, "replay");
    assert_ready_artifacts(&fx, &fx.manifest, &fx.artifact_bytes);
    assert_receipt_contract(&fx, VERSION, &fx.envelope);
    for (name, inode) in ready_names.iter().zip(ready_inodes) {
        assert_eq!(
            fs::symlink_metadata(fx.ready_dir.join(name)).unwrap().ino(),
            inode,
            "replay must not replace ready {name}"
        );
    }
    assert_eq!(
        fs::symlink_metadata(fx.receipt_path(VERSION))
            .unwrap()
            .ino(),
        receipt_ino,
        "replay must not replace the accepted receipt"
    );
    let accepted_entries: Vec<_> = fs::read_dir(&fx.accepted_dir).unwrap().collect();
    assert_eq!(accepted_entries.len(), 1);
    join_server(server);
}

#[test]
fn same_version_with_different_envelope_conflicts_without_touching_accepted() {
    let fx = Fixture::new("same-version-conflict");
    let server = spawn_serving(&fx, 4);
    let client = PublisherClient::new(fx.socket_path.clone());
    let session = client.begin(&fx.envelope).expect("first admission");
    fx.write_inbox_artifacts();
    client.finish(session, true).expect("first publication");
    let ready_names = artifact_names();
    let ready_inodes: Vec<u64> = ready_names
        .iter()
        .map(|name| fs::symlink_metadata(fx.ready_dir.join(name)).unwrap().ino())
        .collect();
    let receipt_bytes = fs::read(fx.receipt_path(VERSION)).unwrap();
    let receipt_ino = fs::symlink_metadata(fx.receipt_path(VERSION))
        .unwrap()
        .ino();

    let alt_bytes = [
        b"alternate root bytes".to_vec(),
        b"alternate verity bytes".to_vec(),
        b"alternate uki bytes".to_vec(),
    ];
    let (alt_envelope, _alt_manifest, alt_names) =
        sign_release_with_bytes(&fx, "alt-source", VERSION, &alt_bytes);
    let session = client
        .begin(&alt_envelope)
        .expect("alternate envelope admission");
    write_inbox_release(&fx, &alt_names, &alt_bytes);
    let err = client
        .finish(session, true)
        .expect_err("different envelope for an accepted version must conflict");
    assert_eq!(err.stage(), PublisherStage::Receipt, "{err}");
    assert!(err.reason().contains(VERSION), "{err}");
    assert!(
        err.reason().contains("conflict") || err.reason().contains("accepted"),
        "{err}"
    );
    assert!(!err.reason().contains("alternate"), "{err}");
    assert!(!fx.inbox_dir.exists());
    assert_pending_empty(&fx, "same-version-conflict");
    assert_eq!(fs::read(fx.receipt_path(VERSION)).unwrap(), receipt_bytes);
    assert_eq!(
        fs::symlink_metadata(fx.receipt_path(VERSION))
            .unwrap()
            .ino(),
        receipt_ino
    );
    for (index, name) in ready_names.iter().enumerate() {
        assert_eq!(
            fs::read(fx.ready_dir.join(name)).unwrap(),
            fx.artifact_bytes[index]
        );
        assert_eq!(
            fs::symlink_metadata(fx.ready_dir.join(name)).unwrap().ino(),
            ready_inodes[index]
        );
    }
    join_server(server);
}

#[test]
fn comparator_failures_fail_closed_without_publication() {
    let cases = [
        ("cmp-exit", "#!/bin/sh\nexit 9\n"),
        ("cmp-output", "#!/bin/sh\necho ambiguous\nexit 0\n"),
        ("cmp-false", "#!/bin/sh\nexit 1\n"),
    ];
    for (label, script) in cases {
        let fx = Fixture::new(label);
        fx.seed_trusted_state();
        let program = write_fake_program(&fx.dir, "fake-systemd-analyze", script);
        let mut cfg = fx.config();
        cfg.systemd_analyze = program;
        let server = spawn_serving_with_config(&fx, cfg, 2);
        let client = PublisherClient::new(fx.socket_path.clone());
        let session = client.begin(&fx.envelope).expect("admission");
        fx.write_inbox_artifacts();
        let err = client
            .finish(session, true)
            .expect_err("broken version comparator must fail closed");
        assert_eq!(err.stage(), PublisherStage::Version, "{label}: {err}");
        assert!(err.reason().contains(VERSION), "{label}: {err}");
        assert!(!fx.inbox_dir.exists(), "{label}: inbox must be cleared");
        assert_pending_empty(&fx, label);
        assert_trusted_state_untouched(&fx, label);
        assert_no_published_candidate_names(&fx);
        join_server(server);
    }

    let fx = Fixture::new("cmp-missing");
    fx.seed_trusted_state();
    let mut cfg = fx.config();
    cfg.systemd_analyze = fx.dir.join("missing-systemd-analyze");
    let server = spawn_serving_with_config(&fx, cfg, 2);
    let client = PublisherClient::new(fx.socket_path.clone());
    let session = client.begin(&fx.envelope).expect("admission");
    fx.write_inbox_artifacts();
    let err = client
        .finish(session, true)
        .expect_err("missing comparator must fail closed");
    assert_eq!(err.stage(), PublisherStage::Version, "{err}");
    assert!(err.reason().contains(VERSION), "{err}");
    assert!(!fx.inbox_dir.exists());
    assert_pending_empty(&fx, "cmp-missing");
    assert_trusted_state_untouched(&fx, "cmp-missing");
    assert_no_published_candidate_names(&fx);
    join_server(server);
}

#[test]
fn publish_fails_closed_on_conflicting_ready_name_and_restart_recovery_refuses() {
    let fx = Fixture::new("ready-conflict");
    fx.seed_trusted_state();
    let names = artifact_names();
    let conflict = fx.ready_dir.join(&names[2]);
    fs::write(&conflict, b"conflicting-ready-name").unwrap();
    set_mode(&conflict, 0o600);

    let server = spawn_serving(&fx, 2);
    let client = PublisherClient::new(fx.socket_path.clone());
    let session = client.begin(&fx.envelope).expect("admission");
    fx.write_inbox_artifacts();
    let err = client
        .finish(session, true)
        .expect_err("conflicting ready name must fail closed");
    assert_eq!(err.stage(), PublisherStage::Publication, "{err}");
    assert!(err.reason().contains(VERSION), "{err}");
    assert!(
        err.reason().contains("ready") || err.reason().contains("conflict"),
        "{err}"
    );
    assert_eq!(fs::read(&conflict).unwrap(), b"conflicting-ready-name");
    assert!(!fx.ready_dir.join(&names[0]).exists());
    assert!(!fx.ready_dir.join(&names[1]).exists());
    assert!(!fx.receipt_path(VERSION).exists());
    let digest = envelope_sha256(&fx.envelope);
    assert!(fx.config().pending_path(digest).is_dir());
    assert!(fx.config().pending_commit_path(digest).is_file());
    assert!(!fx.inbox_dir.exists());
    assert_trusted_state_untouched(&fx, "ready-conflict");
    join_server(server);

    let err = PublisherService::start(
        fx.config(),
        FakeProbe {
            snapshot: fx.snapshot(),
        },
    )
    .err()
    .expect("restart recovery must fail closed on the conflict");
    assert_eq!(err.stage(), PublisherStage::Recovery, "{err}");
    assert!(err.reason().contains(VERSION), "{err}");
    assert_eq!(fs::read(&conflict).unwrap(), b"conflicting-ready-name");
    assert!(!fx.ready_dir.join(&names[0]).exists());
    assert!(!fx.receipt_path(VERSION).exists());
    assert!(fx.config().pending_path(digest).is_dir());
    assert_trusted_state_untouched(&fx, "ready-conflict");
    assert!(!fx.socket_path.exists());
}

#[test]
fn startup_recovers_committed_pending_after_marker_before_receipt() {
    let fx = Fixture::new("recover-partial");
    fx.seed_trusted_state();
    let digest = envelope_sha256(&fx.envelope);
    seed_committed_pending(&fx, digest);
    seed_ready_link(&fx, digest, ArtifactKind::Root);
    seed_ready_link(&fx, digest, ArtifactKind::Verity);
    let names = artifact_names();
    let root_ino = fs::symlink_metadata(fx.ready_dir.join(&names[0]))
        .unwrap()
        .ino();
    let verity_ino = fs::symlink_metadata(fx.ready_dir.join(&names[1]))
        .unwrap()
        .ino();
    assert!(!fx.ready_dir.join(&names[2]).exists());
    assert!(!fx.receipt_path(VERSION).exists());

    let service = started_service(&fx);
    assert_pending_empty(&fx, "recover-partial");
    assert_ready_artifacts(&fx, &fx.manifest, &fx.artifact_bytes);
    assert_receipt_contract(&fx, VERSION, &fx.envelope);
    assert_eq!(
        fs::symlink_metadata(fx.ready_dir.join(&names[0]))
            .unwrap()
            .ino(),
        root_ino,
        "recovery must keep the existing matching root link"
    );
    assert_eq!(
        fs::symlink_metadata(fx.ready_dir.join(&names[1]))
            .unwrap()
            .ino(),
        verity_ino,
        "recovery must keep the existing matching verity link"
    );
    assert_trusted_state_untouched(&fx, "recover-partial");
    assert_dir_contract(&fx.ready_dir);
    assert_dir_contract(&fx.accepted_dir);
    drop(service);

    // Replay after recovery returns the recovered receipt without replacing
    // files.
    let uki_ino = fs::symlink_metadata(fx.ready_dir.join(&names[2]))
        .unwrap()
        .ino();
    let receipt_ino = fs::symlink_metadata(fx.receipt_path(VERSION))
        .unwrap()
        .ino();
    let server = spawn_serving(&fx, 2);
    let client = PublisherClient::new(fx.socket_path.clone());
    let session = client.begin(&fx.envelope).expect("replay admission");
    fx.write_inbox_artifacts();
    let replay = client
        .finish(session, true)
        .expect("replay after recovery must return receipt");
    assert_eq!(replay.version(), VERSION);
    assert_eq!(replay.receipt_path(), fx.receipt_path(VERSION));
    assert_eq!(
        fs::symlink_metadata(fx.ready_dir.join(&names[2]))
            .unwrap()
            .ino(),
        uki_ino
    );
    assert_eq!(
        fs::symlink_metadata(fx.receipt_path(VERSION))
            .unwrap()
            .ino(),
        receipt_ino
    );
    assert_pending_empty(&fx, "recover-partial-replay");
    assert_trusted_state_untouched(&fx, "recover-partial-replay");
    join_server(server);
}

#[test]
fn startup_recreates_missing_receipt_when_ready_is_already_complete() {
    let fx = Fixture::new("recover-receipt");
    fx.seed_trusted_state();
    let digest = envelope_sha256(&fx.envelope);
    seed_committed_pending(&fx, digest);
    for kind in ArtifactKind::ALL {
        seed_ready_link(&fx, digest, kind);
    }
    let names = artifact_names();
    let ready_inodes: Vec<u64> = names
        .iter()
        .map(|name| fs::symlink_metadata(fx.ready_dir.join(name)).unwrap().ino())
        .collect();
    assert!(!fx.receipt_path(VERSION).exists());

    let service = started_service(&fx);
    assert_pending_empty(&fx, "recover-receipt");
    assert_ready_artifacts(&fx, &fx.manifest, &fx.artifact_bytes);
    assert_receipt_contract(&fx, VERSION, &fx.envelope);
    for (name, inode) in names.iter().zip(ready_inodes) {
        assert_eq!(
            fs::symlink_metadata(fx.ready_dir.join(name)).unwrap().ino(),
            inode,
            "recovery must not replace complete ready {name}"
        );
    }
    assert_trusted_state_untouched(&fx, "recover-receipt");
    drop(service);
}

#[test]
fn startup_does_not_recreate_ready_when_receipt_already_exists() {
    let fx = Fixture::new("recover-retired");
    fs::create_dir_all(&fx.accepted_dir).unwrap();
    set_mode(&fx.accepted_dir, 0o750);
    let receipt = fx.receipt_path(VERSION);
    fs::write(&receipt, &fx.envelope).unwrap();
    set_mode(&receipt, 0o440);
    let digest = envelope_sha256(&fx.envelope);
    seed_committed_pending(&fx, digest);

    let service = started_service(&fx);
    assert_pending_empty(&fx, "recover-retired");
    assert_dir_contract(&fx.ready_dir);
    assert_dir_contract(&fx.accepted_dir);
    assert_receipt_contract(&fx, VERSION, &fx.envelope);
    for name in artifact_names() {
        assert!(
            !fx.ready_dir.join(&name).exists(),
            "startup must not resurrect a retired ready source: {name}"
        );
    }
    drop(service);
}

#[test]
fn startup_fails_closed_on_conflicting_accepted_receipt() {
    let fx = Fixture::new("recover-accepted-conflict");
    fx.seed_trusted_state();
    let digest = envelope_sha256(&fx.envelope);
    seed_committed_pending(&fx, digest);
    let receipt = fx.receipt_path(VERSION);
    fs::write(&receipt, b"conflicting-receipt").unwrap();
    set_mode(&receipt, 0o440);

    let err = PublisherService::start(
        fx.config(),
        FakeProbe {
            snapshot: fx.snapshot(),
        },
    )
    .err()
    .expect("conflicting accepted receipt must fail closed");
    assert_eq!(err.stage(), PublisherStage::Recovery, "{err}");
    assert!(err.reason().contains(VERSION), "{err}");
    assert!(
        err.reason().contains("conflict") || err.reason().contains("accepted"),
        "{err}"
    );
    assert!(!err.reason().contains("conflicting-receipt"), "{err}");
    assert_eq!(fs::read(&receipt).unwrap(), b"conflicting-receipt");
    assert!(fx.config().pending_path(digest).is_dir());
    for name in artifact_names() {
        assert!(
            !walk_contains_name(&fx.ready_dir, &name),
            "conflicting accepted receipt must not publish ready {name}"
        );
    }
    assert_trusted_state_untouched(&fx, "recover-accepted-conflict");
    assert!(!fx.socket_path.exists());
}

#[test]
fn startup_fails_closed_on_unexplained_pending_and_accepted_entries() {
    // Unexplained pending directory entry name.
    let fx = Fixture::new("recover-unexplained-pending");
    fx.seed_trusted_state();
    ensure_pending_dir(&fx);
    let unexpected = fx.pending_dir.join("unexpected-entry");
    fs::write(&unexpected, b"unexplained").unwrap();
    let err = PublisherService::start(
        fx.config(),
        FakeProbe {
            snapshot: fx.snapshot(),
        },
    )
    .err()
    .expect("unexplained pending entry must fail closed");
    assert_eq!(err.stage(), PublisherStage::Recovery, "{err}");
    assert_eq!(fs::read(&unexpected).unwrap(), b"unexplained");
    assert_trusted_state_untouched(&fx, "recover-unexplained-pending");
    assert_no_published_candidate_names(&fx);
    assert!(!fx.socket_path.exists());

    // Unexplained extra entry inside a committed pending record.
    let fx = Fixture::new("recover-unexplained-extra");
    fx.seed_trusted_state();
    let digest = envelope_sha256(&fx.envelope);
    seed_committed_pending(&fx, digest);
    let extra = fx.config().pending_path(digest).join("extra");
    fs::write(&extra, b"unexplained-extra").unwrap();
    let err = PublisherService::start(
        fx.config(),
        FakeProbe {
            snapshot: fx.snapshot(),
        },
    )
    .err()
    .expect("unexplained pending record entry must fail closed");
    assert_eq!(err.stage(), PublisherStage::Recovery, "{err}");
    assert_eq!(fs::read(&extra).unwrap(), b"unexplained-extra");
    assert_trusted_state_untouched(&fx, "recover-unexplained-extra");
    assert_no_published_candidate_names(&fx);
    assert!(!fx.socket_path.exists());

    // Unexplained accepted storage entry name.
    let fx = Fixture::new("recover-unexplained-accepted");
    fx.seed_trusted_state();
    let bad_receipt = fx.accepted_dir.join("unexpected.txt");
    fs::write(&bad_receipt, b"bad-receipt-name").unwrap();
    let err = PublisherService::start(
        fx.config(),
        FakeProbe {
            snapshot: fx.snapshot(),
        },
    )
    .err()
    .expect("unexplained accepted entry must fail closed");
    assert_eq!(err.stage(), PublisherStage::Recovery, "{err}");
    assert_eq!(fs::read(&bad_receipt).unwrap(), b"bad-receipt-name");
    assert_trusted_state_untouched(&fx, "recover-unexplained-accepted");
    assert_no_published_candidate_names(&fx);
    assert!(!fx.socket_path.exists());
}

fn read_framed_request(stream: &mut UnixStream) -> Vec<u8> {
    let mut header = [0u8; 4];
    stream.read_exact(&mut header).unwrap();
    let length = u32::from_be_bytes(header) as usize;
    let mut body = vec![0u8; length];
    stream.read_exact(&mut body).unwrap();
    body
}

fn write_finish_ok(
    stream: &mut UnixStream,
    digest: [u8; 32],
    version: &str,
    receipt_path: &Path,
) -> std::io::Result<()> {
    let version = version.as_bytes();
    let path = receipt_path.as_os_str().as_bytes();
    let mut body = Vec::with_capacity(2 + 32 + 4 + version.len() + 4 + path.len());
    body.push(0);
    body.push(2);
    body.extend_from_slice(&digest);
    body.extend_from_slice(&(version.len() as u32).to_be_bytes());
    body.extend_from_slice(version);
    body.extend_from_slice(&(path.len() as u32).to_be_bytes());
    body.extend_from_slice(path);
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
    let receipt_path = PathBuf::from(format!("/volume/accepted/{VERSION}.der"));
    let server_receipt = receipt_path.clone();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let body = read_framed_request(&mut stream);
        assert_eq!(body[0], 1);
        assert_eq!(body[1], 2);
        assert_eq!(&body[2..18], &[0x42; 16]);
        assert_eq!(body[18], 1);
        thread::sleep(Duration::from_millis(250));
        write_finish_ok(&mut stream, digest, VERSION, &server_receipt).unwrap();
    });

    let client = PublisherClient::new(socket).with_request_timeout(Duration::from_millis(40));
    let pending = client
        .finish(session, true)
        .expect("finish must wait past the short request timeout for verification");
    assert_eq!(pending.envelope_sha256().to_hex(), "ab".repeat(32));
    assert_eq!(pending.version(), VERSION);
    assert_eq!(pending.receipt_path(), receipt_path);
    server.join().unwrap();
}

#[test]
fn finish_response_timeout_is_configurable_and_bounded() {
    let dir = TestDir::new("ft-cfg");
    let socket = dir.join("a.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let session = SessionId::from_bytes([0x43; 16]);
    let reply_path = PathBuf::from(format!("/volume/accepted/{VERSION}.der"));
    let server_path = reply_path.clone();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = read_framed_request(&mut stream);
        thread::sleep(Duration::from_millis(250));
        write_finish_ok(&mut stream, [0xcd; 32], VERSION, &server_path).unwrap();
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
    let timeout_reply_path = PathBuf::from(format!("/volume/accepted/{VERSION}.der"));
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = read_framed_request(&mut stream);
        thread::sleep(Duration::from_millis(300));
        let _ = write_finish_ok(&mut stream, [0xef; 32], VERSION, &timeout_reply_path);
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

#[test]
fn finish_response_timeout_is_absolute_across_fragmented_frame() {
    let dir = TestDir::new("ft-fragmented");
    let socket = dir.join("a.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = read_framed_request(&mut stream);
        stream.write_all(&24u32.to_be_bytes()).unwrap();
        for _ in 0..24 {
            if stream.write_all(&[0]).is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
    });
    let client =
        PublisherClient::new(socket).with_finish_response_timeout(Duration::from_millis(80));
    let started = Instant::now();
    let err = client
        .finish(SessionId::from_bytes([0x44; 16]), true)
        .expect_err("fragmented response must share one absolute deadline");
    assert!(err.reason().contains("timed out"), "{err}");
    assert!(started.elapsed() < Duration::from_secs(2), "{err}");
    server.join().unwrap();
}
