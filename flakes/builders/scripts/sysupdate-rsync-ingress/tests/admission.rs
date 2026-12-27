use std::ffi::CString;
use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};

use sysupdate_rsync_ingress::admission::{
    AdmissionConfig, AdmissionController, AdmissionError, AdmissionStage, StoragePlan,
    SystemVolumeProbe, VolumeProbe, VolumeSnapshot, plan_storage,
};
use sysupdate_rsync_ingress::release::{
    ReleaseManifest, envelope_sha256, sign_envelope, verify_envelope,
};

const TARGET: &str = "hephaestus";
const VERSION: &str = "26.11.20261204.a9fa3df";
const DATA_UUID: &str = "b89af7d6-d21f-5872-448a-f32a8c029b5f";
const HASH_UUID: &str = "bf39d530-a8f4-8b1d-8bd3-ee4be99be5d8";

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "sysupdate-rsync-ingress-admission-{label}-{}",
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

fn current_owner() -> (u32, u32) {
    unsafe { (libc::geteuid(), libc::getegid()) }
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
    test_dir: TestDir,
    staging_root: PathBuf,
    inbox_dir: PathBuf,
    cert: PathBuf,
    key: PathBuf,
    manifest: ReleaseManifest,
    envelope: Vec<u8>,
}

impl Fixture {
    fn new(label: &str, lengths: [usize; 3]) -> Self {
        let test_dir = TestDir::new(label);
        let staging_root = test_dir.join("volume");
        fs::create_dir_all(&staging_root).unwrap();
        fs::set_permissions(&staging_root, fs::Permissions::from_mode(0o750)).unwrap();
        let inbox_dir = staging_root.join("incoming");
        let (cert, key) = generate_signer(&test_dir, "release-signer");
        let source = test_dir.join("source");
        fs::create_dir_all(&source).unwrap();
        let [root_name, verity_name, uki_name] = artifact_names();
        let root = source.join(root_name);
        let verity = source.join(verity_name);
        let uki = source.join(uki_name);
        fs::write(&root, vec![b'r'; lengths[0]]).unwrap();
        fs::write(&verity, vec![b'v'; lengths[1]]).unwrap();
        fs::write(&uki, vec![b'u'; lengths[2]]).unwrap();
        let manifest =
            ReleaseManifest::from_artifact_files(TARGET, VERSION, &root, &verity, &uki).unwrap();
        let envelope = sign_envelope(&manifest, &cert, &key).unwrap();
        Self {
            test_dir,
            staging_root,
            inbox_dir,
            cert,
            key,
            manifest,
            envelope,
        }
    }

    fn config(&self) -> AdmissionConfig {
        AdmissionConfig {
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
            filesystem_total_bytes: 10_000_000,
            filesystem_available_bytes: 10_000_000,
            project_quota: None,
        }
    }

    fn controller_with(&self, snapshot: VolumeSnapshot) -> AdmissionController<FakeProbe> {
        AdmissionController::new(
            self.config(),
            FakeProbe {
                result: Ok(snapshot),
            },
        )
        .unwrap()
    }

    fn controller(&self) -> AdmissionController<FakeProbe> {
        self.controller_with(self.snapshot())
    }
}

#[derive(Debug)]
struct FakeProbe {
    result: Result<VolumeSnapshot, AdmissionError>,
}

impl VolumeProbe for FakeProbe {
    fn inspect(&self, _staging_root: &Path) -> Result<VolumeSnapshot, AdmissionError> {
        self.result.clone()
    }
}

fn assert_staging_untouched(fixture: &Fixture) {
    assert!(!fixture.inbox_dir.exists(), "inbox must not be allocated");
    assert!(
        fs::read_dir(&fixture.staging_root)
            .unwrap()
            .next()
            .is_none(),
        "rejected admission must not write into staging root"
    );
}

#[test]
fn admits_signed_release_allocates_private_inbox_and_holds_exclusive_session() {
    let fx = Fixture::new("valid", [11, 13, 17]);
    let controller = fx.controller();

    let guard = controller.admit(&fx.envelope).expect("valid admission");
    assert_eq!(guard.manifest(), &fx.manifest);
    assert_eq!(guard.envelope_sha256().to_hex(), hex_digest(&fx.envelope));
    assert_eq!(
        guard.envelope_sha256().to_hex(),
        envelope_sha256(&fx.envelope).to_hex()
    );
    assert_eq!(guard.inbox_path(), fx.inbox_dir.as_path());

    let meta = fs::symlink_metadata(&fx.inbox_dir).unwrap();
    assert!(meta.is_dir());
    assert!(!meta.file_type().is_symlink());
    assert_eq!(
        meta.mode() & 0o777,
        0o770,
        "inbox must be shared-group writable"
    );
    assert_eq!(meta.uid(), current_owner().0);
    assert_eq!(meta.gid(), current_owner().1);
    assert_eq!(
        meta.mode() & 0o007,
        0,
        "unrelated users must have no inbox access"
    );
    assert!(
        fs::read_dir(&fx.inbox_dir).unwrap().next().is_none(),
        "fresh inbox must be flat and empty"
    );

    let plan: &StoragePlan = guard.plan();
    assert_eq!(plan.block_size(), 4096);
    let rounded_each = [4096u64, 4096, 4096];
    assert_eq!(
        plan.rounded_declared_bytes(),
        rounded_each.iter().sum::<u64>()
    );
    assert_eq!(plan.trusted_copy_bytes(), rounded_each.iter().sum::<u64>());
    assert_eq!(plan.metadata_reserve_bytes(), 500);
    assert_eq!(plan.headroom_bytes(), 1000);
    assert_eq!(
        plan.peak_bytes(),
        rounded_each.iter().sum::<u64>() * 2 + 500 + 1000
    );

    // A second admission while the first session is active must be refused
    // without mutating the first session's inbox.
    let err = controller.admit(&fx.envelope).unwrap_err();
    assert_eq!(err.stage(), AdmissionStage::Admission);
    let text = err.to_string();
    assert!(
        text.contains("active") || text.contains("concurrent"),
        "{text}"
    );
    let meta = fs::symlink_metadata(&fx.inbox_dir).unwrap();
    assert!(meta.is_dir());
    assert!(fs::read_dir(&fx.inbox_dir).unwrap().next().is_none());

    guard.cleanup().expect("cleanup releases admission");
    assert!(!fx.inbox_dir.exists());
    let remaining: Vec<_> = fs::read_dir(&fx.staging_root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name != ".admission.lock")
        .collect();
    assert!(
        remaining.is_empty(),
        "cleanup left unexpected staging state: {remaining:?}"
    );
    let next = controller
        .admit(&fx.envelope)
        .expect("fresh admission after cleanup");
    assert!(next.inbox_path().is_dir());
    next.cleanup().unwrap();
    assert!(!fx.inbox_dir.exists());
}

#[test]
fn rejects_untrusted_or_malformed_envelopes_before_inbox_allocation() {
    let fx = Fixture::new("verify", [11, 13, 17]);
    let controller = fx.controller();

    let secret = b"CREDENTIAL-AND-SIGNATURE-INPUT-SENTINEL";
    let malformed_cases = vec![
        Vec::new(),
        b"not a cms envelope".to_vec(),
        secret.to_vec(),
        fx.envelope[..fx.envelope.len() / 2].to_vec(),
    ];
    for bad in malformed_cases {
        let err = controller.admit(&bad).unwrap_err();
        assert_eq!(err.stage(), AdmissionStage::Verification, "{err}");
        assert!(!err.to_string().contains("CREDENTIAL"));
        assert_staging_untouched(&fx);
    }

    // Signed by a key that is not the pinned release signer.
    let (attacker_cert, attacker_key) = generate_signer(&fx.test_dir, "attacker");
    let wrong_signer = sign_envelope(&fx.manifest, &attacker_cert, &attacker_key).unwrap();
    let err = controller.admit(&wrong_signer).unwrap_err();
    assert_eq!(err.stage(), AdmissionStage::Verification, "{err}");
    assert_staging_untouched(&fx);

    // Signed by the pinned key but bound to another target.
    let other_target_wire =
        fx.manifest
            .to_wire()
            .replacen(&format!("target {TARGET}"), "target other-host", 1);
    let wrong_target = sign_raw_manifest(other_target_wire.as_bytes(), &fx.cert, &fx.key);
    assert!(verify_envelope(&wrong_target, &fx.cert, "other-host").is_ok());
    let err = controller.admit(&wrong_target).unwrap_err();
    assert_eq!(err.stage(), AdmissionStage::Verification, "{err}");
    assert!(
        !err.to_string().contains("other-host"),
        "verification error must not echo signed content: {err}"
    );
    assert_staging_untouched(&fx);

    // Signed but malformed manifest content.
    let bad_manifest = fx.manifest.to_wire().replace("format 1", "format 2");
    let signed_bad = sign_raw_manifest(bad_manifest.as_bytes(), &fx.cert, &fx.key);
    let err = controller.admit(&signed_bad).unwrap_err();
    assert_eq!(err.stage(), AdmissionStage::Verification, "{err}");
    assert_staging_untouched(&fx);
}

#[test]
fn rejects_wrong_mount_device_filesystem_capacity_and_permissions_before_writes() {
    let fx = Fixture::new("volume", [11, 13, 17]);
    let baseline = fx.snapshot();

    let cases = vec![
        (
            VolumeSnapshot {
                mount_point: fx.staging_root.join("other-mount"),
                ..baseline.clone()
            },
            AdmissionStage::Volume,
            "mount",
        ),
        (
            VolumeSnapshot {
                device_id: 99,
                ..baseline.clone()
            },
            AdmissionStage::Volume,
            "device",
        ),
        (
            VolumeSnapshot {
                filesystem: "tmpfs".to_owned(),
                ..baseline.clone()
            },
            AdmissionStage::Volume,
            "filesystem",
        ),
        (
            VolumeSnapshot {
                total_bytes: 100,
                available_bytes: 100,
                ..baseline.clone()
            },
            AdmissionStage::Volume,
            "capacity",
        ),
        (
            VolumeSnapshot {
                available_bytes: 10,
                ..baseline.clone()
            },
            AdmissionStage::Capacity,
            "capacity",
        ),
        (
            VolumeSnapshot {
                block_size: 0,
                ..baseline.clone()
            },
            AdmissionStage::Volume,
            "block",
        ),
    ];

    for (snapshot, stage, needle) in cases {
        let controller = fx.controller_with(snapshot);
        let err = controller.admit(&fx.envelope).unwrap_err();
        assert_eq!(err.stage(), stage, "{err}");
        let text = err.to_string();
        assert!(text.contains("stage"), "{text}");
        assert!(text.contains(needle), "{text}");
        assert_staging_untouched(&fx);
    }

    // Probe failure (for example missing mount) fails closed.
    let controller = AdmissionController::new(
        fx.config(),
        FakeProbe {
            result: Err(AdmissionError::new(
                AdmissionStage::Volume,
                "expected staging mount is not present",
            )),
        },
    )
    .unwrap();
    let err = controller.admit(&fx.envelope).unwrap_err();
    assert_eq!(err.stage(), AdmissionStage::Volume);
    assert!(err.to_string().contains("mount"));
    assert_staging_untouched(&fx);

    // Wrong ownership of the expected mount is rejected.
    let wrong_owner = (current_owner().0.wrapping_add(1), current_owner().1);
    let mut cfg = fx.config();
    cfg.expected_owner = Some(wrong_owner);
    let controller = AdmissionController::new(
        cfg,
        FakeProbe {
            result: Ok(baseline.clone()),
        },
    )
    .unwrap();
    let err = controller.admit(&fx.envelope).unwrap_err();
    assert_eq!(err.stage(), AdmissionStage::Volume, "{err}");
    assert!(err.to_string().contains("owner") || err.to_string().contains("permission"));
    assert_staging_untouched(&fx);

    // Group- or world-writable, other-accessible, or non-traversable
    // staging roots are rejected.
    for bad_mode in [0o775, 0o755, 0o770, 0o700, 0o777] {
        fs::set_permissions(&fx.staging_root, fs::Permissions::from_mode(bad_mode)).unwrap();
        let controller = fx.controller();
        let err = controller.admit(&fx.envelope).unwrap_err();
        assert_eq!(err.stage(), AdmissionStage::Volume, "{err}");
        assert!(
            err.to_string().contains("permission") || err.to_string().contains("writable"),
            "{err}"
        );
        assert_staging_untouched(&fx);
    }
    fs::set_permissions(&fx.staging_root, fs::Permissions::from_mode(0o750)).unwrap();
}

#[test]
fn project_quota_admission_uses_remaining_limit_on_ext4_and_xfs() {
    for filesystem in ["ext4", "xfs"] {
        let fx = Fixture::new(&format!("project-quota-{filesystem}"), [11, 13, 17]);
        let mut snapshot = fx.snapshot();
        snapshot.mount_point = PathBuf::from("/");
        snapshot.filesystem = filesystem.to_owned();
        snapshot.project_quota = Some(sysupdate_rsync_ingress::quota::ProjectQuota {
            project_id: Some(73),
            limit_bytes: 10_000_000,
            available_bytes: 10_000_000,
        });
        let mut config = fx.config();
        config.expected_filesystem = filesystem.to_owned();
        let controller = AdmissionController::new(
            config.clone(),
            FakeProbe {
                result: Ok(snapshot.clone()),
            },
        )
        .unwrap();
        let guard = controller
            .admit(&fx.envelope)
            .expect("project quota directory on a shared filesystem must be admitted");
        guard.cleanup().unwrap();

        snapshot.total_bytes = 2_000_000;
        snapshot.available_bytes = 1_000;
        snapshot.project_quota = Some(sysupdate_rsync_ingress::quota::ProjectQuota {
            project_id: Some(73),
            limit_bytes: 2_000_000,
            available_bytes: 1_000,
        });
        let controller = AdmissionController::new(
            config,
            FakeProbe {
                result: Ok(snapshot),
            },
        )
        .unwrap();
        let error = controller.admit(&fx.envelope).unwrap_err();
        assert_eq!(error.stage(), AdmissionStage::Capacity, "{error}");
        assert!(error.to_string().contains("available"), "{error}");
        assert!(!fx.inbox_dir.exists());
        let entries: Vec<_> = fs::read_dir(&fx.staging_root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| name != ".admission.lock")
            .collect();
        assert!(
            entries.is_empty(),
            "unexpected staging entries: {entries:?}"
        );
    }
}

#[test]
fn rejects_shared_filesystem_capacity_without_a_project_quota() {
    let fx = Fixture::new("shared-no-quota", [11, 13, 17]);
    let snapshot = VolumeSnapshot {
        mount_point: PathBuf::from("/var"),
        ..fx.snapshot()
    };
    let mut config = fx.config();
    config.expected_mount_point = PathBuf::from("/var");
    let controller = AdmissionController::new(
        config,
        FakeProbe {
            result: Ok(snapshot),
        },
    )
    .unwrap();
    let error = controller.admit(&fx.envelope).unwrap_err();
    assert_eq!(error.stage(), AdmissionStage::Volume, "{error}");
    assert!(
        error.to_string().contains("project quota")
            || error.to_string().contains("dedicated mount"),
        "{error}"
    );
    assert_staging_untouched(&fx);
}

#[test]
fn enforces_rounded_peak_budget_including_trusted_copy_metadata_and_headroom() {
    let fx = Fixture::new("peak", [1, 4097, 8192]);
    let plan = plan_storage(&fx.manifest, 4096, 500, 1000).unwrap();
    let rounded = 4096 + 8192 + 8192;
    assert_eq!(plan.block_size(), 4096);
    assert_eq!(plan.rounded_declared_bytes(), rounded);
    assert_eq!(plan.trusted_copy_bytes(), rounded);
    assert_eq!(plan.metadata_reserve_bytes(), 500);
    assert_eq!(plan.headroom_bytes(), 1000);
    let peak = rounded * 2 + 500 + 1000;
    assert_eq!(plan.peak_bytes(), peak);

    let base = fx.snapshot();
    let exact = VolumeSnapshot {
        total_bytes: fx.config().minimum_capacity_bytes,
        available_bytes: peak,
        ..base.clone()
    };
    let controller = fx.controller_with(exact);
    let guard = controller.admit(&fx.envelope).expect("exact peak must fit");
    assert_eq!(guard.plan(), &plan);
    guard.cleanup().unwrap();

    let short = VolumeSnapshot {
        total_bytes: fx.config().minimum_capacity_bytes,
        available_bytes: peak - 1,
        ..base.clone()
    };
    let controller = fx.controller_with(short);
    let err = controller.admit(&fx.envelope).unwrap_err();
    assert_eq!(err.stage(), AdmissionStage::Capacity, "{err}");
    let text = err.to_string();
    assert!(
        text.contains("capacity") || text.contains("available"),
        "{text}"
    );
    assert!(!fx.inbox_dir.exists());
    let entries: Vec<_> = fs::read_dir(&fx.staging_root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name != ".admission.lock")
        .collect();
    assert!(
        entries.is_empty(),
        "unexpected staging entries: {entries:?}"
    );
}

#[test]
fn rejects_storage_budget_overflow_before_writes() {
    let fx = Fixture::new("overflow", [11, 13, 17]);
    let [root_name, verity_name, uki_name] = artifact_names();
    let huge = 4_000_000_000_000_000_000u64;
    let digest = "0".repeat(64);
    let wire = format!(
        "format 1\ntarget {TARGET}\nversion {VERSION}\n{huge} {digest} {root_name}\n{huge} {digest} {verity_name}\n{huge} {digest} {uki_name}\n"
    );
    let envelope = sign_raw_manifest(wire.as_bytes(), &fx.cert, &fx.key);
    assert!(verify_envelope(&envelope, &fx.cert, TARGET).is_ok());

    let controller = fx.controller();
    let err = controller.admit(&envelope).unwrap_err();
    assert_eq!(err.stage(), AdmissionStage::Capacity, "{err}");
    assert!(err.to_string().contains("overflow"), "{err}");
    assert_staging_untouched(&fx);
}

#[test]
fn rejects_unsafe_or_non_fresh_inbox_state_without_mutating_it() {
    let fx = Fixture::new("unsafe", [11, 13, 17]);
    let controller = fx.controller();

    let prepare_private_inbox = || {
        fs::create_dir(&fx.inbox_dir).unwrap();
        fs::set_permissions(&fx.inbox_dir, fs::Permissions::from_mode(0o770)).unwrap();
    };

    // Non-empty leftover regular file is not a fresh inbox.
    prepare_private_inbox();
    let leftover = fx.inbox_dir.join("leftover.root.zst");
    fs::write(&leftover, b"x").unwrap();
    let err = controller.admit(&fx.envelope).unwrap_err();
    assert_eq!(err.stage(), AdmissionStage::Inbox, "{err}");
    assert!(
        err.to_string().contains("regular") || err.to_string().contains("fresh"),
        "{err}"
    );
    assert!(
        leftover.exists(),
        "rejected admission must not mutate inbox"
    );
    fs::remove_dir_all(&fx.inbox_dir).unwrap();

    // Nested directory entry.
    prepare_private_inbox();
    let nested = fx.inbox_dir.join("nested");
    fs::create_dir(&nested).unwrap();
    let err = controller.admit(&fx.envelope).unwrap_err();
    assert_eq!(err.stage(), AdmissionStage::Inbox, "{err}");
    assert!(err.to_string().contains("directory"), "{err}");
    assert!(nested.exists());
    fs::remove_dir_all(&fx.inbox_dir).unwrap();

    // Symlink entry must be refused without being followed.
    prepare_private_inbox();
    let outside = fx.test_dir.join("outside");
    fs::write(&outside, b"safe outside data").unwrap();
    let link = fx.inbox_dir.join("link");
    symlink(&outside, &link).unwrap();
    let err = controller.admit(&fx.envelope).unwrap_err();
    assert_eq!(err.stage(), AdmissionStage::Inbox, "{err}");
    assert!(err.to_string().contains("symlink"), "{err}");
    assert_eq!(fs::read(&outside).unwrap(), b"safe outside data");
    fs::remove_file(&link).unwrap();
    fs::remove_dir(&fx.inbox_dir).unwrap();

    // Special (FIFO) file entry.
    prepare_private_inbox();
    let fifo = fx.inbox_dir.join("pipe");
    let fifo_c = CString::new(fifo.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo_c.as_ptr(), 0o600) }, 0);
    let err = controller.admit(&fx.envelope).unwrap_err();
    assert_eq!(err.stage(), AdmissionStage::Inbox, "{err}");
    assert!(err.to_string().contains("special"), "{err}");
    fs::remove_file(&fifo).unwrap();
    fs::remove_dir(&fx.inbox_dir).unwrap();

    // Inbox path itself is a symlink.
    let real_inbox = fx.staging_root.join("real-inbox");
    fs::create_dir(&real_inbox).unwrap();
    fs::set_permissions(&real_inbox, fs::Permissions::from_mode(0o770)).unwrap();
    symlink(&real_inbox, &fx.inbox_dir).unwrap();
    let err = controller.admit(&fx.envelope).unwrap_err();
    assert_eq!(err.stage(), AdmissionStage::Inbox, "{err}");
    assert!(err.to_string().contains("symlink"), "{err}");
    assert!(real_inbox.is_dir());
    fs::remove_file(&fx.inbox_dir).unwrap();
    fs::remove_dir(&real_inbox).unwrap();

    // Inbox path is a regular file.
    fs::write(&fx.inbox_dir, b"not a directory").unwrap();
    let err = controller.admit(&fx.envelope).unwrap_err();
    assert_eq!(err.stage(), AdmissionStage::Inbox, "{err}");
    assert!(err.to_string().contains("directory"), "{err}");
    fs::remove_file(&fx.inbox_dir).unwrap();

    // Existing inbox with incorrect permissions is refused.
    for bad_mode in [0o755, 0o700, 0o771, 0o777] {
        prepare_private_inbox();
        fs::set_permissions(&fx.inbox_dir, fs::Permissions::from_mode(bad_mode)).unwrap();
        let err = controller.admit(&fx.envelope).unwrap_err();
        assert_eq!(err.stage(), AdmissionStage::Inbox, "{err}");
        assert!(
            err.to_string().contains("permission") || err.to_string().contains("mode"),
            "{err}"
        );
        fs::remove_dir_all(&fx.inbox_dir).unwrap();
    }
}

#[test]
fn cleanup_removes_unverified_inbox_without_touching_other_data() {
    let fx = Fixture::new("cleanup", [11, 13, 17]);
    let controller = fx.controller();
    let guard = controller.admit(&fx.envelope).unwrap();

    let payload = fx.inbox_dir.join(fx.manifest.artifacts()[0].basename());
    fs::write(&payload, b"unverified payload bytes").unwrap();

    let accepted_dir = fx.staging_root.join("accepted");
    fs::create_dir(&accepted_dir).unwrap();
    let accepted = accepted_dir.join("keep");
    fs::write(&accepted, b"accepted data").unwrap();
    let outside = fx.staging_root.join("outside-data");
    fs::write(&outside, b"outside data").unwrap();
    let escape = fx.inbox_dir.join("escape");
    symlink(&outside, &escape).unwrap();

    // Non-flat entries are refused while the session is active.
    let err = guard.validate_inbox_flat().unwrap_err();
    assert_eq!(err.stage(), AdmissionStage::Inbox, "{err}");
    assert!(err.to_string().contains("symlink"), "{err}");

    guard.cleanup().unwrap();
    assert!(!fx.inbox_dir.exists());
    assert_eq!(fs::read(&accepted).unwrap(), b"accepted data");
    assert_eq!(fs::read(&outside).unwrap(), b"outside data");

    let next = controller.admit(&fx.envelope).unwrap();
    next.cleanup().unwrap();
}

#[test]
fn cleanup_refuses_if_inbox_became_a_symlink() {
    let fx = Fixture::new("cleanup-symlink", [11, 13, 17]);
    let controller = fx.controller();
    let guard = controller.admit(&fx.envelope).unwrap();

    let sibling = fx.staging_root.join("accepted");
    fs::create_dir(&sibling).unwrap();
    fs::write(sibling.join("keep"), b"keep").unwrap();

    fs::rename(&fx.inbox_dir, fx.staging_root.join("moved-inbox")).unwrap();
    symlink(&sibling, &fx.inbox_dir).unwrap();

    let err = guard.cleanup().unwrap_err();
    assert_eq!(err.stage(), AdmissionStage::Cleanup, "{err}");
    assert_eq!(fs::read(sibling.join("keep")).unwrap(), b"keep");
    assert!(sibling.read_dir().unwrap().next().is_some());
}

#[test]
fn validates_configuration_before_use() {
    let fx = Fixture::new("config", [11, 13, 17]);
    let base = fx.config();
    let probe = || FakeProbe {
        result: Ok(fx.snapshot()),
    };

    let check = |cfg: AdmissionConfig, needle: &str| {
        let err = AdmissionController::new(cfg, probe()).unwrap_err();
        assert_eq!(err.stage(), AdmissionStage::Config, "{err}");
        assert!(err.to_string().contains(needle), "{err}");
    };

    check(
        AdmissionConfig {
            staging_root: PathBuf::from("relative/volume"),
            ..base.clone()
        },
        "staging root",
    );
    check(
        AdmissionConfig {
            staging_root: PathBuf::from("/"),
            ..base.clone()
        },
        "staging root",
    );
    check(
        AdmissionConfig {
            staging_root: PathBuf::from("/tmp/a/../b"),
            ..base.clone()
        },
        "staging root",
    );
    check(
        AdmissionConfig {
            inbox_dir: base.staging_root.join("..").join("escape"),
            ..base.clone()
        },
        "inbox",
    );
    check(
        AdmissionConfig {
            inbox_dir: base.staging_root.clone(),
            ..base.clone()
        },
        "inbox",
    );
    check(
        AdmissionConfig {
            expected_mount_point: PathBuf::from("relative-mount"),
            ..base.clone()
        },
        "mount",
    );
    check(
        AdmissionConfig {
            minimum_capacity_bytes: 0,
            ..base.clone()
        },
        "capacity",
    );
    check(
        AdmissionConfig {
            headroom_bytes: 0,
            ..base.clone()
        },
        "headroom",
    );
    check(
        AdmissionConfig {
            metadata_reserve_bytes: 0,
            ..base.clone()
        },
        "metadata",
    );
    check(
        AdmissionConfig {
            expected_filesystem: String::new(),
            ..base.clone()
        },
        "filesystem",
    );
    check(
        AdmissionConfig {
            expected_target: String::new(),
            ..base.clone()
        },
        "target",
    );
    check(
        AdmissionConfig {
            expected_device_id: 0,
            ..base.clone()
        },
        "device",
    );
    check(
        AdmissionConfig {
            pinned_release_cert: PathBuf::from("relative-cert.pem"),
            ..base.clone()
        },
        "certificate",
    );
    check(
        AdmissionConfig {
            expected_owner: Some((current_owner().0, current_owner().1.wrapping_add(1))),
            ..base.clone()
        },
        "group",
    );
}

#[test]
fn admission_errors_report_stage_without_leaking_secret_material() {
    let fx = Fixture::new("redaction", [11, 13, 17]);
    let controller = fx.controller();

    let secret = b"TOP-SECRET-CREDENTIAL-AND-RAW-SIGNATURE-INPUT";
    let err = controller.admit(secret).unwrap_err();
    let text = err.to_string();
    assert!(text.contains("stage verification"), "{text}");
    assert!(!text.contains("TOP-SECRET"), "{text}");
    assert!(!text.contains("RAW-SIGNATURE"), "{text}");

    // Verification failure from a wrong signer must not echo the certificate
    // or envelope bytes.
    let (attacker_cert, attacker_key) = generate_signer(&fx.test_dir, "attacker");
    let wrong_signer = sign_envelope(&fx.manifest, &attacker_cert, &attacker_key).unwrap();
    let err = controller.admit(&wrong_signer).unwrap_err();
    let text = err.to_string();
    assert!(text.contains("stage verification"), "{text}");
    let cert_text = fs::read(&attacker_cert).unwrap();
    let cert_preview = String::from_utf8_lossy(&cert_text[..cert_text.len().min(64)]).to_string();
    assert!(!text.contains(&cert_preview), "{text}");
    assert!(!text.contains(&hex_digest(&wrong_signer)), "{text}");

    // Wrong-volume failures also report their stage and actionable reason.
    let bad = VolumeSnapshot {
        device_id: 1,
        ..fx.snapshot()
    };
    let err = fx.controller_with(bad).admit(&fx.envelope).unwrap_err();
    let text = err.to_string();
    assert!(text.contains("stage volume"), "{text}");
    assert!(!text.contains("TOP-SECRET"), "{text}");
}

#[test]
fn system_probe_observes_real_fixture_volume() {
    let fx = Fixture::new("system-probe", [11, 13, 17]);
    let snapshot = SystemVolumeProbe
        .inspect(&fx.staging_root)
        .expect("inspect fixture filesystem");
    assert!(snapshot.block_size > 0);
    assert!(snapshot.total_bytes >= snapshot.available_bytes);
    assert!(snapshot.available_bytes > 0);
    assert!(!snapshot.filesystem.is_empty());
    assert!(snapshot.mount_point.is_absolute());
    let dev = fs::metadata(&fx.staging_root).unwrap().dev();
    assert_eq!(snapshot.device_id, dev);
}
