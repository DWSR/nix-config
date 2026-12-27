use std::fs;
use std::io::Write;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;

use serde_json::{Value, json};
use sysupdate_rsync_ingress::admission::{self, AdmissionError, VolumeProbe, VolumeSnapshot};
use sysupdate_rsync_ingress::publish::{
    PublisherConfig, PublisherError, PublisherService, PublisherStage, SessionId,
};
use sysupdate_rsync_ingress::release::{
    MAX_ENVELOPE_BYTES, ReleaseManifest, envelope_sha256, sign_envelope,
};
use sysupdate_rsync_ingress::service::{ServiceConfig, start_publisher};

const BIN: &str = env!("CARGO_BIN_EXE_sysupdate-rsync-ingress");
const TARGET: &str = "hephaestus";
const VERSION: &str = "26.11.20261204.a9fa3df";
const RUNNING_VERSION: &str = "26.11.20261001.0000000";
const DATA_UUID: &str = "b89af7d6-d21f-5872-448a-f32a8c029b5f";
const HASH_UUID: &str = "bf39d530-a8f4-8b1d-8bd3-ee4be99be5d8";
const UPLOAD_PID: u32 = 4242;
const PASSWORD_SENTINEL: &str = "service-password-SENTINEL-never-print";

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        let base = std::env::temp_dir();
        let base = if base.as_os_str().len() <= 60 {
            base
        } else {
            PathBuf::from("/tmp")
        };
        let path = base.join(format!("sri-service-{}-{label}", std::process::id()));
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

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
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

fn write_program(dir: &TestDir, name: &str, contents: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, contents).unwrap();
    set_mode(&path, 0o755);
    path
}

fn happy_comparator_script() -> &'static str {
    "#!/bin/sh\n\
     [ \"$#\" -eq 4 ] && [ \"$1\" = \"compare-versions\" ] || exit 2\n\
     a=\"$2\"; op=\"$3\"; b=\"$4\"\n\
     res=$(awk -v a=\"$a\" -v b=\"$b\" 'BEGIN { if (a == b) print \"eq\"; else if (a > b) print \"gt\"; else print \"lt\" }')\n\
     case \"$op:$res\" in\n\
       gt:gt|ge:gt|ge:eq|lt:lt|le:lt|le:eq|eq:eq|ne:gt|ne:lt) exit 0 ;;\n\
       *) exit 1 ;;\n\
     esac\n"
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

struct Fixture {
    dir: TestDir,
    staging_root: PathBuf,
    inbox_dir: PathBuf,
    pending_dir: PathBuf,
    ready_dir: PathBuf,
    accepted_dir: PathBuf,
    hook_dir: PathBuf,
    socket_path: PathBuf,
    config_path: PathBuf,
    device_id: u64,
    cert: PathBuf,
    systemd_analyze: PathBuf,
    envelope: Vec<u8>,
    artifact_bytes: [Vec<u8>; 3],
}

impl Fixture {
    fn new(label: &str) -> Self {
        let dir = TestDir::new(label);
        let staging_root = dir.join("volume");
        fs::create_dir_all(&staging_root).unwrap();
        set_mode(&staging_root, 0o750);
        let inbox_dir = staging_root.join("incoming");
        let pending_dir = staging_root.join("pending");
        let ready_dir = staging_root.join("ready");
        let accepted_dir = staging_root.join("accepted");
        let hook_dir = staging_root.join(".hooks");
        fs::create_dir_all(&hook_dir).unwrap();
        set_mode(&hook_dir, 0o770);
        let socket_path = dir.join("publisher.sock");
        let systemd_analyze = write_program(&dir, "systemd-analyze", happy_comparator_script());
        let (cert, key) = generate_signer(&dir, "release-signer");
        let source = dir.join("source");
        fs::create_dir_all(&source).unwrap();
        let names = artifact_names();
        let artifact_paths = [
            source.join(&names[0]),
            source.join(&names[1]),
            source.join(&names[2]),
        ];
        let artifact_bytes = [
            b"root artifact actual bytes".to_vec(),
            b"verity tree actual bytes".to_vec(),
            b"uki actual bytes".to_vec(),
        ];
        for (path, bytes) in artifact_paths.iter().zip(&artifact_bytes) {
            fs::write(path, bytes).unwrap();
        }
        let manifest = ReleaseManifest::from_artifact_files(
            TARGET,
            VERSION,
            &artifact_paths[0],
            &artifact_paths[1],
            &artifact_paths[2],
        )
        .unwrap();
        let envelope = sign_envelope(&manifest, &cert, &key).unwrap();
        let device_id = fs::symlink_metadata(&staging_root).unwrap().dev();
        let config_path = dir.join("service.json");
        let fixture = Self {
            dir,
            staging_root,
            inbox_dir,
            pending_dir,
            ready_dir,
            accepted_dir,
            hook_dir,
            socket_path,
            config_path,
            device_id,
            cert,
            systemd_analyze,
            envelope,
            artifact_bytes,
        };
        let config = fixture.config_json();
        fs::write(
            &fixture.config_path,
            serde_json::to_vec_pretty(&config).unwrap(),
        )
        .unwrap();
        set_mode(&fixture.config_path, 0o600);
        fixture
    }

    fn config_json(&self) -> Value {
        let (uid, gid) = current_owner();
        json!({
            "staging_root": self.staging_root,
            "inbox_dir": self.inbox_dir,
            "pending_dir": self.pending_dir,
            "ready_dir": self.ready_dir,
            "accepted_dir": self.accepted_dir,
            "hook_dir": self.hook_dir,
            "expected_mount_point": self.staging_root,
            "expected_device_id": 0,
            "expected_filesystem": "ext4",
            "minimum_capacity_bytes": 1_000_000u64,
            "metadata_reserve_bytes": 500u64,
            "headroom_bytes": 1000u64,
            "expected_owner": [uid, gid],
            "expected_target": TARGET,
            "pinned_release_cert": self.cert,
            "handoff_socket": self.socket_path,
            "inbox_gid": gid,
            "socket_gid": gid,
            "allowed_client_uids": [uid],
            "session_timeout_seconds": 30,
            "running_version": RUNNING_VERSION,
            "systemd_analyze": self.systemd_analyze,
        })
    }

    fn write_config_json(&self, value: &Value) {
        fs::write(&self.config_path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
        set_mode(&self.config_path, 0o600);
    }

    fn config(&self) -> ServiceConfig {
        ServiceConfig::load(&self.config_path).expect("load service config")
    }

    fn publisher_config(&self) -> PublisherConfig {
        self.config()
            .resolve_publisher_config()
            .expect("resolve publisher config")
    }

    fn snapshot(&self) -> VolumeSnapshot {
        VolumeSnapshot {
            mount_point: self.staging_root.clone(),
            device_id: self.device_id,
            filesystem: "ext4".to_owned(),
            block_size: 4096,
            total_bytes: 10_000_000,
            available_bytes: 10_000_000,
            filesystem_total_bytes: 10_000_000,
            filesystem_available_bytes: 10_000_000,
            project_quota: None,
        }
    }

    fn start_service(&self) -> PublisherService<FakeProbe> {
        PublisherService::start(
            self.publisher_config(),
            FakeProbe {
                snapshot: self.snapshot(),
            },
        )
        .expect("start publisher service")
    }

    fn spawn_service(&self, requests: usize) -> thread::JoinHandle<Result<(), PublisherError>> {
        let mut service = self.start_service();
        thread::spawn(move || {
            for _ in 0..requests {
                service.serve_one()?;
            }
            Ok(())
        })
    }

    fn envelope_path(&self, pid: u32) -> PathBuf {
        self.hook_dir.join(format!("{pid}.envelope"))
    }

    fn session_path(&self, pid: u32) -> PathBuf {
        self.hook_dir.join(format!("{pid}.session"))
    }

    fn receipt_path(&self, version: &str) -> PathBuf {
        self.accepted_dir.join(format!("{version}.der"))
    }

    fn write_inbox_artifacts(&self) {
        let names = artifact_names();
        for (index, name) in names.iter().enumerate() {
            fs::write(self.inbox_dir.join(name), &self.artifact_bytes[index]).unwrap();
        }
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

fn early_env(pid: u32) -> Vec<(String, String)> {
    vec![
        ("RSYNC_PID".to_owned(), pid.to_string()),
        ("RSYNC_MODULE_NAME".to_owned(), "images".to_owned()),
    ]
}

fn base_pre_env(fx: &Fixture, pid: u32) -> Vec<(String, String)> {
    vec![
        ("RSYNC_PID".to_owned(), pid.to_string()),
        ("RSYNC_MODULE_NAME".to_owned(), "images".to_owned()),
        (
            "RSYNC_MODULE_PATH".to_owned(),
            fx.inbox_dir.display().to_string(),
        ),
        ("RSYNC_REQUEST".to_owned(), "images/".to_owned()),
        ("RSYNC_ARG0".to_owned(), "rsyncd".to_owned()),
        ("RSYNC_ARG1".to_owned(), "--server".to_owned()),
        ("RSYNC_ARG2".to_owned(), "-e.LsfxCIvu".to_owned()),
        ("RSYNC_ARG3".to_owned(), ".".to_owned()),
        ("RSYNC_ARG4".to_owned(), ".".to_owned()),
        ("RSYNC_PASSWORD".to_owned(), PASSWORD_SENTINEL.to_owned()),
    ]
}

fn post_env(pid: u32, status: i32) -> Vec<(String, String)> {
    vec![
        ("RSYNC_PID".to_owned(), pid.to_string()),
        ("RSYNC_MODULE_NAME".to_owned(), "images".to_owned()),
        ("RSYNC_EXIT_STATUS".to_owned(), status.to_string()),
    ]
}

fn replace_env(env: &mut Vec<(String, String)>, key: &str, value: Option<&str>) {
    env.retain(|(name, _)| name != key);
    if let Some(value) = value {
        env.push((key.to_owned(), value.to_owned()));
    }
}

fn run_hook(
    fx: &Fixture,
    subcommand: &str,
    env: &[(String, String)],
    stdin: Option<&[u8]>,
) -> Output {
    let mut command = Command::new(BIN);
    command
        .args([subcommand, "--config", fx.config_path.to_str().unwrap()])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin.is_some() {
        command.stdin(Stdio::piped());
    } else {
        command.stdin(Stdio::null());
    }
    for (name, value) in env {
        command.env(name, value);
    }
    let mut child = command.spawn().expect("spawn ingress hook");
    if let Some(input) = stdin {
        child.stdin.as_mut().unwrap().write_all(input).unwrap();
    }
    child.wait_with_output().expect("wait for ingress hook")
}

fn run_early(fx: &Fixture, pid: u32) -> Output {
    run_hook(fx, "hook-early", &early_env(pid), Some(&fx.envelope))
}

fn run_pre(fx: &Fixture, _pid: u32, env: &[(String, String)]) -> Output {
    run_hook(fx, "hook-pre-xfer", env, None)
}

fn run_post(fx: &Fixture, pid: u32, status: i32) -> Output {
    run_hook(fx, "hook-post-xfer", &post_env(pid, status), None)
}

fn join_server(handle: thread::JoinHandle<Result<(), PublisherError>>) {
    handle.join().unwrap().expect("publisher service loop");
}

fn assert_no_secret_leak(output: &Output, envelope: &[u8]) {
    let mut combined = output.stdout.clone();
    combined.extend_from_slice(&output.stderr);
    assert!(
        !combined
            .windows(PASSWORD_SENTINEL.len())
            .any(|window| window == PASSWORD_SENTINEL.as_bytes()),
        "hook diagnostics leaked the rsync credential environment"
    );
    if envelope.len() > 16 {
        assert!(
            !combined
                .windows(envelope.len())
                .any(|window| window == envelope),
            "hook diagnostics leaked raw envelope bytes"
        );
    }
}

fn assert_metadata_absent(fx: &Fixture, pid: u32) {
    assert!(
        !fx.envelope_path(pid).exists(),
        "hook envelope metadata must be cleaned up"
    );
    assert!(
        !fx.session_path(pid).exists(),
        "hook session metadata must be cleaned up"
    );
}

#[test]
fn valid_upload_publishes_receipt_through_hook_environment() {
    let fx = Fixture::new("valid");
    let server = fx.spawn_service(2);

    let output = run_early(&fx, UPLOAD_PID);
    assert!(
        output.status.success(),
        "early failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_no_secret_leak(&output, &fx.envelope);
    let envelope_meta = fs::symlink_metadata(fx.envelope_path(UPLOAD_PID)).unwrap();
    assert!(envelope_meta.is_file() && !envelope_meta.file_type().is_symlink());
    assert_eq!(envelope_meta.mode() & 0o777, 0o600);
    assert_eq!(envelope_meta.uid(), current_owner().0);
    assert_eq!(fs::read(fx.envelope_path(UPLOAD_PID)).unwrap(), fx.envelope);

    let pre_env = base_pre_env(&fx, UPLOAD_PID);
    let output = run_pre(&fx, UPLOAD_PID, &pre_env);
    assert!(
        output.status.success(),
        "pre-xfer failed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_no_secret_leak(&output, &fx.envelope);
    let session_meta = fs::symlink_metadata(fx.session_path(UPLOAD_PID)).unwrap();
    assert!(session_meta.is_file() && !session_meta.file_type().is_symlink());
    assert_eq!(session_meta.mode() & 0o777, 0o600);
    let session_text = fs::read_to_string(fx.session_path(UPLOAD_PID)).unwrap();
    assert!(SessionId::parse_hex(&session_text).is_some());
    let inbox_meta = fs::symlink_metadata(&fx.inbox_dir).unwrap();
    assert!(inbox_meta.is_dir() && !inbox_meta.file_type().is_symlink());
    assert_eq!(inbox_meta.mode() & 0o777, 0o770);
    assert_eq!(inbox_meta.uid(), current_owner().0);
    assert_eq!(inbox_meta.gid(), current_owner().1);

    fx.write_inbox_artifacts();
    let output = run_post(&fx, UPLOAD_PID, 0);
    assert!(
        output.status.success(),
        "post-xfer failed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_no_secret_leak(&output, &fx.envelope);
    assert_metadata_absent(&fx, UPLOAD_PID);
    assert!(!fx.inbox_dir.exists(), "consumed inbox must be removed");
    assert_eq!(envelope_sha256(&fx.envelope).to_hex().len(), 64);

    let receipt = fx.receipt_path(VERSION);
    let meta = fs::symlink_metadata(&receipt).unwrap();
    assert!(meta.is_file() && !meta.file_type().is_symlink());
    assert_eq!(meta.mode() & 0o777, 0o440);
    assert_eq!(meta.uid(), current_owner().0);
    assert_eq!(meta.gid(), current_owner().1);
    assert_eq!(fs::read(&receipt).unwrap(), fx.envelope);
    for (name, bytes) in artifact_names().iter().zip(&fx.artifact_bytes) {
        assert_eq!(fs::read(fx.ready_dir.join(name)).unwrap(), *bytes);
    }
    assert_eq!(
        fs::read_dir(&fx.pending_dir).unwrap().next().is_none(),
        true
    );

    join_server(server);
    let restarted = fx.start_service();
    drop(restarted);
}

#[test]
fn failed_rsync_status_clears_inbox_and_releases_admission_lock() {
    let fx = Fixture::new("failed-status");
    let server = fx.spawn_service(2);
    assert!(run_early(&fx, UPLOAD_PID).status.success());
    let output = run_pre(&fx, UPLOAD_PID, &base_pre_env(&fx, UPLOAD_PID));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    fs::write(fx.inbox_dir.join(&artifact_names()[0]), b"partial").unwrap();
    let output = run_post(&fx, UPLOAD_PID, 23);
    assert!(
        output.status.success(),
        "post-xfer after failed transfer must clean up without error: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_no_secret_leak(&output, &fx.envelope);
    assert_metadata_absent(&fx, UPLOAD_PID);
    assert!(
        !fx.inbox_dir.exists(),
        "failed transfer inbox must be cleared"
    );
    assert!(!fx.receipt_path(VERSION).exists());
    assert!(fs::read_dir(&fx.ready_dir).unwrap().next().is_none());

    join_server(server);
    let restarted = fx.start_service();
    drop(restarted);
}

#[test]
fn pre_xfer_rejections_are_sanitized_and_clean_metadata() {
    let fx = Fixture::new("pre-reject");
    let other_path = fx.staging_root.join("ready");
    let cases: Vec<(&str, Vec<(String, String)>)> = vec![
        ("wrong module", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            replace_env(&mut env, "RSYNC_MODULE_NAME", Some("accepted"));
            env
        }),
        ("wrong module path", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            replace_env(
                &mut env,
                "RSYNC_MODULE_PATH",
                Some(other_path.to_str().unwrap()),
            );
            env
        }),
        ("nested request subdir", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            replace_env(&mut env, "RSYNC_REQUEST", Some("images/sub/"));
            env
        }),
        ("parent traversal request", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            replace_env(&mut env, "RSYNC_REQUEST", Some("images/../escape"));
            env
        }),
        ("accepted module request", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            replace_env(
                &mut env,
                "RSYNC_REQUEST",
                Some(&format!("accepted/{VERSION}.der")),
            );
            env
        }),
        ("delete", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            env.push(("RSYNC_ARG5".to_owned(), "--delete".to_owned()));
            env
        }),
        ("inplace", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            env.push(("RSYNC_ARG5".to_owned(), "--inplace".to_owned()));
            env
        }),
        ("temp-dir", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            env.push(("RSYNC_ARG5".to_owned(), "--temp-dir=/tmp".to_owned()));
            env
        }),
        ("partial-dir", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            env.push(("RSYNC_ARG5".to_owned(), "--partial-dir=.partial".to_owned()));
            env
        }),
        ("relative", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            replace_env(&mut env, "RSYNC_ARG2", Some("-Re.LsfxCIvu"));
            env
        }),
        ("files-from", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            env.push(("RSYNC_ARG5".to_owned(), "--files-from=-".to_owned()));
            env
        }),
        ("remove-source-files", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            env.push(("RSYNC_ARG5".to_owned(), "--remove-source-files".to_owned()));
            env
        }),
        ("link-dest", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            env.push(("RSYNC_ARG5".to_owned(), "--link-dest=/tmp".to_owned()));
            env
        }),
        ("copy-dest", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            env.push(("RSYNC_ARG5".to_owned(), "--copy-dest=/tmp".to_owned()));
            env
        }),
        ("compare-dest", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            env.push(("RSYNC_ARG5".to_owned(), "--compare-dest=/tmp".to_owned()));
            env
        }),
        ("archive short options", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            replace_env(&mut env, "RSYNC_ARG2", Some("-av"));
            env
        }),
        ("recursive short option", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            replace_env(&mut env, "RSYNC_ARG2", Some("-re.LsfxCIvu"));
            env
        }),
        ("external destination argument", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            replace_env(&mut env, "RSYNC_ARG4", Some("sub/"));
            env
        }),
        ("missing module path", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            replace_env(&mut env, "RSYNC_MODULE_PATH", None);
            env
        }),
        ("missing request", {
            let mut env = base_pre_env(&fx, UPLOAD_PID);
            replace_env(&mut env, "RSYNC_REQUEST", None);
            env
        }),
    ];
    for (label, env) in cases {
        let output = run_early(&fx, UPLOAD_PID);
        assert!(
            output.status.success(),
            "{label}: early failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let output = run_pre(&fx, UPLOAD_PID, &env);
        assert!(
            !output.status.success(),
            "{label}: forbidden pre-xfer must fail"
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("pre-xfer rejected"),
            "{label}: sanitized reason must be printed to stdout: {stdout}"
        );
        assert_no_secret_leak(&output, &fx.envelope);
        assert_metadata_absent(&fx, UPLOAD_PID);
        assert!(
            !fx.inbox_dir.exists(),
            "{label}: rejected request must not allocate inbox"
        );
        assert!(
            !fx.receipt_path(VERSION).exists(),
            "{label}: rejected request must not publish a receipt"
        );
    }
}

#[test]
fn pre_xfer_admission_failure_cleans_metadata_without_leaking() {
    let fx = Fixture::new("pre-admission-fail");
    let output = run_early(&fx, UPLOAD_PID);
    assert!(output.status.success());
    let output = run_pre(&fx, UPLOAD_PID, &base_pre_env(&fx, UPLOAD_PID));
    assert!(
        !output.status.success(),
        "pre-xfer must fail when the publisher handoff socket is unavailable"
    );
    assert_no_secret_leak(&output, &fx.envelope);
    assert_metadata_absent(&fx, UPLOAD_PID);
    assert!(!fx.inbox_dir.exists());
}

#[test]
fn early_rejects_empty_oversized_missing_env_and_existing_metadata() {
    let fx = Fixture::new("early-errors");

    let oversized = vec![b'x'; MAX_ENVELOPE_BYTES + 1];
    let output = run_hook(&fx, "hook-early", &early_env(UPLOAD_PID), Some(&oversized));
    assert!(!output.status.success(), "oversized envelope must fail");
    assert_metadata_absent(&fx, UPLOAD_PID);

    let output = run_hook(&fx, "hook-early", &early_env(UPLOAD_PID), Some(b""));
    assert!(!output.status.success(), "empty envelope must fail");
    assert_metadata_absent(&fx, UPLOAD_PID);

    let output = run_hook(
        &fx,
        "hook-early",
        &[
            ("RSYNC_PID".to_owned(), UPLOAD_PID.to_string()),
            ("RSYNC_MODULE_NAME".to_owned(), "accepted".to_owned()),
        ],
        Some(&fx.envelope),
    );
    assert!(
        !output.status.success(),
        "early must be restricted to images"
    );
    assert_metadata_absent(&fx, UPLOAD_PID);

    let output = run_hook(
        &fx,
        "hook-early",
        &[("RSYNC_MODULE_NAME".to_owned(), "images".to_owned())],
        Some(&fx.envelope),
    );
    assert!(!output.status.success(), "missing RSYNC_PID must fail");
    assert_metadata_absent(&fx, UPLOAD_PID);

    let output = run_hook(
        &fx,
        "hook-early",
        &[("RSYNC_PID".to_owned(), UPLOAD_PID.to_string())],
        Some(&fx.envelope),
    );
    assert!(!output.status.success(), "missing module must fail");
    assert_metadata_absent(&fx, UPLOAD_PID);

    // Stale existing metadata must not be overwritten (create_new/O_NOFOLLOW).
    fs::write(fx.envelope_path(UPLOAD_PID), b"keep-existing").unwrap();
    let output = run_hook(
        &fx,
        "hook-early",
        &early_env(UPLOAD_PID),
        Some(&fx.envelope),
    );
    assert!(
        !output.status.success(),
        "existing metadata must not be overwritten"
    );
    assert_eq!(
        fs::read(fx.envelope_path(UPLOAD_PID)).unwrap(),
        b"keep-existing"
    );
    fs::remove_file(fx.envelope_path(UPLOAD_PID)).unwrap();

    // Symlinked metadata is never followed.
    let target = fx.dir.join("target");
    fs::write(&target, b"target-data").unwrap();
    symlink(&target, fx.envelope_path(UPLOAD_PID)).unwrap();
    let output = run_hook(
        &fx,
        "hook-early",
        &early_env(UPLOAD_PID),
        Some(&fx.envelope),
    );
    assert!(!output.status.success(), "symlink metadata must be refused");
    assert_eq!(fs::read(&target).unwrap(), b"target-data");
    fs::remove_file(fx.envelope_path(UPLOAD_PID)).unwrap();
}

#[test]
fn post_xfer_cleans_metadata_on_invalid_session_and_missing_pid() {
    let fx = Fixture::new("post-errors");

    let output = run_hook(
        &fx,
        "hook-post-xfer",
        &[
            ("RSYNC_MODULE_NAME".to_owned(), "images".to_owned()),
            ("RSYNC_EXIT_STATUS".to_owned(), "0".to_owned()),
        ],
        None,
    );
    assert!(!output.status.success(), "missing post-xfer pid must fail");

    assert!(run_early(&fx, UPLOAD_PID).status.success());
    fs::write(fx.session_path(UPLOAD_PID), b"not-a-session").unwrap();
    set_mode(&fx.session_path(UPLOAD_PID), 0o600);
    let output = run_post(&fx, UPLOAD_PID, 0);
    assert!(
        !output.status.success(),
        "invalid session metadata must fail"
    );
    assert_no_secret_leak(&output, &fx.envelope);
    assert_metadata_absent(&fx, UPLOAD_PID);

    assert!(run_early(&fx, UPLOAD_PID).status.success());
    let target = fx.dir.join("session-target");
    fs::write(&target, b"session-target").unwrap();
    symlink(&target, fx.session_path(UPLOAD_PID)).unwrap();
    let output = run_post(&fx, UPLOAD_PID, 0);
    assert!(
        !output.status.success(),
        "symlink session metadata must fail"
    );
    assert_eq!(fs::read(&target).unwrap(), b"session-target");
    assert_metadata_absent(&fx, UPLOAD_PID);

    // Early metadata leftover without pre-xfer is removed by post-xfer even
    // when rsync reports a nonzero failure (for example chdir failure).
    assert!(run_early(&fx, UPLOAD_PID).status.success());
    let output = run_post(&fx, UPLOAD_PID, 255);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_metadata_absent(&fx, UPLOAD_PID);
    assert!(!fx.inbox_dir.exists());
}

#[test]
fn post_xfer_failure_still_cleans_metadata_and_does_not_publish() {
    let fx = Fixture::new("post-finish-fail");
    let server = fx.spawn_service(2);
    assert!(run_early(&fx, UPLOAD_PID).status.success());
    let output = run_pre(&fx, UPLOAD_PID, &base_pre_env(&fx, UPLOAD_PID));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // Add an unexpected file so independent inbox verification rejects finish.
    fs::write(fx.inbox_dir.join("extra.bin"), b"extra").unwrap();
    let output = run_post(&fx, UPLOAD_PID, 0);
    assert!(
        !output.status.success(),
        "verification failure must make post-xfer fail"
    );
    assert_no_secret_leak(&output, &fx.envelope);
    assert_metadata_absent(&fx, UPLOAD_PID);
    assert!(!fx.receipt_path(VERSION).exists());
    join_server(server);
    assert!(!fx.receipt_path(VERSION).exists());
}

#[test]
fn post_xfer_transport_failure_still_cleans_metadata() {
    let fx = Fixture::new("post-transport-fail");
    let server = fx.spawn_service(1);
    assert!(run_early(&fx, UPLOAD_PID).status.success());
    let output = run_pre(&fx, UPLOAD_PID, &base_pre_env(&fx, UPLOAD_PID));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    join_server(server);
    let output = run_post(&fx, UPLOAD_PID, 0);
    assert!(
        !output.status.success(),
        "missing publisher must fail post-xfer"
    );
    assert_no_secret_leak(&output, &fx.envelope);
    assert_metadata_absent(&fx, UPLOAD_PID);
    assert!(!fx.inbox_dir.exists());
}

#[test]
fn stale_hook_metadata_cleanup_is_numeric_and_isolated() {
    let fx = Fixture::new("stale");
    fs::create_dir_all(&fx.accepted_dir).unwrap();
    set_mode(&fx.accepted_dir, 0o750);
    let accepted_file = fx.accepted_dir.join("100.envelope");
    fs::write(&accepted_file, b"accepted-data").unwrap();

    fs::write(fx.envelope_path(100), b"stale-envelope").unwrap();
    fs::write(fx.session_path(200), b"stale-session").unwrap();
    set_mode(&fx.envelope_path(100), 0o600);
    set_mode(&fx.session_path(200), 0o600);
    fs::write(fx.hook_dir.join("notpid.envelope"), b"keep").unwrap();
    fs::write(fx.hook_dir.join("100.other"), b"keep").unwrap();
    fs::create_dir_all(fx.hook_dir.join("subdir.envelope")).unwrap();
    let target = fx.dir.join("symlink-target");
    fs::write(&target, b"target").unwrap();
    symlink(&target, fx.hook_dir.join("300.session")).unwrap();

    let config = fx.config();
    config.cleanup_stale_hook_metadata().unwrap();
    assert!(!fx.envelope_path(100).exists());
    assert!(!fx.session_path(200).exists());
    assert!(!fx.hook_dir.join("300.session").exists());
    assert_eq!(fs::read(&target).unwrap(), b"target");
    assert!(fx.hook_dir.join("notpid.envelope").exists());
    assert!(fx.hook_dir.join("100.other").exists());
    assert!(fx.hook_dir.join("subdir.envelope").is_dir());
    assert_eq!(fs::read(&accepted_file).unwrap(), b"accepted-data");
}

#[test]
fn publisher_cli_cleans_stale_metadata_before_starting_listener() {
    let fx = Fixture::new("publisher-cli-stale");
    fs::write(fx.envelope_path(100), b"stale-envelope").unwrap();
    fs::write(fx.session_path(200), b"stale-session").unwrap();
    // Make startup fail after stale cleanup but before entering the serve loop.
    set_mode(&fx.staging_root, 0o755);
    let output = Command::new(BIN)
        .args(["publisher", "--config", fx.config_path.to_str().unwrap()])
        .stdin(Stdio::null())
        .output()
        .expect("run publisher CLI");
    assert!(
        !output.status.success(),
        "invalid staging root must fail startup"
    );
    assert!(!fx.envelope_path(100).exists());
    assert!(!fx.session_path(200).exists());
}

#[test]
fn publisher_cli_fails_closed_when_mount_does_not_match_before_binding_socket() {
    let fx = Fixture::new("publisher-cli-wrong-mount");
    let wrong_mount = fx.dir.join("wrong-mount");
    fs::create_dir_all(&wrong_mount).unwrap();
    let mut config = fx.config_json();
    config["expected_mount_point"] = json!(wrong_mount);
    fx.write_config_json(&config);
    let output = Command::new(BIN)
        .args(["publisher", "--config", fx.config_path.to_str().unwrap()])
        .stdin(Stdio::null())
        .output()
        .expect("run publisher CLI");
    assert!(
        !output.status.success(),
        "publisher must reject a staging root not mounted at the expected point"
    );
    assert!(
        !fx.socket_path.exists(),
        "startup volume rejection must happen before binding the handoff socket"
    );
    assert!(
        !fx.inbox_dir.exists(),
        "startup volume rejection must happen before preparing the inbox"
    );
}

#[test]
fn start_publisher_restores_fresh_inbox_and_binds_contract_socket() {
    let fx = Fixture::new("publisher-start-live");
    fs::write(fx.envelope_path(100), b"stale").unwrap();
    let (service, _admission) = start_publisher(
        &fx.config(),
        FakeProbe {
            snapshot: fx.snapshot(),
        },
    )
    .expect("start publisher");
    let socket_meta = fs::symlink_metadata(&fx.socket_path).unwrap();
    assert!(socket_meta.file_type().is_socket());
    assert_eq!(socket_meta.mode() & 0o777, 0o660);
    assert_eq!(socket_meta.uid(), current_owner().0);
    assert_eq!(socket_meta.gid(), current_owner().1);
    let inbox_meta = fs::symlink_metadata(&fx.inbox_dir).unwrap();
    assert_eq!(inbox_meta.mode() & 0o777, 0o770);
    assert_eq!(inbox_meta.uid(), current_owner().0);
    assert_eq!(inbox_meta.gid(), current_owner().1);
    assert!(!fx.envelope_path(100).exists());
    drop(service);
    assert!(!fx.socket_path.exists());
}

#[test]
fn config_loads_resolves_device_and_validates_paths() {
    let fx = Fixture::new("config");

    let config = fx.config();
    let roundtrip = serde_json::to_string(&config).unwrap();
    let decoded: ServiceConfig = serde_json::from_str(&roundtrip).unwrap();
    assert_eq!(decoded.staging_root, fx.staging_root);
    assert_eq!(config.resolve_device_id().unwrap(), fx.device_id);
    let resolved = config.resolve_publisher_config().unwrap();
    assert_eq!(resolved.admission.expected_device_id, fx.device_id);

    let mut null_device = fx.config_json();
    null_device["expected_device_id"] = Value::Null;
    fx.write_config_json(&null_device);
    let config = fx.config();
    assert_eq!(config.resolve_device_id().unwrap(), fx.device_id);

    let mut explicit_device = fx.config_json();
    explicit_device["expected_device_id"] = json!(fx.device_id);
    fx.write_config_json(&explicit_device);
    assert_eq!(fx.config().resolve_device_id().unwrap(), fx.device_id);

    let mut wrong_device = fx.config_json();
    wrong_device["expected_device_id"] = json!(fx.device_id.wrapping_add(1));
    fx.write_config_json(&wrong_device);
    let error = fx.config().resolve_device_id().unwrap_err();
    assert!(error.reason().contains("does not match"), "{error}");

    let mut missing_mount = fx.config_json();
    missing_mount["expected_mount_point"] = json!(fx.dir.join("missing-mountpoint"));
    fx.write_config_json(&missing_mount);
    let error = fx.config().resolve_device_id().unwrap_err();
    assert!(error.reason().contains("unavailable"), "{error}");

    let mut unknown_field = fx.config_json();
    unknown_field["password"] = json!("not-allowed-in-config");
    fx.write_config_json(&unknown_field);
    assert!(ServiceConfig::load(&fx.config_path).is_err());

    let mut relative_path = fx.config_json();
    relative_path["staging_root"] = json!("relative/volume");
    fx.write_config_json(&relative_path);
    assert!(ServiceConfig::load(&fx.config_path).is_err());

    let mut overlapping_hook = fx.config_json();
    overlapping_hook["hook_dir"] = json!(fx.inbox_dir);
    fx.write_config_json(&overlapping_hook);
    assert!(ServiceConfig::load(&fx.config_path).is_err());

    let mut outside_hook = fx.config_json();
    outside_hook["hook_dir"] = json!(fx.dir.join("outside-hooks"));
    fx.write_config_json(&outside_hook);
    assert!(ServiceConfig::load(&fx.config_path).is_err());

    let mut no_owner = fx.config_json();
    no_owner["expected_owner"] = Value::Null;
    no_owner.as_object_mut().unwrap().remove("inbox_gid");
    fs::write(
        &fx.config_path,
        serde_json::to_vec_pretty(&no_owner).unwrap(),
    )
    .unwrap();
    let config = fx.config();
    let publisher = config.resolve_publisher_config().unwrap();
    assert_eq!(publisher.admission.expected_owner, None);
    assert_eq!(publisher.admission.inbox_gid, current_owner().1);

    // Restore a valid config for symlink config-path rejection.
    fx.write_config_json(&fx.config_json());
    let link = fx.dir.join("service-link.json");
    symlink(&fx.config_path, &link).unwrap();
    assert!(ServiceConfig::load(&link).is_err());
}

#[test]
fn publisher_startup_rejects_invalid_volume_before_binding_handoff_socket() {
    let fx = Fixture::new("startup-volume-probe");
    let baseline = fx.snapshot();
    let cases = vec![
        (
            VolumeSnapshot {
                mount_point: fx.staging_root.join("other-mount"),
                ..baseline.clone()
            },
            "mount",
        ),
        (
            VolumeSnapshot {
                device_id: baseline.device_id.wrapping_add(1),
                ..baseline.clone()
            },
            "device",
        ),
        (
            VolumeSnapshot {
                filesystem: "tmpfs".to_owned(),
                ..baseline.clone()
            },
            "filesystem",
        ),
        (
            VolumeSnapshot {
                total_bytes: 100,
                available_bytes: 100,
                ..baseline.clone()
            },
            "capacity",
        ),
        (
            VolumeSnapshot {
                block_size: 0,
                ..baseline.clone()
            },
            "block",
        ),
    ];
    for (snapshot, needle) in cases {
        let error = match PublisherService::start(fx.publisher_config(), FakeProbe { snapshot }) {
            Ok(_) => panic!("publisher startup must reject an invalid staging volume"),
            Err(error) => error,
        };
        assert_eq!(error.stage(), PublisherStage::Storage, "{error}");
        assert!(
            error.to_string().contains(needle),
            "expected {needle:?} in startup volume error: {error}"
        );
        assert!(
            !fx.socket_path.exists(),
            "startup volume validation must run before binding the handoff socket"
        );
        assert!(
            !fx.inbox_dir.exists(),
            "startup volume validation must run before allocating storage state"
        );
    }
}

#[test]
fn ensure_inbox_directory_restores_contract_directory_between_sessions() {
    let fx = Fixture::new("ensure-inbox");
    let publisher = fx.publisher_config();
    admission::ensure_inbox_directory(&publisher.admission).unwrap();
    let meta = fs::symlink_metadata(&fx.inbox_dir).unwrap();
    assert!(meta.is_dir() && !meta.file_type().is_symlink());
    assert_eq!(meta.mode() & 0o777, 0o770);
    assert_eq!(meta.uid(), current_owner().0);
    assert_eq!(meta.gid(), current_owner().1);
    admission::ensure_inbox_directory(&publisher.admission).unwrap();
}
