//! Admission and bounded storage enforcement for received releases.
//!
//! Lifecycle boundary used by later rsyncd wiring (tasks 3.1/4.2):
//! - `early exec` stores the opaque signed envelope (`--early-input`) outside
//!   the exported tree for the transfer; it never grants admission.
//! - `pre-xfer exec` verifies the envelope against operator-pinned release
//!   certificate material and calls [`AdmissionController::admit`] before any
//!   payload write. A successful admission allocates one flat inbox that is
//!   owned by the publisher and shared-group writable for the rsync daemon
//!   identity, and holds the exclusive session guard through transfer,
//!   verification, publication, and post-hook cleanup.
//! - The post hook and startup recovery must call [`AdmissionGuard::cleanup`]
//!   on every exit path; dropping the guard performs the same inbox removal
//!   and releases the exclusive session lock. The publisher, not this
//!   admission layer, owns trusted copies, publication, and ready state.

use std::ffi::CString;
use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Component, Path, PathBuf};

use crate::release::{
    MAX_ENVELOPE_BYTES, MAX_MANIFEST_BYTES, ReleaseError, ReleaseManifest, Sha256Digest,
    verify_envelope,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdmissionStage {
    Config,
    Verification,
    Admission,
    Volume,
    Capacity,
    Inbox,
    Cleanup,
}

impl AdmissionStage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Config => "config",
            Self::Verification => "verification",
            Self::Admission => "admission",
            Self::Volume => "volume",
            Self::Capacity => "capacity",
            Self::Inbox => "inbox",
            Self::Cleanup => "cleanup",
        }
    }
}

/// Stage-specific admission failure with an actionable, sanitized reason.
/// Credentials, raw envelope bytes, and signature inputs are never included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdmissionError {
    stage: AdmissionStage,
    reason: String,
}

impl AdmissionError {
    pub fn new(stage: AdmissionStage, reason: impl Into<String>) -> Self {
        Self {
            stage,
            reason: reason.into(),
        }
    }

    pub fn stage(&self) -> AdmissionStage {
        self.stage
    }

    pub fn reason(&self) -> &str {
        &self.reason
    }
}

impl fmt::Display for AdmissionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "admission failed at stage {}: {}",
            self.stage.as_str(),
            self.reason
        )
    }
}

impl std::error::Error for AdmissionError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeSnapshot {
    pub mount_point: PathBuf,
    pub device_id: u64,
    pub filesystem: String,
    pub block_size: u64,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub filesystem_total_bytes: u64,
    pub filesystem_available_bytes: u64,
    pub project_quota: Option<crate::quota::ProjectQuota>,
}

/// Injectable filesystem/mount probe seam for deterministic admission tests.
pub trait VolumeProbe {
    fn inspect(&self, staging_root: &Path) -> Result<VolumeSnapshot, AdmissionError>;
}

/// Real filesystem probe used by the receiver service.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemVolumeProbe;

impl VolumeProbe for SystemVolumeProbe {
    fn inspect(&self, staging_root: &Path) -> Result<VolumeSnapshot, AdmissionError> {
        let metadata = fs::symlink_metadata(staging_root).map_err(|error| {
            AdmissionError::new(
                AdmissionStage::Volume,
                format!(
                    "expected staging root {} is unavailable: {error}",
                    staging_root.display()
                ),
            )
        })?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(AdmissionError::new(
                AdmissionStage::Volume,
                "expected staging root is not a regular directory".to_owned(),
            ));
        }
        let canonical = fs::canonicalize(staging_root).map_err(|error| {
            AdmissionError::new(
                AdmissionStage::Volume,
                format!("cannot resolve staging root: {error}"),
            )
        })?;
        let mount_point = find_mount_point(&canonical)?;
        let stats = statfs_volume(&canonical)?;
        let mount_stats = if mount_point == canonical {
            stats.clone()
        } else {
            statfs_volume(&mount_point)?
        };
        let device_id = fs::metadata(&canonical)
            .map_err(|error| {
                AdmissionError::new(
                    AdmissionStage::Volume,
                    format!("cannot inspect staging root device: {error}"),
                )
            })?
            .dev();
        let project_marker = crate::quota::project_id(&canonical).map_err(volume_error)?;
        let quota_is_effective = stats.total_bytes < mount_stats.total_bytes;
        let project_quota =
            if quota_is_effective || (mount_point == canonical && project_marker.is_some()) {
                Some(crate::quota::ProjectQuota {
                    project_id: project_marker,
                    limit_bytes: stats.total_bytes,
                    available_bytes: stats.available_bytes,
                })
            } else {
                None
            };
        Ok(VolumeSnapshot {
            mount_point,
            device_id,
            filesystem: stats.filesystem,
            block_size: stats.block_size,
            total_bytes: stats.total_bytes,
            available_bytes: stats.available_bytes,
            filesystem_total_bytes: mount_stats.total_bytes,
            filesystem_available_bytes: mount_stats.available_bytes,
            project_quota,
        })
    }
}

#[derive(Debug, Clone)]
struct VolumeStats {
    filesystem: String,
    block_size: u64,
    total_bytes: u64,
    available_bytes: u64,
}

fn volume_error(reason: impl Into<String>) -> AdmissionError {
    AdmissionError::new(AdmissionStage::Volume, reason)
}

fn find_mount_point(canonical: &Path) -> Result<PathBuf, AdmissionError> {
    let root_dev = fs::metadata(canonical)
        .map_err(|error| volume_error(format!("cannot inspect staging device: {error}")))?
        .dev();
    let mut current = canonical.to_path_buf();
    while let Some(parent) = current.parent() {
        if parent == current {
            break;
        }
        match fs::metadata(parent) {
            Ok(metadata) if metadata.dev() == root_dev => {
                current = parent.to_path_buf();
            }
            _ => break,
        }
    }
    Ok(current)
}

fn statfs_path(path: &Path) -> Result<CString, AdmissionError> {
    CString::new(path.as_os_str().as_bytes())
        .map_err(|_| volume_error("staging root path contains an interior NUL byte"))
}

#[cfg(target_os = "linux")]
fn statfs_volume(path: &Path) -> Result<VolumeStats, AdmissionError> {
    let c_path = statfs_path(path)?;
    let mut raw = std::mem::MaybeUninit::<libc::statfs>::zeroed();
    if unsafe { libc::statfs(c_path.as_ptr(), raw.as_mut_ptr()) } != 0 {
        return Err(volume_error(format!(
            "cannot inspect staging filesystem capacity: {}",
            io::Error::last_os_error()
        )));
    }
    let raw = unsafe { raw.assume_init() };
    let block_size = if raw.f_frsize != 0 {
        raw.f_frsize as u64
    } else {
        raw.f_bsize as u64
    };
    if block_size == 0 {
        return Err(volume_error(
            "staging filesystem reported a zero block size",
        ));
    }
    let total_bytes = (raw.f_blocks as u64)
        .checked_mul(block_size)
        .ok_or_else(|| volume_error("staging filesystem total capacity overflows"))?;
    let available_bytes = (raw.f_bavail as u64)
        .checked_mul(block_size)
        .ok_or_else(|| volume_error("staging filesystem available capacity overflows"))?;
    Ok(VolumeStats {
        filesystem: linux_filesystem_name(raw.f_type as u64),
        block_size,
        total_bytes,
        available_bytes,
    })
}

#[cfg(target_os = "linux")]
fn linux_filesystem_name(magic: u64) -> String {
    match magic {
        0xEF53 => "ext4".to_owned(),
        0x9123683E => "btrfs".to_owned(),
        0x58465342 => "xfs".to_owned(),
        0x01021994 => "tmpfs".to_owned(),
        0x794C7630 => "overlay".to_owned(),
        0x2FC12FC1 => "zfs".to_owned(),
        other => format!("unknown-{other:#x}"),
    }
}

#[cfg(target_os = "macos")]
fn statfs_volume(path: &Path) -> Result<VolumeStats, AdmissionError> {
    let c_path = statfs_path(path)?;
    let mut raw = std::mem::MaybeUninit::<libc::statfs>::zeroed();
    if unsafe { libc::statfs(c_path.as_ptr(), raw.as_mut_ptr()) } != 0 {
        return Err(volume_error(format!(
            "cannot inspect staging filesystem capacity: {}",
            io::Error::last_os_error()
        )));
    }
    let raw = unsafe { raw.assume_init() };
    let block_size = raw.f_bsize as u64;
    if block_size == 0 {
        return Err(volume_error(
            "staging filesystem reported a zero block size",
        ));
    }
    let total_bytes = (raw.f_blocks as u64)
        .checked_mul(block_size)
        .ok_or_else(|| volume_error("staging filesystem total capacity overflows"))?;
    let available_bytes = (raw.f_bavail as u64)
        .checked_mul(block_size)
        .ok_or_else(|| volume_error("staging filesystem available capacity overflows"))?;
    let filesystem = unsafe { std::ffi::CStr::from_ptr(raw.f_fstypename.as_ptr()) }
        .to_string_lossy()
        .into_owned();
    Ok(VolumeStats {
        filesystem,
        block_size,
        total_bytes,
        available_bytes,
    })
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn statfs_volume(_path: &Path) -> Result<VolumeStats, AdmissionError> {
    Err(volume_error(
        "staging volume inspection is unsupported on this platform; refusing admission",
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdmissionConfig {
    pub staging_root: PathBuf,
    pub inbox_dir: PathBuf,
    pub inbox_gid: u32,
    pub expected_mount_point: PathBuf,
    pub expected_device_id: u64,
    pub expected_filesystem: String,
    pub minimum_capacity_bytes: u64,
    pub metadata_reserve_bytes: u64,
    pub headroom_bytes: u64,
    pub expected_owner: Option<(u32, u32)>,
    pub expected_target: String,
    pub pinned_release_cert: PathBuf,
}

impl AdmissionConfig {
    pub fn validate(&self) -> Result<(), AdmissionError> {
        validate_safe_absolute_path(&self.staging_root, "staging root")?;
        validate_safe_absolute_path(&self.inbox_dir, "inbox directory")?;
        if self.inbox_dir == self.staging_root || !self.inbox_dir.starts_with(&self.staging_root) {
            return Err(config_error(
                "inbox directory must be a path strictly below the staging root",
            ));
        }
        validate_safe_absolute_path(&self.expected_mount_point, "expected mount point")?;
        if self.expected_device_id == 0 {
            return Err(config_error("expected device id must be nonzero"));
        }
        if !matches!(self.expected_filesystem.as_str(), "ext4" | "xfs") {
            return Err(config_error("expected filesystem must be ext4 or xfs"));
        }
        if self.minimum_capacity_bytes == 0 {
            return Err(config_error("minimum capacity must be nonzero"));
        }
        if self.metadata_reserve_bytes == 0 {
            return Err(config_error("metadata reserve must be nonzero"));
        }
        if self.headroom_bytes == 0 {
            return Err(config_error("configured headroom must be nonzero"));
        }
        validate_config_token(&self.expected_target, "expected release target")?;
        validate_safe_absolute_path(&self.pinned_release_cert, "pinned release certificate")?;
        if let Some((_, gid)) = self.expected_owner {
            if gid != self.inbox_gid {
                return Err(config_error(
                    "expected staging root group must match the configured shared inbox group",
                ));
            }
        }
        Ok(())
    }
}

fn config_error(reason: impl Into<String>) -> AdmissionError {
    AdmissionError::new(AdmissionStage::Config, reason)
}

pub(crate) fn validate_safe_absolute_path(path: &Path, label: &str) -> Result<(), AdmissionError> {
    if !path.is_absolute() {
        return Err(config_error(format!("{label} must be an absolute path")));
    }
    let mut normal_components = 0usize;
    for component in path.components() {
        match component {
            Component::RootDir => {}
            Component::Normal(name) => {
                if name.is_empty() {
                    return Err(config_error(format!(
                        "{label} must not contain empty path components"
                    )));
                }
                normal_components += 1;
            }
            Component::CurDir | Component::ParentDir | Component::Prefix(_) => {
                return Err(config_error(format!(
                    "{label} must not contain '.', '..', or a path prefix"
                )));
            }
        }
    }
    if normal_components == 0 {
        return Err(config_error(format!(
            "{label} must name a directory below the filesystem root"
        )));
    }
    Ok(())
}

fn validate_config_token(value: &str, label: &str) -> Result<(), AdmissionError> {
    if value.is_empty() || value.len() > 64 {
        return Err(config_error(format!(
            "{label} must be a non-empty token of at most 64 characters"
        )));
    }
    let bytes = value.as_bytes();
    if !bytes[0].is_ascii_alphanumeric()
        || !bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err(config_error(format!(
            "{label} must start with an alphanumeric and contain only [A-Za-z0-9._-]"
        )));
    }
    if value.contains("..") {
        return Err(config_error(format!("{label} must not contain '..'")));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoragePlan {
    block_size: u64,
    rounded_declared_bytes: u64,
    trusted_copy_bytes: u64,
    metadata_reserve_bytes: u64,
    headroom_bytes: u64,
    peak_bytes: u64,
}

impl StoragePlan {
    pub fn block_size(&self) -> u64 {
        self.block_size
    }

    pub fn rounded_declared_bytes(&self) -> u64 {
        self.rounded_declared_bytes
    }

    pub fn trusted_copy_bytes(&self) -> u64 {
        self.trusted_copy_bytes
    }

    pub fn metadata_reserve_bytes(&self) -> u64 {
        self.metadata_reserve_bytes
    }

    pub fn headroom_bytes(&self) -> u64 {
        self.headroom_bytes
    }

    pub fn peak_bytes(&self) -> u64 {
        self.peak_bytes
    }
}

fn capacity_error(reason: impl Into<String>) -> AdmissionError {
    AdmissionError::new(AdmissionStage::Capacity, reason)
}

/// Computes the peak bytes required to admit and verify one signed release:
/// the per-file block-rounded declaration, one full trusted copy in
/// publisher-owned storage, ephemeral hook metadata, and configured headroom.
pub fn plan_storage(
    manifest: &ReleaseManifest,
    block_size: u64,
    metadata_reserve_bytes: u64,
    headroom_bytes: u64,
) -> Result<StoragePlan, AdmissionError> {
    if block_size == 0 {
        return Err(capacity_error(
            "staging block size must be nonzero for budget planning",
        ));
    }
    let mut rounded_declared_bytes = 0u64;
    for artifact in manifest.artifacts() {
        let rounded = round_up_to_block(artifact.length(), block_size)?;
        rounded_declared_bytes = rounded_declared_bytes.checked_add(rounded).ok_or_else(|| {
            capacity_error("rounded declared upload size overflows storage budget")
        })?;
    }
    let trusted_copy_bytes = rounded_declared_bytes;
    let peak_bytes = rounded_declared_bytes
        .checked_add(trusted_copy_bytes)
        .and_then(|value| value.checked_add(metadata_reserve_bytes))
        .and_then(|value| value.checked_add(headroom_bytes))
        .ok_or_else(|| capacity_error("peak storage budget arithmetic overflow"))?;
    Ok(StoragePlan {
        block_size,
        rounded_declared_bytes,
        trusted_copy_bytes,
        metadata_reserve_bytes,
        headroom_bytes,
        peak_bytes,
    })
}

fn round_up_to_block(bytes: u64, block_size: u64) -> Result<u64, AdmissionError> {
    let remainder = bytes % block_size;
    if remainder == 0 {
        return Ok(bytes);
    }
    bytes
        .checked_add(block_size - remainder)
        .ok_or_else(|| capacity_error("rounded artifact size overflows storage budget"))
}

#[derive(Debug)]
pub struct AdmissionController<P: VolumeProbe> {
    config: AdmissionConfig,
    probe: P,
}

impl<P: VolumeProbe> AdmissionController<P> {
    pub fn new(config: AdmissionConfig, probe: P) -> Result<Self, AdmissionError> {
        config.validate()?;
        Ok(Self { config, probe })
    }

    pub fn config(&self) -> &AdmissionConfig {
        &self.config
    }

    /// Validates the configured staging volume (mount point, device,
    /// filesystem, capacity, ownership, and mode) without writing state.
    /// Startup calls this before exposing the publisher handoff listener so a
    /// missing or misplaced volume fails closed before any service is bound.
    pub fn validate_volume(&self) -> Result<(), AdmissionError> {
        self.validated_volume().map(|_| ())
    }

    /// Verifies the signed envelope and, before any payload write, checks the
    /// bounded volume, capacity budget, and fresh flat inbox. Holding the
    /// returned guard serializes admission through post-transfer cleanup.
    pub fn admit(&self, envelope: &[u8]) -> Result<AdmissionGuard, AdmissionError> {
        let verified = verify_envelope(
            envelope,
            &self.config.pinned_release_cert,
            &self.config.expected_target,
        )
        .map_err(|error| {
            AdmissionError::new(AdmissionStage::Verification, verification_reason(error))
        })?;

        // Read-only checks happen before the lock file is created so a wrong
        // or unavailable volume is never written to.
        let snapshot = self.validated_volume()?;
        let plan = plan_storage(
            verified.manifest(),
            snapshot.block_size,
            self.config.metadata_reserve_bytes,
            self.config.headroom_bytes,
        )?;
        ensure_capacity(&plan, &snapshot)?;

        let lock_file = self.acquire_lock()?;

        // Re-check under the exclusive lock so capacity and inbox state are
        // serialized with any previous session's cleanup.
        let snapshot = self.validated_volume()?;
        let plan = plan_storage(
            verified.manifest(),
            snapshot.block_size,
            self.config.metadata_reserve_bytes,
            self.config.headroom_bytes,
        )?;
        ensure_capacity(&plan, &snapshot)?;
        self.prepare_inbox()?;

        Ok(AdmissionGuard {
            manifest: verified.manifest().clone(),
            envelope_sha256: verified.envelope_sha256(),
            plan,
            inbox_dir: self.config.inbox_dir.clone(),
            _lock_file: lock_file,
            active: true,
        })
    }

    fn validated_volume(&self) -> Result<VolumeSnapshot, AdmissionError> {
        let snapshot = self.probe.inspect(&self.config.staging_root)?;
        validate_staging_root(&self.config)?;
        validate_volume_snapshot(&self.config, &snapshot)?;
        Ok(snapshot)
    }

    fn acquire_lock(&self) -> Result<ExclusiveFlock, AdmissionError> {
        acquire_admission_lock(&self.config.staging_root)
    }

    fn prepare_inbox(&self) -> Result<(), AdmissionError> {
        match fs::symlink_metadata(&self.config.inbox_dir) {
            Ok(metadata) => {
                validate_existing_inbox(&self.config, &metadata)?;
                inspect_inbox_is_empty(&self.config.inbox_dir)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                create_private_inbox(&self.config)
            }
            Err(error) => Err(inbox_error(format!(
                "cannot inspect inbox directory: {error}"
            ))),
        }
    }
}

impl AdmissionController<SystemVolumeProbe> {
    pub fn system(config: AdmissionConfig) -> Result<Self, AdmissionError> {
        Self::new(config, SystemVolumeProbe)
    }
}

/// Exclusive advisory `flock` handle. Unlocks explicitly on drop: a child
/// forked while the descriptor is open inherits a duplicate reference to the
/// same open file description, and `FD_CLOEXEC` only closes it after `exec`, so
/// closing our descriptor alone would leave the lock held until the child
/// execs. Explicit `LOCK_UN` releases the lock immediately for all references.
#[derive(Debug)]
pub(crate) struct ExclusiveFlock {
    file: File,
}

impl ExclusiveFlock {
    pub(crate) fn new(file: File) -> Self {
        Self { file }
    }
}

impl Drop for ExclusiveFlock {
    fn drop(&mut self) {
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

pub(crate) fn acquire_admission_lock(
    staging_root: &Path,
) -> Result<ExclusiveFlock, AdmissionError> {
    let lock_path = staging_root.join(".admission.lock");
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true);
    options.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    let file = options.open(&lock_path).map_err(|error| {
        AdmissionError::new(
            AdmissionStage::Admission,
            format!("cannot open admission lock: {error}"),
        )
    })?;
    let metadata = file.metadata().map_err(|error| {
        AdmissionError::new(
            AdmissionStage::Admission,
            format!("cannot inspect admission lock: {error}"),
        )
    })?;
    if !metadata.is_file() {
        return Err(AdmissionError::new(
            AdmissionStage::Admission,
            "admission lock path is not a regular file",
        ));
    }
    let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if result != 0 {
        let error = io::Error::last_os_error();
        let raw = error.raw_os_error();
        if error.kind() == io::ErrorKind::WouldBlock
            || raw == Some(libc::EWOULDBLOCK)
            || raw == Some(libc::EAGAIN)
        {
            return Err(AdmissionError::new(
                AdmissionStage::Admission,
                "another upload, publication, or recovery is active; refusing concurrent admission",
            ));
        }
        return Err(AdmissionError::new(
            AdmissionStage::Admission,
            format!("cannot lock admission session: {error}"),
        ));
    }
    Ok(ExclusiveFlock::new(file))
}

fn canonical_or_raw(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

pub(crate) fn validate_staging_root(config: &AdmissionConfig) -> Result<(), AdmissionError> {
    let metadata = fs::symlink_metadata(&config.staging_root).map_err(|error| {
        AdmissionError::new(
            AdmissionStage::Volume,
            format!("expected staging root is unavailable: {error}"),
        )
    })?;
    if metadata.file_type().is_symlink() {
        return Err(AdmissionError::new(
            AdmissionStage::Volume,
            "expected staging root is a symlink; refusing admission",
        ));
    }
    if !metadata.is_dir() {
        return Err(AdmissionError::new(
            AdmissionStage::Volume,
            "expected staging root is not a directory",
        ));
    }
    if metadata.mode() & 0o022 != 0 {
        return Err(AdmissionError::new(
            AdmissionStage::Volume,
            "staging root permissions must not be group- or world-writable",
        ));
    }
    if metadata.mode() & 0o777 != 0o750 {
        return Err(AdmissionError::new(
            AdmissionStage::Volume,
            "staging root permissions must be 0750 (owner rwx, shared group rx, no other access)",
        ));
    }
    if metadata.gid() != config.inbox_gid {
        return Err(AdmissionError::new(
            AdmissionStage::Volume,
            "staging root group does not match the configured shared inbox group",
        ));
    }
    if let Some((uid, gid)) = config.expected_owner {
        if metadata.uid() != uid || metadata.gid() != gid {
            return Err(AdmissionError::new(
                AdmissionStage::Volume,
                "staging root ownership does not match the configured owner",
            ));
        }
    }
    Ok(())
}

fn validate_volume_snapshot(
    config: &AdmissionConfig,
    snapshot: &VolumeSnapshot,
) -> Result<(), AdmissionError> {
    let staging_root = canonical_or_raw(&config.staging_root);
    let expected_mount = canonical_or_raw(&config.expected_mount_point);
    let actual_mount = canonical_or_raw(&snapshot.mount_point);
    let quota_directory_on_mount =
        snapshot.project_quota.is_some() && staging_root.starts_with(&actual_mount);
    if actual_mount != expected_mount
        && !(quota_directory_on_mount && expected_mount.starts_with(&actual_mount))
    {
        return Err(AdmissionError::new(
            AdmissionStage::Volume,
            format!(
                "staging root {} is neither the expected mount point nor a project-quota directory on its filesystem",
                config.expected_mount_point.display()
            ),
        ));
    }
    if actual_mount != staging_root && !quota_directory_on_mount {
        return Err(AdmissionError::new(
            AdmissionStage::Volume,
            "staging root is not a dedicated mount and has no usable project quota; shared filesystem free space cannot bound staging",
        ));
    }
    if snapshot.device_id != config.expected_device_id {
        return Err(AdmissionError::new(
            AdmissionStage::Volume,
            format!(
                "volume device id {} does not match expected device id {}",
                snapshot.device_id, config.expected_device_id
            ),
        ));
    }
    if snapshot.filesystem != config.expected_filesystem {
        return Err(AdmissionError::new(
            AdmissionStage::Volume,
            format!(
                "volume filesystem {} does not match expected filesystem {}",
                snapshot.filesystem, config.expected_filesystem
            ),
        ));
    }
    if snapshot.block_size == 0 {
        return Err(AdmissionError::new(
            AdmissionStage::Volume,
            "volume reported a zero block size",
        ));
    }
    if snapshot.total_bytes < config.minimum_capacity_bytes {
        return Err(AdmissionError::new(
            AdmissionStage::Volume,
            format!(
                "volume capacity {} bytes is below configured minimum capacity {} bytes",
                snapshot.total_bytes, config.minimum_capacity_bytes
            ),
        ));
    }
    if snapshot.available_bytes > snapshot.total_bytes {
        return Err(AdmissionError::new(
            AdmissionStage::Volume,
            "volume available bytes exceed total capacity",
        ));
    }
    Ok(())
}

fn ensure_capacity(plan: &StoragePlan, snapshot: &VolumeSnapshot) -> Result<(), AdmissionError> {
    if snapshot.available_bytes < plan.peak_bytes {
        return Err(capacity_error(format!(
            "insufficient staging capacity: peak usage {} bytes (rounded declaration {}, trusted copy {}, metadata {}, headroom {}) exceeds available {} bytes",
            plan.peak_bytes,
            plan.rounded_declared_bytes,
            plan.trusted_copy_bytes,
            plan.metadata_reserve_bytes,
            plan.headroom_bytes,
            snapshot.available_bytes
        )));
    }
    Ok(())
}

fn current_owner() -> (u32, u32) {
    unsafe { (libc::geteuid(), libc::getegid()) }
}

fn expected_inbox_uid(config: &AdmissionConfig) -> u32 {
    config
        .expected_owner
        .map(|(uid, _)| uid)
        .unwrap_or_else(|| current_owner().0)
}

fn inbox_error(reason: impl Into<String>) -> AdmissionError {
    AdmissionError::new(AdmissionStage::Inbox, reason)
}

fn validate_existing_inbox(
    config: &AdmissionConfig,
    metadata: &fs::Metadata,
) -> Result<(), AdmissionError> {
    if metadata.file_type().is_symlink() {
        return Err(inbox_error("inbox path is a symlink; refusing admission"));
    }
    if !metadata.is_dir() {
        return Err(inbox_error(
            "inbox path is not a directory; refusing admission",
        ));
    }
    if metadata.mode() & 0o777 != 0o770 {
        return Err(inbox_error(
            "inbox permissions must be 0770 (publisher owner and configured shared group only)",
        ));
    }
    if metadata.uid() != expected_inbox_uid(config) || metadata.gid() != config.inbox_gid {
        return Err(inbox_error(
            "inbox ownership does not match the publisher owner and shared group",
        ));
    }
    Ok(())
}

fn inspect_inbox_is_empty(inbox_dir: &Path) -> Result<(), AdmissionError> {
    let entries = fs::read_dir(inbox_dir)
        .map_err(|error| inbox_error(format!("cannot read inbox directory: {error}")))?;
    for entry in entries {
        let entry =
            entry.map_err(|error| inbox_error(format!("cannot inspect inbox entry: {error}")))?;
        let metadata = fs::symlink_metadata(entry.path()).map_err(|error| {
            inbox_error(format!("cannot inspect inbox entry metadata: {error}"))
        })?;
        let file_type = metadata.file_type();
        let kind = if file_type.is_symlink() {
            "symlink"
        } else if file_type.is_dir() {
            "directory"
        } else if file_type.is_file() {
            "regular file"
        } else {
            "special file"
        };
        return Err(inbox_error(format!(
            "inbox is not fresh: contains unexpected {kind} entry"
        )));
    }
    Ok(())
}

/// Ensures the rsync module inbox path exists with its contract ownership and
/// mode (0770 publisher owner and shared group) before a daemon connection
/// reaches the module. Existing directories are validated without requiring
/// them to be empty so this is safe while an admitted session is active.
pub fn ensure_inbox_directory(config: &AdmissionConfig) -> Result<(), AdmissionError> {
    match fs::symlink_metadata(&config.inbox_dir) {
        Ok(metadata) => validate_existing_inbox(config, &metadata),
        Err(error) if error.kind() == io::ErrorKind::NotFound => create_private_inbox(config),
        Err(error) => Err(inbox_error(format!(
            "cannot inspect inbox directory: {error}"
        ))),
    }
}

fn create_private_inbox(config: &AdmissionConfig) -> Result<(), AdmissionError> {
    let mut builder = DirBuilder::new();
    builder.mode(0o770);
    if let Err(error) = builder.create(&config.inbox_dir) {
        return Err(inbox_error(format!(
            "cannot allocate shared-group inbox: {error}"
        )));
    }
    let setup = (|| -> Result<(), AdmissionError> {
        let mut options = OpenOptions::new();
        options.read(true);
        options.custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY);
        let directory = options.open(&config.inbox_dir).map_err(|error| {
            inbox_error(format!("cannot open allocated inbox directory: {error}"))
        })?;
        let uid = expected_inbox_uid(config);
        if unsafe { libc::fchown(directory.as_raw_fd(), uid, config.inbox_gid) } != 0 {
            return Err(inbox_error(format!(
                "cannot set inbox ownership to the configured shared group: {}",
                io::Error::last_os_error()
            )));
        }
        if unsafe { libc::fchmod(directory.as_raw_fd(), 0o770 as libc::mode_t) } != 0 {
            return Err(inbox_error(format!(
                "cannot set shared inbox permissions: {}",
                io::Error::last_os_error()
            )));
        }
        let metadata = fs::symlink_metadata(&config.inbox_dir)
            .map_err(|error| inbox_error(format!("cannot inspect allocated inbox: {error}")))?;
        validate_existing_inbox(config, &metadata)?;
        inspect_inbox_is_empty(&config.inbox_dir)
    })();
    if let Err(error) = setup {
        if let Ok(metadata) = fs::symlink_metadata(&config.inbox_dir) {
            if metadata.is_dir() && !metadata.file_type().is_symlink() {
                let _ = fs::remove_dir(&config.inbox_dir);
            }
        }
        return Err(error);
    }
    Ok(())
}

#[derive(Debug)]
pub struct AdmissionGuard {
    manifest: ReleaseManifest,
    envelope_sha256: Sha256Digest,
    plan: StoragePlan,
    inbox_dir: PathBuf,
    _lock_file: ExclusiveFlock,
    active: bool,
}

impl AdmissionGuard {
    pub fn manifest(&self) -> &ReleaseManifest {
        &self.manifest
    }

    pub fn envelope_sha256(&self) -> Sha256Digest {
        self.envelope_sha256
    }

    pub fn plan(&self) -> &StoragePlan {
        &self.plan
    }

    pub fn inbox_path(&self) -> &Path {
        &self.inbox_dir
    }

    /// Accepts only flat regular-file entries in the active session inbox.
    pub fn validate_inbox_flat(&self) -> Result<(), AdmissionError> {
        let entries = fs::read_dir(&self.inbox_dir)
            .map_err(|error| inbox_error(format!("cannot read inbox directory: {error}")))?;
        for entry in entries {
            let entry = entry
                .map_err(|error| inbox_error(format!("cannot inspect inbox entry: {error}")))?;
            let metadata = fs::symlink_metadata(entry.path()).map_err(|error| {
                inbox_error(format!("cannot inspect inbox entry metadata: {error}"))
            })?;
            let file_type = metadata.file_type();
            if file_type.is_symlink() {
                return Err(inbox_error(
                    "inbox contains a symlink entry; refusing non-flat inbox",
                ));
            }
            if file_type.is_dir() {
                return Err(inbox_error(
                    "inbox contains a directory entry; refusing non-flat inbox",
                ));
            }
            if !file_type.is_file() {
                return Err(inbox_error(
                    "inbox contains a special-file entry; refusing non-flat inbox",
                ));
            }
        }
        Ok(())
    }

    /// Removes unverified inbox data without following symlinks or touching
    /// data outside the session inbox, then releases the exclusive lock.
    pub fn cleanup(mut self) -> Result<(), AdmissionError> {
        self.cleanup_internal()
    }

    fn cleanup_internal(&mut self) -> Result<(), AdmissionError> {
        if !self.active {
            return Ok(());
        }
        self.active = false;
        match fs::symlink_metadata(&self.inbox_dir) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(AdmissionError::new(
                    AdmissionStage::Cleanup,
                    format!("cannot inspect inbox during cleanup: {error}"),
                ));
            }
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return Err(AdmissionError::new(
                        AdmissionStage::Cleanup,
                        "inbox path became a symlink; refusing cleanup",
                    ));
                }
                if !metadata.is_dir() {
                    return Err(AdmissionError::new(
                        AdmissionStage::Cleanup,
                        "inbox path is not a directory; refusing cleanup",
                    ));
                }
                fs::remove_dir_all(&self.inbox_dir).map_err(|error| {
                    AdmissionError::new(
                        AdmissionStage::Cleanup,
                        format!("cannot remove unverified inbox: {error}"),
                    )
                })?;
            }
        }
        Ok(())
    }
}

impl Drop for AdmissionGuard {
    fn drop(&mut self) {
        let _ = self.cleanup_internal();
    }
}

pub(crate) fn verification_reason(error: ReleaseError) -> String {
    match error {
        ReleaseError::EnvelopeTooLarge(size) => {
            format!("release envelope is {size} bytes; limit is {MAX_ENVELOPE_BYTES} bytes")
        }
        ReleaseError::ManifestTooLarge(size) => {
            format!("signed manifest is {size} bytes; limit is {MAX_MANIFEST_BYTES} bytes")
        }
        ReleaseError::TargetMismatch { .. } => {
            "signed release target does not match the configured target".to_owned()
        }
        ReleaseError::InvalidSignature(_) => {
            "envelope is unsigned, malformed, or not signed by a pinned release certificate"
                .to_owned()
        }
        ReleaseError::Crypto(_) => "release verification cryptography failed".to_owned(),
        ReleaseError::Io(_) => {
            "release verification could not read configured pinned certificate material".to_owned()
        }
        ReleaseError::UnsupportedFormat(_) => {
            "signed release manifest uses an unsupported format".to_owned()
        }
        ReleaseError::InvalidTarget(_) => {
            "signed release manifest has an invalid target".to_owned()
        }
        ReleaseError::InvalidVersion(_) => {
            "signed release manifest has an invalid version".to_owned()
        }
        ReleaseError::InvalidDigest(_) => {
            "signed release manifest has an invalid SHA-256 digest".to_owned()
        }
        ReleaseError::InvalidArtifactName(_) => {
            "signed release manifest has an invalid artifact name".to_owned()
        }
        ReleaseError::InvalidManifest(_) => {
            "signed release manifest is malformed or non-canonical".to_owned()
        }
        ReleaseError::InvalidLength(_) => {
            "signed release manifest has an invalid artifact length".to_owned()
        }
        ReleaseError::ZeroLength(kind) => {
            format!(
                "signed release manifest has zero-length {} artifact",
                kind.as_str()
            )
        }
        ReleaseError::LengthOverflow => {
            "signed release manifest artifact lengths overflow".to_owned()
        }
        ReleaseError::DuplicateArtifactKind(kind) => {
            format!(
                "signed release manifest has duplicate {} artifact",
                kind.as_str()
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_unlock_releases_lock_despite_inherited_duplicate_fd() {
        let path = std::env::temp_dir().join(format!("sri-flock-inherit-{}", std::process::id()));
        let _ = fs::remove_file(&path);
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true);
        let file = options.open(&path).unwrap();
        assert_eq!(
            unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
            0,
            "initial flock: {}",
            io::Error::last_os_error()
        );
        let duplicate = unsafe { libc::dup(file.as_raw_fd()) };
        assert!(
            duplicate >= 0,
            "dup lock fd: {}",
            io::Error::last_os_error()
        );

        drop(ExclusiveFlock::new(file));

        let second = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        let result = unsafe { libc::flock(second.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        let error = io::Error::last_os_error();
        unsafe {
            libc::close(duplicate);
        }
        let _ = fs::remove_file(&path);
        assert_eq!(
            result, 0,
            "explicit unlock must release the lock while an inherited duplicate fd remains open: {error}"
        );
    }
}
