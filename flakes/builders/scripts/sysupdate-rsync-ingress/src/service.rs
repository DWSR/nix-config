//! Runtime configuration, publisher loop, and rsync daemon hooks for the
//! host feature (task 4.2).
//!
//! The same JSON configuration file drives the privileged publisher service
//! and the unprivileged rsyncd hooks. It carries only absolute runtime paths
//! and numeric identities; credential and certificate file contents, and the
//! release envelope, are never part of the configuration or diagnostics.
//!
//! Hook lifecycle (run as the unprivileged rsync upload identity):
//! - `hook-early` stores the opaque `--early-input` envelope outside the
//!   exported module tree at `<hook_dir>/<pid>.envelope` (mode 0600, no
//!   overwrite, no symlink follow, fsynced).
//! - `hook-pre-xfer` requires module `images`, the configured inbox path, a
//!   flat module-root request, and no dangerous rsync options before reading
//!   the stored envelope and calling [`PublisherClient::begin`] over the
//!   publisher handoff socket. It stores `<pid>.session` (mode 0600) and cleans
//!   both metadata files on rejection.
//! - `hook-post-xfer` runs even after pre-xfer/chdir failures, submits
//!   `finish(session, RSYNC_EXIT_STATUS == 0)` only for the `images` module, and
//!   always removes `<pid>.envelope` and `<pid>.session`.
//!
//! The publisher service validates the configuration and mount device,
//! clears stale hook metadata before binding its handoff socket, runs startup
//! cleanup/recovery before serving, and restores an empty inbox directory
//! between sessions so the loopback rsyncd can chdir into the module root and
//! reach the pre-xfer hook.

use std::ffi::OsString;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::admission::{self, AdmissionConfig, SystemVolumeProbe, VolumeProbe};
use crate::publish::{
    PublisherClient, PublisherConfig, PublisherError, PublisherService, PublisherStage, SessionId,
};
use crate::release::{MAX_ENVELOPE_BYTES, validate_version};
use crate::sender::UPLOAD_MODULE;

const MAX_CONFIG_BYTES: usize = 64 * 1024;
const MAX_SESSION_METADATA_BYTES: usize = 64;
const MAX_PID_BYTES: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceStage {
    Config,
    Publisher,
    Early,
    PreXfer,
    PostXfer,
}

impl ServiceStage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Config => "config",
            Self::Publisher => "publisher",
            Self::Early => "early",
            Self::PreXfer => "pre-xfer",
            Self::PostXfer => "post-xfer",
        }
    }
}

/// Stage-specific service/hook failure with a sanitized reason. Never includes
/// credentials, envelope bytes, or raw signature inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceError {
    stage: ServiceStage,
    reason: String,
}

impl ServiceError {
    pub fn new(stage: ServiceStage, reason: impl Into<String>) -> Self {
        Self {
            stage,
            reason: reason.into(),
        }
    }

    pub fn stage(&self) -> ServiceStage {
        self.stage
    }

    pub fn reason(&self) -> &str {
        &self.reason
    }
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "service failed at stage {}: {}",
            self.stage.as_str(),
            self.reason
        )
    }
}

impl std::error::Error for ServiceError {}

fn config_error(reason: impl Into<String>) -> ServiceError {
    ServiceError::new(ServiceStage::Config, reason)
}

/// Runtime JSON configuration shared by the publisher and rsync hooks.
///
/// JSON field names match the Rust fields exactly:
/// `staging_root`, `inbox_dir`, `pending_dir`, `ready_dir`, `accepted_dir`,
/// `hook_dir`, `expected_mount_point`, `expected_device_id` (null or 0
/// resolves the device id from `expected_mount_point` at publisher startup),
/// `expected_filesystem`, `minimum_capacity_bytes`,
/// `metadata_reserve_bytes`, `headroom_bytes`, `expected_owner`
/// (`null` or `[uid, gid]`), `expected_target`, `pinned_release_cert`,
/// `handoff_socket`, `socket_gid`, optional `inbox_gid` (defaults to
/// `expected_owner[1]`, then `socket_gid`), `allowed_client_uids`,
/// `session_timeout_seconds`, `running_version`, and `systemd_analyze`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceConfig {
    pub staging_root: PathBuf,
    pub inbox_dir: PathBuf,
    pub pending_dir: PathBuf,
    pub ready_dir: PathBuf,
    pub accepted_dir: PathBuf,
    pub hook_dir: PathBuf,
    pub expected_mount_point: PathBuf,
    #[serde(default)]
    pub expected_device_id: Option<u64>,
    pub expected_filesystem: String,
    pub minimum_capacity_bytes: u64,
    pub metadata_reserve_bytes: u64,
    pub headroom_bytes: u64,
    #[serde(default)]
    pub expected_owner: Option<[u32; 2]>,
    pub expected_target: String,
    pub pinned_release_cert: PathBuf,
    pub handoff_socket: PathBuf,
    #[serde(default)]
    pub inbox_gid: Option<u32>,
    pub socket_gid: u32,
    pub allowed_client_uids: Vec<u32>,
    pub session_timeout_seconds: u64,
    pub running_version: String,
    pub systemd_analyze: PathBuf,
}

impl ServiceConfig {
    pub fn load(path: &Path) -> Result<Self, ServiceError> {
        admission::validate_safe_absolute_path(path, "service configuration")
            .map_err(|error| config_error(error.reason().to_owned()))?;
        let metadata = fs::symlink_metadata(path).map_err(|error| {
            config_error(format!(
                "service configuration {} is unavailable: {error}",
                path.display()
            ))
        })?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(config_error(format!(
                "service configuration {} must be a regular non-symlink file",
                path.display()
            )));
        }
        if metadata.len() == 0 || metadata.len() > MAX_CONFIG_BYTES as u64 {
            return Err(config_error(format!(
                "service configuration must be between 1 and {MAX_CONFIG_BYTES} bytes"
            )));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        options.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
        let file = options.open(path).map_err(|error| {
            config_error(format!(
                "cannot open service configuration {}: {error}",
                path.display()
            ))
        })?;
        let mut bytes = Vec::new();
        file.take((MAX_CONFIG_BYTES as u64) + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| config_error(format!("cannot read service configuration: {error}")))?;
        if bytes.len() > MAX_CONFIG_BYTES {
            return Err(config_error(format!(
                "service configuration exceeds {MAX_CONFIG_BYTES} bytes"
            )));
        }
        let config: Self = serde_json::from_slice(&bytes).map_err(|error| {
            config_error(format!(
                "service configuration is not valid JSON for the ingress schema: {error}"
            ))
        })?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), ServiceError> {
        let _ = self.validation_publisher_config()?;
        Ok(())
    }

    /// Builds the publisher configuration used for lexical/field validation
    /// independent of mount device resolution or filesystem access to
    /// publisher-only directories (hooks run as the unprivileged upload
    /// identity and cannot traverse private pending storage). The publisher
    /// command additionally calls [`PublisherConfig::validate`] at startup.
    pub fn validation_publisher_config(&self) -> Result<PublisherConfig, ServiceError> {
        let device_id = match self.expected_device_id {
            Some(id) if id != 0 => id,
            _ => 1,
        };
        let publisher = self.publisher_config_with_device(device_id)?;
        validate_publisher_paths_lexical(&publisher)?;
        validate_hook_dir(&publisher, &self.hook_dir)?;
        Ok(publisher)
    }

    pub fn publisher_config_with_device(
        &self,
        device_id: u64,
    ) -> Result<PublisherConfig, ServiceError> {
        if device_id == 0 {
            return Err(config_error("resolved device id must be nonzero"));
        }
        let inbox_gid = self.inbox_gid.unwrap_or_else(|| {
            self.expected_owner
                .map(|owner| owner[1])
                .unwrap_or(self.socket_gid)
        });
        Ok(PublisherConfig {
            admission: AdmissionConfig {
                staging_root: self.staging_root.clone(),
                inbox_dir: self.inbox_dir.clone(),
                inbox_gid,
                expected_mount_point: self.expected_mount_point.clone(),
                expected_device_id: device_id,
                expected_filesystem: self.expected_filesystem.clone(),
                minimum_capacity_bytes: self.minimum_capacity_bytes,
                metadata_reserve_bytes: self.metadata_reserve_bytes,
                headroom_bytes: self.headroom_bytes,
                expected_owner: self.expected_owner.map(|[uid, gid]| (uid, gid)),
                expected_target: self.expected_target.clone(),
                pinned_release_cert: self.pinned_release_cert.clone(),
            },
            pending_dir: self.pending_dir.clone(),
            ready_dir: self.ready_dir.clone(),
            accepted_dir: self.accepted_dir.clone(),
            handoff_socket: self.handoff_socket.clone(),
            socket_gid: self.socket_gid,
            allowed_client_uids: self.allowed_client_uids.clone(),
            session_timeout: Duration::from_secs(self.session_timeout_seconds),
            running_version: self.running_version.clone(),
            systemd_analyze: self.systemd_analyze.clone(),
        })
    }

    /// Resolves `expected_device_id` from `expected_mount_point` when null or
    /// zero; an explicit id that does not match the mount point's device id
    /// fails closed.
    pub fn resolve_device_id(&self) -> Result<u64, ServiceError> {
        let metadata = fs::symlink_metadata(&self.expected_mount_point).map_err(|error| {
            config_error(format!(
                "expected mount point {} is unavailable: {error}",
                self.expected_mount_point.display()
            ))
        })?;
        if metadata.file_type().is_symlink() {
            return Err(config_error(
                "expected mount point is a symlink; refusing volume resolution",
            ));
        }
        if !metadata.is_dir() {
            return Err(config_error(
                "expected mount point is not a directory; refusing volume resolution",
            ));
        }
        let actual = metadata.dev();
        if actual == 0 {
            return Err(config_error(
                "expected mount point reported a zero device id",
            ));
        }
        match self.expected_device_id {
            Some(configured) if configured != 0 && configured != actual => {
                Err(config_error(format!(
                    "configured expected device id {configured} does not match expected mount point device id {actual}"
                )))
            }
            _ => Ok(actual),
        }
    }

    pub fn resolve_publisher_config(&self) -> Result<PublisherConfig, ServiceError> {
        self.validate()?;
        let device_id = self.resolve_device_id()?;
        let publisher = self.publisher_config_with_device(device_id)?;
        publisher
            .validate()
            .map_err(|error| config_error(error.to_string()))?;
        validate_hook_dir(&publisher, &self.hook_dir)?;
        Ok(publisher)
    }

    /// Removes stale numeric `.envelope` and `.session` hook metadata from the
    /// hook directory only. Never touches pending, ready, accepted, or
    /// otherwise named entries.
    pub fn cleanup_stale_hook_metadata(&self) -> Result<(), ServiceError> {
        let _ = self.validation_publisher_config()?;
        let hook_dir = self.require_hook_dir(ServiceStage::Publisher)?;
        let entries = fs::read_dir(&hook_dir).map_err(|error| {
            ServiceError::new(
                ServiceStage::Publisher,
                format!("cannot read hook metadata directory: {error}"),
            )
        })?;
        for entry in entries {
            let entry = entry.map_err(|error| {
                ServiceError::new(
                    ServiceStage::Publisher,
                    format!("cannot inspect hook metadata entry: {error}"),
                )
            })?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if !is_safe_metadata_name(name) {
                continue;
            }
            let path = entry.path();
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => {
                    return Err(ServiceError::new(
                        ServiceStage::Publisher,
                        format!("cannot inspect stale hook metadata: {error}"),
                    ));
                }
            };
            if metadata.is_dir() {
                continue;
            }
            if !(metadata.is_file() || metadata.file_type().is_symlink()) {
                continue;
            }
            fs::remove_file(&path).map_err(|error| {
                ServiceError::new(
                    ServiceStage::Publisher,
                    format!("cannot remove stale hook metadata: {error}"),
                )
            })?;
        }
        Ok(())
    }

    fn require_hook_dir(&self, stage: ServiceStage) -> Result<PathBuf, ServiceError> {
        let metadata = fs::symlink_metadata(&self.hook_dir).map_err(|error| {
            ServiceError::new(
                stage,
                format!(
                    "hook metadata directory {} is unavailable: {error}",
                    self.hook_dir.display()
                ),
            )
        })?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(ServiceError::new(
                stage,
                "hook metadata path is not a regular directory",
            ));
        }
        Ok(self.hook_dir.clone())
    }
}

fn validate_publisher_paths_lexical(publisher: &PublisherConfig) -> Result<(), ServiceError> {
    publisher
        .admission
        .validate()
        .map_err(|error| config_error(error.to_string()))?;
    let root = publisher.admission.staging_root.as_path();
    for (label, path) in [
        ("pending directory", publisher.pending_dir.as_path()),
        ("ready directory", publisher.ready_dir.as_path()),
        ("accepted directory", publisher.accepted_dir.as_path()),
    ] {
        admission::validate_safe_absolute_path(path, label)
            .map_err(|error| config_error(error.reason().to_owned()))?;
        if path == root || !path.starts_with(root) {
            return Err(config_error(format!(
                "{label} must be a path strictly below the staging root"
            )));
        }
    }
    admission::validate_safe_absolute_path(&publisher.handoff_socket, "handoff socket")
        .map_err(|error| config_error(error.reason().to_owned()))?;
    admission::validate_safe_absolute_path(&publisher.systemd_analyze, "systemd-analyze program")
        .map_err(|error| config_error(error.reason().to_owned()))?;
    let lock_path = root.join(".admission.lock");
    let publisher_lock = root.join(".publisher.lock");
    for (label, path) in [
        ("inbox directory", publisher.admission.inbox_dir.as_path()),
        ("pending directory", publisher.pending_dir.as_path()),
        ("ready directory", publisher.ready_dir.as_path()),
        ("accepted directory", publisher.accepted_dir.as_path()),
    ] {
        if path == lock_path || path == publisher_lock {
            return Err(config_error(format!(
                "{label} must not be an admission or publisher lock path"
            )));
        }
    }
    let state_dirs = [
        ("inbox directory", publisher.admission.inbox_dir.as_path()),
        ("pending directory", publisher.pending_dir.as_path()),
        ("ready directory", publisher.ready_dir.as_path()),
        ("accepted directory", publisher.accepted_dir.as_path()),
    ];
    for (left_index, (left_label, left)) in state_dirs.iter().enumerate() {
        for (right_label, right) in state_dirs.iter().skip(left_index + 1) {
            if *left == *right || left.starts_with(right) || right.starts_with(left) {
                return Err(config_error(format!(
                    "{left_label} must be separate from the {right_label}"
                )));
            }
        }
    }
    if publisher.handoff_socket == root
        || publisher.handoff_socket == lock_path
        || publisher.handoff_socket == publisher_lock
        || publisher.handoff_socket == publisher.admission.inbox_dir
        || publisher
            .handoff_socket
            .starts_with(&publisher.admission.inbox_dir)
        || publisher.handoff_socket == publisher.pending_dir
        || publisher.handoff_socket.starts_with(&publisher.pending_dir)
        || publisher.handoff_socket == publisher.ready_dir
        || publisher.handoff_socket.starts_with(&publisher.ready_dir)
        || publisher.handoff_socket == publisher.accepted_dir
        || publisher
            .handoff_socket
            .starts_with(&publisher.accepted_dir)
    {
        return Err(config_error(
            "handoff socket must not be inside inbox, pending, ready, accepted, or lock storage",
        ));
    }
    if publisher.allowed_client_uids.is_empty() {
        return Err(config_error(
            "at least one allowed handoff client UID must be configured",
        ));
    }
    if publisher.session_timeout.is_zero()
        || publisher.session_timeout > Duration::from_secs(24 * 60 * 60)
    {
        return Err(config_error(
            "session timeout must be nonzero and at most 24 hours",
        ));
    }
    if validate_version(&publisher.running_version).is_err() {
        return Err(config_error(
            "running version is not a valid release version token",
        ));
    }
    Ok(())
}

fn validate_hook_dir(publisher: &PublisherConfig, hook_dir: &Path) -> Result<(), ServiceError> {
    admission::validate_safe_absolute_path(hook_dir, "hook directory")
        .map_err(|error| config_error(error.reason().to_owned()))?;
    let root = &publisher.admission.staging_root;
    if hook_dir == root || !hook_dir.starts_with(root) {
        return Err(config_error(
            "hook directory must be a path strictly below the staging root",
        ));
    }
    validate_no_symlink_components(root, hook_dir, "hook directory")?;
    let lock_path = root.join(".admission.lock");
    let publisher_lock = root.join(".publisher.lock");
    if hook_dir == lock_path || hook_dir == publisher_lock {
        return Err(config_error(
            "hook directory must not be an admission or publisher lock path",
        ));
    }
    for (label, dir) in [
        ("inbox directory", publisher.admission.inbox_dir.as_path()),
        ("pending directory", publisher.pending_dir.as_path()),
        ("ready directory", publisher.ready_dir.as_path()),
        ("accepted directory", publisher.accepted_dir.as_path()),
        ("handoff socket", publisher.handoff_socket.as_path()),
    ] {
        if hook_dir == dir || hook_dir.starts_with(dir) || dir.starts_with(hook_dir) {
            return Err(config_error(format!(
                "hook directory must be separate from the {label}"
            )));
        }
    }
    Ok(())
}

fn validate_no_symlink_components(
    staging_root: &Path,
    path: &Path,
    label: &str,
) -> Result<(), ServiceError> {
    let relative = path.strip_prefix(staging_root).map_err(|_| {
        config_error(format!(
            "{label} must be a path strictly below the staging root"
        ))
    })?;
    let mut current = staging_root.to_path_buf();
    for component in relative.components() {
        let Component::Normal(name) = component else {
            return Err(config_error(format!(
                "{label} must not contain '.', '..', or a path prefix"
            )));
        };
        current.push(name);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(config_error(format!(
                    "{label} traverses a symlink; refusing storage"
                )));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => {
                return Err(config_error(format!("cannot inspect {label}: {error}")));
            }
        }
    }
    Ok(())
}

fn is_safe_metadata_name(name: &str) -> bool {
    let stem = if let Some(stem) = name.strip_suffix(".envelope") {
        stem
    } else if let Some(stem) = name.strip_suffix(".session") {
        stem
    } else {
        return false;
    };
    if stem.is_empty()
        || stem.len() > MAX_PID_BYTES
        || !stem.bytes().all(|byte| byte.is_ascii_digit())
    {
        return false;
    }
    matches!(stem.parse::<u32>(), Ok(pid) if pid > 0 && pid <= i32::MAX as u32)
}

fn env_value(name: &str, stage: ServiceStage) -> Result<String, ServiceError> {
    std::env::var(name).map_err(|_| {
        ServiceError::new(
            stage,
            format!("required environment variable {name} is missing or not valid UTF-8"),
        )
    })
}

fn env_pid(stage: ServiceStage) -> Result<u32, ServiceError> {
    let raw = env_value("RSYNC_PID", stage)?;
    if raw.is_empty() || raw.len() > MAX_PID_BYTES || !raw.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(ServiceError::new(
            stage,
            "RSYNC_PID must be a positive numeric process id",
        ));
    }
    let pid = raw
        .parse::<u32>()
        .map_err(|_| ServiceError::new(stage, "RSYNC_PID is not a valid process id"))?;
    if pid == 0 || pid > i32::MAX as u32 {
        return Err(ServiceError::new(
            stage,
            "RSYNC_PID must be a positive numeric process id",
        ));
    }
    Ok(pid)
}

fn require_images_module(stage: ServiceStage) -> Result<(), ServiceError> {
    let module = env_value("RSYNC_MODULE_NAME", stage)?;
    if module != UPLOAD_MODULE {
        return Err(ServiceError::new(
            stage,
            format!("hook is restricted to the {UPLOAD_MODULE} module"),
        ));
    }
    Ok(())
}

fn metadata_path(config: &ServiceConfig, pid: u32, suffix: &str) -> PathBuf {
    config.hook_dir.join(format!("{pid}.{suffix}"))
}

fn read_envelope_stdin() -> Result<Vec<u8>, ServiceError> {
    let stdin = io::stdin();
    let mut handle = stdin.lock().take((MAX_ENVELOPE_BYTES as u64) + 1);
    let mut bytes = Vec::new();
    handle.read_to_end(&mut bytes).map_err(|error| {
        ServiceError::new(
            ServiceStage::Early,
            format!("cannot read early input envelope: {error}"),
        )
    })?;
    if bytes.is_empty() {
        return Err(ServiceError::new(
            ServiceStage::Early,
            "early input envelope is empty",
        ));
    }
    if bytes.len() > MAX_ENVELOPE_BYTES {
        return Err(ServiceError::new(
            ServiceStage::Early,
            format!("early input envelope exceeds {MAX_ENVELOPE_BYTES} bytes"),
        ));
    }
    Ok(bytes)
}

fn write_private_metadata(
    path: &Path,
    bytes: &[u8],
    stage: ServiceStage,
) -> Result<(), ServiceError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true).mode(0o600);
    options.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    let mut file = options.open(path).map_err(|error| {
        ServiceError::new(
            stage,
            format!("cannot create private hook metadata file: {error}"),
        )
    })?;
    let write_result = (|| -> Result<(), ServiceError> {
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|error| {
                ServiceError::new(
                    stage,
                    format!("cannot set private hook metadata permissions: {error}"),
                )
            })?;
        file.write_all(bytes).map_err(|error| {
            ServiceError::new(stage, format!("cannot write hook metadata: {error}"))
        })?;
        file.sync_all().map_err(|error| {
            ServiceError::new(stage, format!("cannot sync hook metadata: {error}"))
        })?;
        Ok(())
    })();
    if let Err(error) = write_result {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(error);
    }
    Ok(())
}

fn read_envelope_metadata(path: &Path, stage: ServiceStage) -> Result<Vec<u8>, ServiceError> {
    read_metadata_file(path, MAX_ENVELOPE_BYTES, stage, "upload envelope")
}

fn read_metadata_file(
    path: &Path,
    limit: usize,
    stage: ServiceStage,
    label: &str,
) -> Result<Vec<u8>, ServiceError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| {
        ServiceError::new(stage, format!("{label} metadata is unavailable: {error}"))
    })?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(ServiceError::new(
            stage,
            format!("{label} metadata is not a regular non-symlink file"),
        ));
    }
    let mut options = OpenOptions::new();
    options.read(true);
    options.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    let file = options.open(path).map_err(|error| {
        ServiceError::new(stage, format!("cannot open {label} metadata: {error}"))
    })?;
    let mut bytes = Vec::new();
    file.take((limit as u64) + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            ServiceError::new(stage, format!("cannot read {label} metadata: {error}"))
        })?;
    if bytes.is_empty() {
        return Err(ServiceError::new(
            stage,
            format!("{label} metadata is empty"),
        ));
    }
    if bytes.len() > limit {
        return Err(ServiceError::new(
            stage,
            format!("{label} metadata exceeds {limit} bytes"),
        ));
    }
    Ok(bytes)
}

fn normalize_path(path: &Path, stage: ServiceStage, label: &str) -> Result<PathBuf, ServiceError> {
    if !path.is_absolute() {
        return Err(ServiceError::new(
            stage,
            format!("{label} must be an absolute path"),
        ));
    }
    let mut normal = PathBuf::from("/");
    for component in path.components() {
        match component {
            Component::RootDir => {}
            Component::Normal(name) => normal.push(name),
            Component::CurDir | Component::ParentDir | Component::Prefix(_) => {
                return Err(ServiceError::new(
                    stage,
                    format!("{label} must not contain '.', '..', or a path prefix"),
                ));
            }
        }
    }
    let mut existing = normal.clone();
    let mut suffix: Vec<OsString> = Vec::new();
    while fs::symlink_metadata(&existing).is_err() {
        let Some(name) = existing.file_name() else {
            return Err(ServiceError::new(
                stage,
                format!("{label} does not name a path below the filesystem root"),
            ));
        };
        suffix.push(name.to_os_string());
        let Some(parent) = existing.parent() else {
            return Err(ServiceError::new(
                stage,
                format!("{label} does not name a path below the filesystem root"),
            ));
        };
        existing = if parent.as_os_str().is_empty() {
            PathBuf::from("/")
        } else {
            parent.to_path_buf()
        };
    }
    let mut resolved = fs::canonicalize(&existing).map_err(|error| {
        ServiceError::new(stage, format!("cannot resolve {label} ancestor: {error}"))
    })?;
    for name in suffix.iter().rev() {
        resolved.push(name);
    }
    Ok(resolved)
}

fn validate_module_path(
    publisher: &PublisherConfig,
    stage: ServiceStage,
) -> Result<(), ServiceError> {
    let raw = env_value("RSYNC_MODULE_PATH", stage)?;
    let expected = normalize_path(&publisher.admission.inbox_dir, stage, "configured inbox")?;
    let actual = normalize_path(Path::new(&raw), stage, "rsync module path")?;
    if actual != expected {
        return Err(ServiceError::new(
            stage,
            "rsync module path does not match the configured inbox directory",
        ));
    }
    Ok(())
}

fn validate_upload_request(stage: ServiceStage) -> Result<(), ServiceError> {
    let request = env_value("RSYNC_REQUEST", stage)?;
    let module_root = format!("{UPLOAD_MODULE}/");
    if request == UPLOAD_MODULE || request == module_root {
        return Ok(());
    }
    if request.starts_with(&module_root) || request.starts_with(UPLOAD_MODULE) {
        return Err(ServiceError::new(
            stage,
            format!("upload request must target the flat {UPLOAD_MODULE} module root"),
        ));
    }
    Err(ServiceError::new(
        stage,
        format!("upload request must use the {UPLOAD_MODULE} module"),
    ))
}

fn validate_rsync_args(stage: ServiceStage) -> Result<(), ServiceError> {
    let mut indexed: Vec<(u32, String)> = Vec::new();
    for (key, value) in std::env::vars_os() {
        let Some(key) = key.to_str() else {
            continue;
        };
        let Some(suffix) = key.strip_prefix("RSYNC_ARG") else {
            continue;
        };
        if suffix.is_empty() || !suffix.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        let index = suffix
            .parse::<u32>()
            .map_err(|_| ServiceError::new(stage, "rsync argument index is not valid"))?;
        if index == 0 {
            continue;
        }
        let value = value
            .into_string()
            .map_err(|_| ServiceError::new(stage, "rsync argument is not valid UTF-8"))?;
        indexed.push((index, value));
    }
    indexed.sort_by_key(|(index, _)| *index);
    for (index, token) in indexed {
        validate_rsync_arg_token(index, &token, stage)?;
    }
    Ok(())
}

fn validate_rsync_arg_token(
    index: u32,
    token: &str,
    stage: ServiceStage,
) -> Result<(), ServiceError> {
    if token.is_empty()
        || token
            .bytes()
            .any(|byte| byte == 0 || byte == b'\n' || byte == b'\r')
    {
        return Err(ServiceError::new(
            stage,
            format!("rsync argument {index} is empty or contains control characters"),
        ));
    }
    if let Some(long) = token.strip_prefix("--") {
        let name = long.split_once('=').map(|(name, _)| name).unwrap_or(long);
        if name == "server" && !long.contains('=') {
            return Ok(());
        }
        return Err(ServiceError::new(
            stage,
            format!("rsync option at ARG{index} is not permitted for write-only upload"),
        ));
    }
    if let Some(short) = token.strip_prefix('-') {
        if short.is_empty() {
            return Err(ServiceError::new(
                stage,
                format!("rsync argument {index} is an empty option"),
            ));
        }
        for character in short.chars() {
            if !matches!(
                character,
                'e' | '.' | 'L' | 's' | 'f' | 'x' | 'C' | 'I' | 'v' | 'u' | 'i'
            ) {
                return Err(ServiceError::new(
                    stage,
                    format!("rsync option at ARG{index} is not permitted for write-only upload"),
                ));
            }
        }
        return Ok(());
    }
    if token == "." {
        return Ok(());
    }
    Err(ServiceError::new(
        stage,
        format!(
            "rsync argument {index} must not select a path or destination outside the module root"
        ),
    ))
}

pub fn hook_early(config: &ServiceConfig) -> Result<(), ServiceError> {
    config.validate()?;
    let _ = config.require_hook_dir(ServiceStage::Early)?;
    let pid = env_pid(ServiceStage::Early)?;
    require_images_module(ServiceStage::Early)?;
    let envelope = read_envelope_stdin()?;
    write_private_metadata(
        &metadata_path(config, pid, "envelope"),
        &envelope,
        ServiceStage::Early,
    )
}

pub fn hook_pre_xfer(config: &ServiceConfig) -> Result<(), ServiceError> {
    config.validate()?;
    let _ = config.require_hook_dir(ServiceStage::PreXfer)?;
    let pid = env_pid(ServiceStage::PreXfer)?;
    let result = run_pre_xfer(config, pid);
    if result.is_err() {
        let _ = remove_pid_metadata(config, pid, ServiceStage::PreXfer);
    }
    result
}

fn run_pre_xfer(config: &ServiceConfig, pid: u32) -> Result<(), ServiceError> {
    require_images_module(ServiceStage::PreXfer)?;
    let publisher = config.validation_publisher_config()?;
    validate_module_path(&publisher, ServiceStage::PreXfer)?;
    validate_upload_request(ServiceStage::PreXfer)?;
    validate_rsync_args(ServiceStage::PreXfer)?;
    let envelope = read_envelope_metadata(
        &metadata_path(config, pid, "envelope"),
        ServiceStage::PreXfer,
    )?;
    let client = PublisherClient::new(config.handoff_socket.clone());
    let session = client.begin(&envelope).map_err(|error| {
        ServiceError::new(
            ServiceStage::PreXfer,
            format!("admission rejected: {error}"),
        )
    })?;
    let session_path = metadata_path(config, pid, "session");
    if let Err(error) = write_private_metadata(
        &session_path,
        session.to_hex().as_bytes(),
        ServiceStage::PreXfer,
    ) {
        let _ = client.finish(session, false);
        return Err(error);
    }
    Ok(())
}

pub fn hook_post_xfer(config: &ServiceConfig) -> Result<(), ServiceError> {
    config.validate()?;
    let _ = config.require_hook_dir(ServiceStage::PostXfer)?;
    let pid = env_pid(ServiceStage::PostXfer)?;
    let result = run_post_xfer(config, pid);
    let cleanup = remove_pid_metadata(config, pid, ServiceStage::PostXfer);
    match (result, cleanup) {
        (Ok(()), Ok(())) => Ok(()),
        (Ok(()), Err(error)) => Err(error),
        (Err(error), Ok(())) => Err(error),
        (Err(error), Err(cleanup_error)) => Err(ServiceError::new(
            ServiceStage::PostXfer,
            format!(
                "{}; hook metadata cleanup also failed: {}",
                error.reason(),
                cleanup_error.reason()
            ),
        )),
    }
}

fn run_post_xfer(config: &ServiceConfig, pid: u32) -> Result<(), ServiceError> {
    let module = require_images_module(ServiceStage::PostXfer);
    let status = (|| -> Result<i32, ServiceError> {
        let raw = env_value("RSYNC_EXIT_STATUS", ServiceStage::PostXfer)?;
        raw.parse::<i32>().map_err(|_| {
            ServiceError::new(
                ServiceStage::PostXfer,
                "RSYNC_EXIT_STATUS must be an integer exit status",
            )
        })
    })();
    let session_path = metadata_path(config, pid, "session");
    let session = match fs::symlink_metadata(&session_path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(ServiceError::new(
                ServiceStage::PostXfer,
                format!("cannot inspect transfer session metadata: {error}"),
            ));
        }
        Ok(_) => {
            let bytes = read_metadata_file(
                &session_path,
                MAX_SESSION_METADATA_BYTES,
                ServiceStage::PostXfer,
                "transfer session",
            )?;
            let text = std::str::from_utf8(&bytes).map_err(|_| {
                ServiceError::new(
                    ServiceStage::PostXfer,
                    "transfer session metadata is not valid UTF-8",
                )
            })?;
            let session = SessionId::parse_hex(text).ok_or_else(|| {
                ServiceError::new(
                    ServiceStage::PostXfer,
                    "transfer session metadata is not a valid session token",
                )
            })?;
            Some(session)
        }
    };
    let Some(session) = session else {
        if let Err(error) = module {
            return Err(error);
        }
        if let Err(error) = status {
            return Err(error);
        }
        return Ok(());
    };
    let client = PublisherClient::new(config.handoff_socket.clone());
    if module.is_err() || status.is_err() {
        let _ = client.finish(session, false);
        if let Err(error) = module {
            return Err(error);
        }
        return match status {
            Err(error) => Err(error),
            Ok(_) => Ok(()),
        };
    }
    let status = status.expect("status validated");
    let server_success = status == 0;
    match client.finish(session, server_success) {
        Ok(_) => Ok(()),
        Err(error)
            if !server_success
                && error.stage() == PublisherStage::Transfer
                && error.reason().contains("not server-successful") =>
        {
            Ok(())
        }
        Err(error) => Err(ServiceError::new(
            ServiceStage::PostXfer,
            format!("publication handoff failed: {error}"),
        )),
    }
}

fn remove_pid_metadata(
    config: &ServiceConfig,
    pid: u32,
    stage: ServiceStage,
) -> Result<(), ServiceError> {
    let hook_dir = config.require_hook_dir(stage)?;
    let mut first_error: Option<ServiceError> = None;
    for (suffix, label) in [
        ("envelope", "upload envelope"),
        ("session", "transfer session"),
    ] {
        let path = hook_dir.join(format!("{pid}.{suffix}"));
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(ServiceError::new(
                        stage,
                        format!("cannot inspect {label} metadata for cleanup: {error}"),
                    ));
                }
            }
            Ok(metadata) => {
                if metadata.is_dir() {
                    if first_error.is_none() {
                        first_error = Some(ServiceError::new(
                            stage,
                            format!("{label} metadata path is a directory; refusing cleanup"),
                        ));
                    }
                    continue;
                }
                if let Err(error) = fs::remove_file(&path) {
                    if first_error.is_none() {
                        first_error = Some(ServiceError::new(
                            stage,
                            format!("cannot remove {label} metadata: {error}"),
                        ));
                    }
                }
            }
        }
    }
    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn publisher_error(error: PublisherError) -> ServiceError {
    ServiceError::new(ServiceStage::Publisher, error.to_string())
}

/// Resolves the runtime configuration, clears stale hook metadata, starts the
/// publisher with its startup volume probe before the handoff socket is bound,
/// and restores a fresh empty inbox for the daemon. Shared by the systemd
/// entry point and tests that inject a deterministic volume probe.
pub fn start_publisher<P: VolumeProbe>(
    config: &ServiceConfig,
    probe: P,
) -> Result<(PublisherService<P>, AdmissionConfig), ServiceError> {
    let publisher_config = config.resolve_publisher_config()?;
    config.cleanup_stale_hook_metadata()?;
    let service =
        PublisherService::start(publisher_config.clone(), probe).map_err(publisher_error)?;
    let admission_config = publisher_config.admission;
    admission::ensure_inbox_directory(&admission_config).map_err(|error| {
        ServiceError::new(
            ServiceStage::Publisher,
            format!("cannot prepare rsync inbox: {error}"),
        )
    })?;
    Ok((service, admission_config))
}

/// Runs the long-lived publisher service loop used by systemd. Startup
/// cleanup/recovery happens inside [`PublisherService::start`] before its
/// handoff listener accepts connections; stale hook metadata is removed before
/// that and the staging volume is probed before the listener is bound. A fresh
/// empty inbox is restored for the daemon between sessions because task
/// 3.1/3.2 cleanup intentionally removes the session inbox directory.
pub fn run_publisher(config: ServiceConfig) -> Result<(), ServiceError> {
    let (mut service, admission_config) = start_publisher(&config, SystemVolumeProbe)?;
    loop {
        service.serve_one().map_err(publisher_error)?;
        admission::ensure_inbox_directory(&admission_config).map_err(|error| {
            ServiceError::new(
                ServiceStage::Publisher,
                format!("cannot restore rsync inbox after session: {error}"),
            )
        })?;
    }
}
