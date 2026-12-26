//! Publisher-side verification and restricted local handoff for received
//! releases.
//!
//! Scope of this layer (task 3.1): a persistent publisher owns the admission
//! session across the transfer, receives only server-successful completion
//! over a private Unix socket, independently re-verifies the signed envelope,
//! copies exactly the signed flat regular files into publisher-owned pending
//! storage, and verifies the hashes of those copies before clearing the
//! unverified inbox. It never writes `ready` names or receipts; publication,
//! version policy, receipts, and recovery belong to later tasks.
//!
//! Shared-group/UID/mode contract for host wiring (task 4.2):
//! - staging root: exact mode `0750`, owned by the publisher, group = `inbox_gid`;
//!   when `expected_owner` is set its group must equal `inbox_gid`.
//! - inbox: allocated `0770`, publisher owner and shared `inbox_gid` group via
//!   `fchown`/`fchmod`.
//! - pending: `0700`, publisher effective UID/GID.
//! - handoff socket: `0660`, group = `socket_gid`, with a traversable parent.
//! - `allowed_client_uids` must include the rsync daemon/hook UID; peer
//!   credentials are validated with `getpeereid` on macOS and `SO_PEERCRED` on
//!   Linux.
//! - the publisher identity must be able to chown to the shared group.
//! - `.publisher.lock` is the singleton publisher lock.
//! - Linux `SO_PEERCRED` and `renameat2` branches are statically checked but
//!   untested on macOS.

use std::ffi::CString;
use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::admission::{
    self, AdmissionConfig, AdmissionController, AdmissionError, AdmissionGuard, AdmissionStage,
    VolumeProbe, verification_reason,
};
use crate::release::{
    Artifact, ArtifactKind, MAX_ENVELOPE_BYTES, ReleaseError, ReleaseManifest, Sha256Digest,
    verify_envelope,
};

const WIRE_VERSION: u8 = 1;
const REQUEST_BEGIN: u8 = 1;
const REQUEST_FINISH: u8 = 2;
const RESPONSE_OK: u8 = 0;
const RESPONSE_ERROR: u8 = 1;

/// Maximum encoded request frame accepted from the local handoff socket.
pub const MAX_HANDOFF_REQUEST_BYTES: usize = MAX_ENVELOPE_BYTES + 64;
const MAX_HANDOFF_RESPONSE_BYTES: usize = 8192;
const MAX_REASON_BYTES: usize = 2048;
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
const RESPONSE_WRITE_TIMEOUT: Duration = Duration::from_secs(30);
const MIN_IO_TIMEOUT: Duration = Duration::from_millis(1);
/// Default bounded wait for a `finish` response. `finish` copies, syncs, and
/// SHA-256 verifies all three artifacts on the publisher before responding, so
/// this is deliberately separate from the short request/connect timeout.
pub const DEFAULT_FINISH_RESPONSE_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// Maximum finish response timeout accepted by [`PublisherClient`].
pub const MAX_FINISH_RESPONSE_TIMEOUT: Duration = Duration::from_secs(60 * 60);
const MAX_SESSION_TIMEOUT: Duration = Duration::from_secs(24 * 60 * 60);
const PENDING_ENVELOPE_NAME: &str = "envelope";
const PUBLISHER_LOCK_NAME: &str = ".publisher.lock";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublisherStage {
    Config,
    Handoff,
    Session,
    Admission,
    Storage,
    Transfer,
    Verification,
    Inbox,
    Pending,
    Digest,
    Cleanup,
}

impl PublisherStage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Config => "config",
            Self::Handoff => "handoff",
            Self::Session => "session",
            Self::Admission => "admission",
            Self::Storage => "storage",
            Self::Transfer => "transfer",
            Self::Verification => "verification",
            Self::Inbox => "inbox",
            Self::Pending => "pending",
            Self::Digest => "digest",
            Self::Cleanup => "cleanup",
        }
    }

    fn parse(token: &str) -> Option<Self> {
        Some(match token {
            "config" => Self::Config,
            "handoff" => Self::Handoff,
            "session" => Self::Session,
            "admission" => Self::Admission,
            "storage" => Self::Storage,
            "transfer" => Self::Transfer,
            "verification" => Self::Verification,
            "inbox" => Self::Inbox,
            "pending" => Self::Pending,
            "digest" => Self::Digest,
            "cleanup" => Self::Cleanup,
            _ => return None,
        })
    }
}

/// Stage-specific publisher failure with a sanitized reason. Credentials,
/// raw envelopes, and signature inputs are never included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublisherError {
    stage: PublisherStage,
    reason: String,
}

impl PublisherError {
    pub fn new(stage: PublisherStage, reason: impl Into<String>) -> Self {
        Self {
            stage,
            reason: reason.into(),
        }
    }

    pub fn stage(&self) -> PublisherStage {
        self.stage
    }

    pub fn reason(&self) -> &str {
        &self.reason
    }
}

impl fmt::Display for PublisherError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "publisher failed at stage {}: {}",
            self.stage.as_str(),
            self.reason
        )
    }
}

impl std::error::Error for PublisherError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionId([u8; 16]);

impl SessionId {
    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub fn to_hex(&self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::with_capacity(32);
        for byte in self.0 {
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0f) as usize] as char);
        }
        out
    }

    fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedPending {
    envelope_sha256: Sha256Digest,
}

impl VerifiedPending {
    pub fn envelope_sha256(&self) -> Sha256Digest {
        self.envelope_sha256
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublisherConfig {
    pub admission: AdmissionConfig,
    pub pending_dir: PathBuf,
    pub handoff_socket: PathBuf,
    pub socket_gid: u32,
    pub allowed_client_uids: Vec<u32>,
    pub session_timeout: Duration,
}

fn publisher_lock_path(staging_root: &Path) -> PathBuf {
    staging_root.join(PUBLISHER_LOCK_NAME)
}

fn validate_handoff_socket_parent(
    staging_root: &Path,
    socket: &Path,
) -> Result<(), PublisherError> {
    if socket.starts_with(staging_root) {
        return validate_no_symlink_components(staging_root, socket, "handoff socket");
    }
    let Some(parent) = socket.parent() else {
        return Err(config_error("handoff socket must have a parent directory"));
    };
    match fs::symlink_metadata(parent) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(config_error(
            "handoff socket parent is a symlink; refusing storage",
        )),
        Ok(metadata) if !metadata.is_dir() => Err(config_error(
            "handoff socket parent is not a directory; refusing storage",
        )),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(config_error(format!(
            "cannot inspect handoff socket parent: {error}"
        ))),
    }
}

fn validate_no_symlink_components(
    staging_root: &Path,
    path: &Path,
    label: &str,
) -> Result<(), PublisherError> {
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

impl PublisherConfig {
    pub fn validate(&self) -> Result<(), PublisherError> {
        self.admission.validate().map_err(|error| {
            config_error(format!(
                "invalid admission configuration: {}",
                error.reason()
            ))
        })?;
        validate_no_symlink_components(
            &self.admission.staging_root,
            &self.admission.inbox_dir,
            "inbox directory",
        )?;
        admission::validate_safe_absolute_path(&self.pending_dir, "pending directory")
            .map_err(|error| config_error(error.reason().to_owned()))?;
        if self.pending_dir == self.admission.staging_root
            || !self.pending_dir.starts_with(&self.admission.staging_root)
        {
            return Err(config_error(
                "pending directory must be a path strictly below the staging root",
            ));
        }
        validate_no_symlink_components(
            &self.admission.staging_root,
            &self.pending_dir,
            "pending directory",
        )?;
        if self.pending_dir == self.admission.inbox_dir
            || self.pending_dir.starts_with(&self.admission.inbox_dir)
            || self.admission.inbox_dir.starts_with(&self.pending_dir)
        {
            return Err(config_error(
                "pending directory must be separate from the inbox directory",
            ));
        }
        let lock_path = self.admission.staging_root.join(".admission.lock");
        let publisher_lock = publisher_lock_path(&self.admission.staging_root);
        if self.pending_dir == lock_path || self.pending_dir == publisher_lock {
            return Err(config_error(
                "pending directory must not be an admission or publisher lock path",
            ));
        }
        admission::validate_safe_absolute_path(&self.handoff_socket, "handoff socket")
            .map_err(|error| config_error(error.reason().to_owned()))?;
        if self.handoff_socket == self.admission.staging_root
            || self.handoff_socket == lock_path
            || self.handoff_socket == publisher_lock
            || self.handoff_socket == self.admission.inbox_dir
            || self.handoff_socket.starts_with(&self.admission.inbox_dir)
            || self.handoff_socket == self.pending_dir
            || self.handoff_socket.starts_with(&self.pending_dir)
        {
            return Err(config_error(
                "handoff socket must not be inside inbox, pending, or lock storage",
            ));
        }
        validate_handoff_socket_parent(&self.admission.staging_root, &self.handoff_socket)?;
        if self.allowed_client_uids.is_empty() {
            return Err(config_error(
                "at least one allowed handoff client UID must be configured",
            ));
        }
        if self.session_timeout.is_zero() || self.session_timeout > MAX_SESSION_TIMEOUT {
            return Err(config_error(
                "session timeout must be nonzero and at most 24 hours",
            ));
        }
        Ok(())
    }

    pub fn pending_path(&self, envelope_sha256: Sha256Digest) -> PathBuf {
        self.pending_dir.join(envelope_sha256.to_hex())
    }

    pub fn pending_envelope_path(&self, envelope_sha256: Sha256Digest) -> PathBuf {
        self.pending_path(envelope_sha256)
            .join(PENDING_ENVELOPE_NAME)
    }

    pub fn pending_artifact_path(
        &self,
        envelope_sha256: Sha256Digest,
        kind: ArtifactKind,
    ) -> PathBuf {
        self.pending_path(envelope_sha256)
            .join(pending_artifact_name(kind))
    }
}

fn config_error(reason: impl Into<String>) -> PublisherError {
    PublisherError::new(PublisherStage::Config, reason)
}

fn handoff_error(reason: impl Into<String>) -> PublisherError {
    PublisherError::new(PublisherStage::Handoff, reason)
}

fn pending_error(reason: impl Into<String>) -> PublisherError {
    PublisherError::new(PublisherStage::Pending, reason)
}

fn map_admission(error: AdmissionError) -> PublisherError {
    let stage = match error.stage() {
        AdmissionStage::Config => PublisherStage::Config,
        AdmissionStage::Verification => PublisherStage::Verification,
        AdmissionStage::Admission => PublisherStage::Admission,
        AdmissionStage::Volume | AdmissionStage::Capacity => PublisherStage::Storage,
        AdmissionStage::Inbox => PublisherStage::Inbox,
        AdmissionStage::Cleanup => PublisherStage::Cleanup,
    };
    PublisherError::new(
        stage,
        format!("admission {}: {}", error.stage().as_str(), error.reason()),
    )
}

fn verification_error(error: ReleaseError) -> PublisherError {
    PublisherError::new(
        PublisherStage::Verification,
        format!(
            "independent envelope verification failed: {}",
            verification_reason(error)
        ),
    )
}

fn pending_artifact_name(kind: ArtifactKind) -> &'static str {
    kind.as_str()
}

fn current_owner() -> (u32, u32) {
    unsafe { (libc::geteuid(), libc::getegid()) }
}

/// Startup cleanup of an abandoned unverified inbox. The admission lock is
/// acquired non-blocking so an active session is never disturbed; ready,
/// accepted, and pending storage are never touched.
pub fn cleanup_abandoned(config: &PublisherConfig) -> Result<(), PublisherError> {
    config.validate()?;
    let admission = &config.admission;
    admission::validate_staging_root(admission).map_err(map_admission)?;
    let _lock =
        admission::acquire_admission_lock(&admission.staging_root).map_err(map_admission)?;
    match fs::symlink_metadata(&admission.inbox_dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(PublisherError::new(
                PublisherStage::Cleanup,
                format!("cannot inspect abandoned inbox: {error}"),
            ));
        }
        Ok(metadata) => {
            if metadata.file_type().is_symlink() {
                return Err(PublisherError::new(
                    PublisherStage::Cleanup,
                    "abandoned inbox path is a symlink; refusing cleanup",
                ));
            }
            if !metadata.is_dir() {
                return Err(PublisherError::new(
                    PublisherStage::Cleanup,
                    "abandoned inbox path is not a directory; refusing cleanup",
                ));
            }
            fs::remove_dir_all(&admission.inbox_dir).map_err(|error| {
                PublisherError::new(
                    PublisherStage::Cleanup,
                    format!("cannot remove abandoned inbox: {error}"),
                )
            })?;
        }
    }
    cleanup_uncommitted_pending_staging(config)
}

fn cleanup_uncommitted_pending_staging(config: &PublisherConfig) -> Result<(), PublisherError> {
    match fs::symlink_metadata(&config.pending_dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(PublisherError::new(
            PublisherStage::Cleanup,
            format!("cannot inspect pending storage for abandoned staging: {error}"),
        )),
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(PublisherError::new(
                    PublisherStage::Cleanup,
                    "pending storage path is not a directory; refusing abandoned staging cleanup",
                ));
            }
            let entries = fs::read_dir(&config.pending_dir).map_err(|error| {
                PublisherError::new(
                    PublisherStage::Cleanup,
                    format!("cannot read pending storage for abandoned staging: {error}"),
                )
            })?;
            for entry in entries {
                let entry = entry.map_err(|error| {
                    PublisherError::new(
                        PublisherStage::Cleanup,
                        format!("cannot inspect pending storage entry: {error}"),
                    )
                })?;
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                if !name.starts_with(".incoming-") {
                    continue;
                }
                let path = entry.path();
                let metadata = fs::symlink_metadata(&path).map_err(|error| {
                    PublisherError::new(
                        PublisherStage::Cleanup,
                        format!("cannot inspect abandoned pending staging: {error}"),
                    )
                })?;
                if metadata.file_type().is_symlink() || !metadata.is_dir() {
                    return Err(PublisherError::new(
                        PublisherStage::Cleanup,
                        "abandoned pending staging entry is not a directory; refusing cleanup",
                    ));
                }
                fs::remove_dir_all(&path).map_err(|error| {
                    PublisherError::new(
                        PublisherStage::Cleanup,
                        format!("cannot remove abandoned pending staging: {error}"),
                    )
                })?;
            }
            Ok(())
        }
    }
}

fn prepare_pending_dir(config: &PublisherConfig) -> Result<(), PublisherError> {
    match fs::symlink_metadata(&config.pending_dir) {
        Ok(metadata) => {
            validate_pending_dir(&metadata)?;
            validate_pending_same_device(&config.admission.staging_root, &config.pending_dir)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let mut builder = DirBuilder::new();
            builder.mode(0o700);
            builder.create(&config.pending_dir).map_err(|error| {
                pending_error(format!("cannot allocate pending storage: {error}"))
            })?;
            let setup = (|| -> Result<(), PublisherError> {
                fs::set_permissions(&config.pending_dir, fs::Permissions::from_mode(0o700))
                    .map_err(|error| {
                        pending_error(format!("cannot set pending storage permissions: {error}"))
                    })?;
                let metadata = fs::symlink_metadata(&config.pending_dir).map_err(|error| {
                    pending_error(format!("cannot inspect pending storage: {error}"))
                })?;
                validate_pending_dir(&metadata)?;
                validate_pending_same_device(&config.admission.staging_root, &config.pending_dir)
            })();
            if let Err(error) = setup {
                let _ = fs::remove_dir(&config.pending_dir);
                return Err(error);
            }
            Ok(())
        }
        Err(error) => Err(pending_error(format!(
            "cannot inspect pending storage: {error}"
        ))),
    }
}

fn validate_pending_same_device(
    staging_root: &Path,
    pending_dir: &Path,
) -> Result<(), PublisherError> {
    let root = fs::symlink_metadata(staging_root).map_err(|error| {
        pending_error(format!(
            "cannot inspect staging root filesystem for pending storage: {error}"
        ))
    })?;
    let pending = fs::symlink_metadata(pending_dir).map_err(|error| {
        pending_error(format!(
            "cannot inspect pending storage filesystem: {error}"
        ))
    })?;
    if root.file_type().is_symlink() || pending.file_type().is_symlink() {
        return Err(pending_error(
            "pending storage or staging root is a symlink; refusing storage",
        ));
    }
    if !root.is_dir() || !pending.is_dir() {
        return Err(pending_error(
            "pending storage and staging root must be directories",
        ));
    }
    if root.dev() != pending.dev() {
        return Err(pending_error(
            "pending storage is not on the same filesystem/device as the staging root",
        ));
    }
    Ok(())
}

fn validate_pending_dir(metadata: &fs::Metadata) -> Result<(), PublisherError> {
    if metadata.file_type().is_symlink() {
        return Err(pending_error(
            "pending storage path is a symlink; refusing storage",
        ));
    }
    if !metadata.is_dir() {
        return Err(pending_error(
            "pending storage path is not a directory; refusing storage",
        ));
    }
    if metadata.mode() & 0o077 != 0 {
        return Err(pending_error(
            "pending storage permissions are not private; mode must exclude group and other access",
        ));
    }
    let (uid, gid) = current_owner();
    if metadata.uid() != uid || metadata.gid() != gid {
        return Err(pending_error(
            "pending storage ownership does not match the publisher identity",
        ));
    }
    Ok(())
}

fn prepare_handoff_socket(path: &Path, socket_gid: u32) -> Result<UnixListener, PublisherError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() {
                return Err(handoff_error(
                    "handoff socket path is a symlink; refusing to replace it",
                ));
            }
            if !metadata.file_type().is_socket() {
                return Err(handoff_error(
                    "handoff socket path exists and is not a Unix socket; refusing to replace it",
                ));
            }
            // The caller holds the singleton publisher lock, so any existing
            // socket at this path belongs to a crashed publisher.
            fs::remove_file(path).map_err(|error| {
                handoff_error(format!("cannot remove stale handoff socket: {error}"))
            })?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(handoff_error(format!(
                "cannot inspect handoff socket path: {error}"
            )));
        }
    }
    let listener = UnixListener::bind(path)
        .map_err(|error| handoff_error(format!("cannot bind handoff socket: {error}")))?;
    let uid = current_owner().0;
    let setup = (|| -> Result<(), PublisherError> {
        let path_c = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| handoff_error("handoff socket path contains an interior NUL byte"))?;
        if unsafe { libc::chown(path_c.as_ptr(), uid, socket_gid) } != 0 {
            return Err(handoff_error(format!(
                "cannot apply configured group to handoff socket: {}",
                io::Error::last_os_error()
            )));
        }
        if unsafe { libc::chmod(path_c.as_ptr(), 0o660 as libc::mode_t) } != 0 {
            return Err(handoff_error(format!(
                "cannot set handoff socket permissions: {}",
                io::Error::last_os_error()
            )));
        }
        let metadata = fs::symlink_metadata(path)
            .map_err(|error| handoff_error(format!("cannot inspect handoff socket: {error}")))?;
        if !metadata.file_type().is_socket() {
            return Err(handoff_error("handoff path is not a socket"));
        }
        if metadata.mode() & 0o777 != 0o660 {
            return Err(handoff_error("handoff socket permissions must be 0660"));
        }
        if metadata.uid() != uid || metadata.gid() != socket_gid {
            return Err(handoff_error(
                "handoff socket ownership does not match the publisher and shared group",
            ));
        }
        Ok(())
    })();
    if let Err(error) = setup {
        let _ = fs::remove_file(path);
        return Err(error);
    }
    Ok(listener)
}

fn handoff_peer_uid(stream: &UnixStream) -> Result<u32, PublisherError> {
    let fd = stream.as_raw_fd();
    #[cfg(target_os = "macos")]
    {
        let mut uid: libc::uid_t = 0;
        let mut gid: libc::gid_t = 0;
        let result = unsafe { libc::getpeereid(fd, &mut uid, &mut gid) };
        if result != 0 {
            return Err(handoff_error("cannot validate handoff peer credentials"));
        }
        Ok(uid)
    }
    #[cfg(target_os = "linux")]
    {
        let mut credentials = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let result = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&mut credentials as *mut libc::ucred).cast::<libc::c_void>(),
                &mut length,
            )
        };
        if result != 0 || length as usize != std::mem::size_of::<libc::ucred>() {
            return Err(handoff_error("cannot validate handoff peer credentials"));
        }
        Ok(credentials.uid)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = fd;
        Err(handoff_error(
            "handoff peer credential validation is unsupported on this platform",
        ))
    }
}

fn rename_noreplace(source: &Path, destination: &Path) -> io::Result<()> {
    let source = CString::new(source.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "source path contains NUL"))?;
    let destination = CString::new(destination.as_os_str().as_bytes()).map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidInput, "destination path contains NUL")
    })?;
    #[cfg(target_os = "macos")]
    {
        let result =
            unsafe { libc::renamex_np(source.as_ptr(), destination.as_ptr(), libc::RENAME_EXCL) };
        if result == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
    #[cfg(target_os = "linux")]
    {
        let result = unsafe {
            libc::renameat2(
                libc::AT_FDCWD,
                source.as_ptr(),
                libc::AT_FDCWD,
                destination.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        if result == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (source, destination);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "atomic no-replace rename is unsupported on this platform",
        ))
    }
}

fn acquire_publisher_lock(staging_root: &Path) -> Result<File, PublisherError> {
    let lock_path = publisher_lock_path(staging_root);
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).mode(0o600);
    options.custom_flags(libc::O_NOFOLLOW);
    let file = options
        .open(&lock_path)
        .map_err(|error| handoff_error(format!("cannot open publisher singleton lock: {error}")))?;
    let metadata = file.metadata().map_err(|error| {
        handoff_error(format!("cannot inspect publisher singleton lock: {error}"))
    })?;
    if !metadata.is_file() {
        return Err(handoff_error(
            "publisher singleton lock path is not a regular file",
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
            return Err(handoff_error(
                "another publisher instance is active; refusing startup",
            ));
        }
        return Err(handoff_error(format!(
            "cannot lock publisher singleton file: {error}"
        )));
    }
    Ok(file)
}

struct ActiveSession {
    id: SessionId,
    envelope: Vec<u8>,
    guard: AdmissionGuard,
    started: Instant,
}

pub struct PublisherService<P: VolumeProbe> {
    config: PublisherConfig,
    controller: AdmissionController<P>,
    listener: UnixListener,
    socket_path: PathBuf,
    _publisher_lock: File,
    active: Option<ActiveSession>,
}

impl<P: VolumeProbe> PublisherService<P> {
    pub fn start(config: PublisherConfig, probe: P) -> Result<Self, PublisherError> {
        config.validate()?;
        admission::validate_staging_root(&config.admission).map_err(map_admission)?;
        let controller =
            AdmissionController::new(config.admission.clone(), probe).map_err(map_admission)?;
        let publisher_lock = acquire_publisher_lock(&config.admission.staging_root)?;
        prepare_pending_dir(&config)?;
        cleanup_abandoned(&config)?;
        let listener = prepare_handoff_socket(&config.handoff_socket, config.socket_gid)?;
        let socket_path = config.handoff_socket.clone();
        Ok(Self {
            config,
            controller,
            listener,
            socket_path,
            _publisher_lock: publisher_lock,
            active: None,
        })
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// Clears an expired abandoned session, releasing its admission lock and
    /// removing only the unverified inbox. Trusted or accepted state is never
    /// touched.
    pub fn reap_expired(&mut self) -> Result<bool, PublisherError> {
        let expired = self
            .active
            .as_ref()
            .is_some_and(|active| active.started.elapsed() >= self.config.session_timeout);
        if !expired {
            return Ok(false);
        }
        if let Some(active) = self.active.take() {
            active.guard.cleanup().map_err(map_admission)?;
        }
        Ok(true)
    }

    fn abort_active_session(&mut self, session: SessionId) -> Result<(), PublisherError> {
        if self
            .active
            .as_ref()
            .is_some_and(|active| active.id == session)
        {
            if let Some(active) = self.active.take() {
                active.guard.cleanup().map_err(map_admission)?;
            }
        }
        Ok(())
    }

    /// Accept and handle one restricted local handoff request. While a
    /// transfer session is active, waiting is bounded by the configured
    /// session timeout so an abandoned session is reaped even if no new
    /// request arrives. Connection-level failures are contained to that
    /// client so the publisher keeps serving subsequent sessions.
    pub fn serve_one(&mut self) -> Result<(), PublisherError> {
        loop {
            self.reap_expired()?;
            let timeout_ms = self.active.as_ref().map(|active| {
                let remaining = self
                    .config
                    .session_timeout
                    .saturating_sub(active.started.elapsed());
                if remaining.is_zero() {
                    0
                } else {
                    remaining.as_millis().min(i32::MAX as u128).max(1) as i32
                }
            });
            let mut pollfd = libc::pollfd {
                fd: self.listener.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut pollfd, 1, timeout_ms.unwrap_or(-1)) };
            if ready < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(PublisherError::new(
                    PublisherStage::Handoff,
                    format!("cannot wait for handoff connection: {error}"),
                ));
            }
            if ready == 0 {
                self.reap_expired()?;
                continue;
            }
            if pollfd.revents & libc::POLLNVAL != 0 {
                return Err(PublisherError::new(
                    PublisherStage::Handoff,
                    "handoff listener became invalid while waiting",
                ));
            }
            let (stream, _address) = self.listener.accept().map_err(|error| {
                PublisherError::new(
                    PublisherStage::Handoff,
                    format!("cannot accept handoff connection: {error}"),
                )
            })?;
            return self.handle_connection(stream);
        }
    }

    fn handle_connection(&mut self, mut stream: UnixStream) -> Result<(), PublisherError> {
        let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(RESPONSE_WRITE_TIMEOUT));
        let peer = handoff_peer_uid(&stream);
        let allowed = match &peer {
            Ok(uid) => self.config.allowed_client_uids.contains(uid),
            Err(_) => false,
        };
        if !allowed {
            let error = match peer {
                Ok(_) => handoff_error("handoff client peer UID is not allowed"),
                Err(error) => error,
            };
            let body = encode_error_response(&error);
            let _ = write_frame(&mut stream, &body);
            return Ok(());
        }
        let request = match read_handoff_request(&mut stream) {
            Ok(request) => request,
            Err(error) => {
                let body = encode_error_response(&error);
                let _ = write_frame(&mut stream, &body);
                return Ok(());
            }
        };
        self.reap_expired()?;
        let (body, created_session) = match self.dispatch(request) {
            Ok(HandoffResponse::Begin(session)) => (
                encode_ok_response(HandoffResponse::Begin(session)),
                Some(session),
            ),
            Ok(response) => (encode_ok_response(response), None),
            Err(error) => (encode_error_response(&error), None),
        };
        if write_frame(&mut stream, &body).is_err() {
            if let Some(session) = created_session {
                self.abort_active_session(session)?;
            }
        }
        Ok(())
    }

    fn dispatch(&mut self, request: HandoffRequest) -> Result<HandoffResponse, PublisherError> {
        match request {
            HandoffRequest::Begin { envelope } => {
                self.handle_begin(envelope).map(HandoffResponse::Begin)
            }
            HandoffRequest::Finish {
                session,
                server_success,
            } => self
                .handle_finish(session, server_success)
                .map(HandoffResponse::Finish),
        }
    }

    fn handle_begin(&mut self, envelope: Vec<u8>) -> Result<SessionId, PublisherError> {
        if self.active.is_some() {
            return Err(PublisherError::new(
                PublisherStage::Admission,
                "another upload session is active; refusing concurrent admission",
            ));
        }
        let guard = self.controller.admit(&envelope).map_err(map_admission)?;
        let id = generate_session_id()?;
        self.active = Some(ActiveSession {
            id,
            envelope,
            guard,
            started: Instant::now(),
        });
        Ok(id)
    }

    fn handle_finish(
        &mut self,
        session: SessionId,
        server_success: bool,
    ) -> Result<VerifiedPending, PublisherError> {
        let active = match self.active.take() {
            None => {
                return Err(PublisherError::new(
                    PublisherStage::Session,
                    "no active transfer session",
                ));
            }
            Some(active) if active.id != session => {
                self.active = Some(active);
                return Err(PublisherError::new(
                    PublisherStage::Session,
                    "session token does not match the active transfer",
                ));
            }
            Some(active) => active,
        };
        complete_active_session(&self.config, active, server_success)
    }
}

impl<P: VolumeProbe> Drop for PublisherService<P> {
    fn drop(&mut self) {
        if let Ok(metadata) = fs::symlink_metadata(&self.socket_path) {
            if metadata.file_type().is_socket() {
                let _ = fs::remove_file(&self.socket_path);
            }
        }
    }
}

fn generate_session_id() -> Result<SessionId, PublisherError> {
    let mut bytes = [0u8; 16];
    let mut file = File::open("/dev/urandom").map_err(|error| {
        PublisherError::new(
            PublisherStage::Session,
            format!("cannot open /dev/urandom for session token: {error}"),
        )
    })?;
    file.read_exact(&mut bytes).map_err(|error| {
        PublisherError::new(
            PublisherStage::Session,
            format!("cannot read session token: {error}"),
        )
    })?;
    Ok(SessionId(bytes))
}

fn complete_active_session(
    config: &PublisherConfig,
    active: ActiveSession,
    server_success: bool,
) -> Result<VerifiedPending, PublisherError> {
    let ActiveSession {
        id,
        envelope,
        guard,
        ..
    } = active;
    if !server_success {
        return match guard.cleanup().map_err(map_admission) {
            Ok(()) => Err(PublisherError::new(
                PublisherStage::Transfer,
                "transfer was not server-successful; unverified inbox cleared",
            )),
            Err(error) => Err(error),
        };
    }
    let outcome = verify_and_stage_pending(config, &id, &envelope, &guard);
    match outcome {
        Ok(pending) => match guard.cleanup().map_err(map_admission) {
            Ok(()) => Ok(pending),
            Err(error) => {
                let _ = fs::remove_dir_all(config.pending_path(pending.envelope_sha256()));
                Err(error)
            }
        },
        Err(error) => match guard.cleanup().map_err(map_admission) {
            Ok(()) => Err(error),
            Err(cleanup_error) => Err(cleanup_error),
        },
    }
}

fn verify_and_stage_pending(
    config: &PublisherConfig,
    session: &SessionId,
    envelope: &[u8],
    guard: &AdmissionGuard,
) -> Result<VerifiedPending, PublisherError> {
    let verified = verify_envelope(
        envelope,
        &config.admission.pinned_release_cert,
        &config.admission.expected_target,
    )
    .map_err(verification_error)?;
    if verified.envelope_sha256() != guard.envelope_sha256()
        || verified.manifest() != guard.manifest()
    {
        return Err(PublisherError::new(
            PublisherStage::Verification,
            "independently verified envelope does not match the admitted session",
        ));
    }
    let manifest = verified.manifest();
    let digest = verified.envelope_sha256();
    validate_pending_same_device(&config.admission.staging_root, &config.pending_dir)?;
    let inbox = guard.inbox_path();
    validate_inbox_membership(&config.admission, inbox, manifest)?;

    let temp = config.pending_dir.join(format!(
        ".incoming-{}-{}",
        digest.to_hex(),
        session.to_hex()
    ));
    let mut builder = DirBuilder::new();
    builder.mode(0o700);
    builder.create(&temp).map_err(|error| {
        pending_error(format!(
            "cannot allocate pending staging directory: {error}"
        ))
    })?;
    let stage_result = (|| -> Result<(), PublisherError> {
        fs::set_permissions(&temp, fs::Permissions::from_mode(0o700)).map_err(|error| {
            pending_error(format!(
                "cannot set pending staging directory permissions: {error}"
            ))
        })?;
        write_envelope_copy(&temp.join(PENDING_ENVELOPE_NAME), envelope)?;
        for artifact in manifest.artifacts() {
            let source = inbox.join(artifact.basename());
            let destination = temp.join(pending_artifact_name(artifact.kind()));
            copy_and_verify_artifact(&source, &destination, artifact)?;
        }
        Ok(())
    })();
    if let Err(error) = stage_result {
        let _ = fs::remove_dir_all(&temp);
        return Err(error);
    }

    let final_path = config.pending_path(digest);
    if let Err(error) = rename_noreplace(&temp, &final_path) {
        let _ = fs::remove_dir_all(&temp);
        let already_exists = error.kind() == io::ErrorKind::AlreadyExists
            || error.raw_os_error() == Some(libc::EEXIST);
        if already_exists {
            return Err(pending_error(
                "pending record already exists for this envelope; refusing to replace it",
            ));
        }
        return Err(pending_error(format!(
            "cannot commit pending record: {error}"
        )));
    }
    Ok(VerifiedPending {
        envelope_sha256: digest,
    })
}

fn write_envelope_copy(destination: &Path, envelope: &[u8]) -> Result<(), PublisherError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true).mode(0o600);
    let mut file = options.open(destination).map_err(|error| {
        pending_error(format!("cannot create pending envelope record: {error}"))
    })?;
    file.write_all(envelope)
        .map_err(|error| pending_error(format!("cannot write pending envelope record: {error}")))?;
    file.sync_all()
        .map_err(|error| pending_error(format!("cannot sync pending envelope record: {error}")))
}

fn validate_inbox_membership(
    config: &AdmissionConfig,
    inbox: &Path,
    manifest: &ReleaseManifest,
) -> Result<(), PublisherError> {
    let metadata = fs::symlink_metadata(inbox).map_err(|error| {
        PublisherError::new(
            PublisherStage::Inbox,
            format!("cannot inspect session inbox: {error}"),
        )
    })?;
    if metadata.file_type().is_symlink() {
        return Err(PublisherError::new(
            PublisherStage::Inbox,
            "session inbox path is a symlink; refusing verification",
        ));
    }
    if !metadata.is_dir() {
        return Err(PublisherError::new(
            PublisherStage::Inbox,
            "session inbox path is not a directory; refusing verification",
        ));
    }
    if metadata.mode() & 0o777 != 0o770 {
        return Err(PublisherError::new(
            PublisherStage::Inbox,
            "session inbox permissions must be 0770 (publisher owner and shared group only)",
        ));
    }
    let expected_uid = config
        .expected_owner
        .map(|(uid, _)| uid)
        .unwrap_or_else(|| current_owner().0);
    if metadata.uid() != expected_uid || metadata.gid() != config.inbox_gid {
        return Err(PublisherError::new(
            PublisherStage::Inbox,
            "session inbox ownership does not match the publisher owner and shared group",
        ));
    }

    let mut seen = [false; 3];
    let entries = fs::read_dir(inbox).map_err(|error| {
        PublisherError::new(
            PublisherStage::Inbox,
            format!("cannot read session inbox: {error}"),
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|error| {
            PublisherError::new(
                PublisherStage::Inbox,
                format!("cannot inspect inbox entry: {error}"),
            )
        })?;
        let path = entry.path();
        let entry_metadata = fs::symlink_metadata(&path).map_err(|error| {
            PublisherError::new(
                PublisherStage::Inbox,
                format!("cannot inspect inbox entry metadata: {error}"),
            )
        })?;
        let file_type = entry_metadata.file_type();
        if file_type.is_symlink() {
            return Err(PublisherError::new(
                PublisherStage::Inbox,
                "inbox contains a symlink entry; refusing verification",
            ));
        }
        if file_type.is_dir() {
            return Err(PublisherError::new(
                PublisherStage::Inbox,
                "inbox contains a directory entry; refusing verification",
            ));
        }
        if !file_type.is_file() {
            return Err(PublisherError::new(
                PublisherStage::Inbox,
                "inbox contains a non-regular or special entry; refusing verification",
            ));
        }
        let name = entry.file_name();
        let name = name.to_str().ok_or_else(|| {
            PublisherError::new(
                PublisherStage::Inbox,
                "inbox contains a non-UTF-8 entry name; refusing verification",
            )
        })?;
        let index = manifest
            .artifacts()
            .iter()
            .position(|artifact| artifact.basename() == name)
            .ok_or_else(|| {
                PublisherError::new(
                    PublisherStage::Inbox,
                    "inbox contains an unexpected entry; refusing verification",
                )
            })?;
        if seen[index] {
            return Err(PublisherError::new(
                PublisherStage::Inbox,
                "inbox contains a duplicate expected entry; refusing verification",
            ));
        }
        let artifact = &manifest.artifacts()[index];
        if entry_metadata.len() != artifact.length() {
            return Err(PublisherError::new(
                PublisherStage::Inbox,
                format!(
                    "inbox {} artifact length does not match the signed manifest",
                    artifact.kind().as_str()
                ),
            ));
        }
        seen[index] = true;
    }
    for (index, artifact) in manifest.artifacts().iter().enumerate() {
        if !seen[index] {
            return Err(PublisherError::new(
                PublisherStage::Inbox,
                format!("inbox is missing the {} artifact", artifact.kind().as_str()),
            ));
        }
    }
    Ok(())
}

fn copy_and_verify_artifact(
    source: &Path,
    destination: &Path,
    artifact: &Artifact,
) -> Result<(), PublisherError> {
    let kind = artifact.kind();
    let mut source_options = OpenOptions::new();
    source_options.read(true);
    source_options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let mut source_file = source_options.open(source).map_err(|error| {
        PublisherError::new(
            PublisherStage::Inbox,
            format!("cannot open {} inbox artifact: {error}", kind.as_str()),
        )
    })?;
    let source_metadata = source_file.metadata().map_err(|error| {
        PublisherError::new(
            PublisherStage::Inbox,
            format!("cannot inspect {} inbox artifact: {error}", kind.as_str()),
        )
    })?;
    if !source_metadata.is_file() {
        return Err(PublisherError::new(
            PublisherStage::Inbox,
            format!("{} inbox artifact is not a regular file", kind.as_str()),
        ));
    }
    if source_metadata.len() != artifact.length() {
        return Err(PublisherError::new(
            PublisherStage::Inbox,
            format!(
                "{} inbox artifact length changed after membership validation",
                kind.as_str()
            ),
        ));
    }

    let mut destination_options = OpenOptions::new();
    destination_options.write(true).create_new(true).mode(0o600);
    let mut destination_file = destination_options.open(destination).map_err(|error| {
        pending_error(format!(
            "cannot create pending {} copy: {error}",
            kind.as_str()
        ))
    })?;
    let mut buffer = [0u8; 64 * 1024];
    let mut remaining = artifact.length();
    while remaining > 0 {
        let want = remaining.min(buffer.len() as u64) as usize;
        let read = source_file.read(&mut buffer[..want]).map_err(|error| {
            PublisherError::new(
                PublisherStage::Inbox,
                format!("cannot read {} inbox artifact: {error}", kind.as_str()),
            )
        })?;
        if read == 0 {
            return Err(PublisherError::new(
                PublisherStage::Inbox,
                format!(
                    "{} inbox artifact ended before its declared length",
                    kind.as_str()
                ),
            ));
        }
        destination_file
            .write_all(&buffer[..read])
            .map_err(|error| {
                pending_error(format!(
                    "cannot write pending {} copy: {error}",
                    kind.as_str()
                ))
            })?;
        remaining -= read as u64;
    }
    let mut extra = [0u8; 1];
    let extra_read = source_file.read(&mut extra).map_err(|error| {
        PublisherError::new(
            PublisherStage::Inbox,
            format!("cannot read {} inbox artifact: {error}", kind.as_str()),
        )
    })?;
    if extra_read != 0 {
        return Err(PublisherError::new(
            PublisherStage::Inbox,
            format!(
                "{} inbox artifact contains bytes beyond its declared length",
                kind.as_str()
            ),
        ));
    }
    destination_file.sync_all().map_err(|error| {
        pending_error(format!(
            "cannot sync pending {} copy: {error}",
            kind.as_str()
        ))
    })?;
    drop(destination_file);
    verify_pending_copy(destination, artifact)
}

fn verify_pending_copy(destination: &Path, artifact: &Artifact) -> Result<(), PublisherError> {
    let kind = artifact.kind();
    let mut file = File::open(destination).map_err(|error| {
        pending_error(format!(
            "cannot reopen pending {} copy: {error}",
            kind.as_str()
        ))
    })?;
    let metadata = file.metadata().map_err(|error| {
        pending_error(format!(
            "cannot inspect pending {} copy: {error}",
            kind.as_str()
        ))
    })?;
    if !metadata.is_file() || metadata.len() != artifact.length() {
        return Err(PublisherError::new(
            PublisherStage::Digest,
            format!(
                "pending {} copy length does not match the signed manifest",
                kind.as_str()
            ),
        ));
    }
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let read = file.read(&mut buffer).map_err(|error| {
            pending_error(format!(
                "cannot read pending {} copy for verification: {error}",
                kind.as_str()
            ))
        })?;
        if read == 0 {
            break;
        }
        total = total.checked_add(read as u64).ok_or_else(|| {
            PublisherError::new(PublisherStage::Digest, "pending copy length overflow")
        })?;
        hasher.update(&buffer[..read]);
        if total > artifact.length() {
            return Err(PublisherError::new(
                PublisherStage::Digest,
                format!("pending {} copy exceeds declared length", kind.as_str()),
            ));
        }
    }
    if total != artifact.length() {
        return Err(PublisherError::new(
            PublisherStage::Digest,
            format!(
                "pending {} copy length does not match the signed manifest",
                kind.as_str()
            ),
        ));
    }
    let mut digest = [0u8; 32];
    digest.copy_from_slice(&hasher.finalize());
    if Sha256Digest::from_bytes(digest) != artifact.sha256() {
        return Err(PublisherError::new(
            PublisherStage::Digest,
            format!(
                "pending {} copy SHA-256 does not match the signed manifest",
                kind.as_str()
            ),
        ));
    }
    Ok(())
}

enum HandoffRequest {
    Begin {
        envelope: Vec<u8>,
    },
    Finish {
        session: SessionId,
        server_success: bool,
    },
}

enum HandoffResponse {
    Begin(SessionId),
    Finish(VerifiedPending),
}

enum ClientResponse {
    Begin(SessionId),
    Finish(VerifiedPending),
}

fn read_exact_stage(
    stream: &mut UnixStream,
    buffer: &mut [u8],
    label: &str,
) -> Result<(), PublisherError> {
    stream.read_exact(buffer).map_err(|error| {
        let reason = match error.kind() {
            io::ErrorKind::UnexpectedEof => format!("truncated {label}"),
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
                format!("timed out reading {label}")
            }
            _ => format!("cannot read {label}: {error}"),
        };
        handoff_error(reason)
    })
}

fn read_handoff_request(stream: &mut UnixStream) -> Result<HandoffRequest, PublisherError> {
    let mut header = [0u8; 4];
    read_exact_stage(stream, &mut header, "handoff request frame header")?;
    let length = u32::from_be_bytes(header) as usize;
    if length == 0 {
        return Err(handoff_error("handoff request frame is empty"));
    }
    if length > MAX_HANDOFF_REQUEST_BYTES {
        return Err(handoff_error(format!(
            "handoff request frame exceeds maximum size of {MAX_HANDOFF_REQUEST_BYTES} bytes"
        )));
    }
    let mut body = vec![0u8; length];
    read_exact_stage(stream, &mut body, "handoff request frame")?;
    parse_handoff_request(&body)
}

fn parse_handoff_request(body: &[u8]) -> Result<HandoffRequest, PublisherError> {
    if body.len() < 2 {
        return Err(handoff_error("malformed handoff request frame"));
    }
    if body[0] != WIRE_VERSION {
        return Err(handoff_error("unsupported handoff protocol version"));
    }
    match body[1] {
        REQUEST_BEGIN => {
            if body.len() < 6 {
                return Err(handoff_error(
                    "malformed begin request: truncated envelope header",
                ));
            }
            let envelope_length = u32::from_be_bytes([body[2], body[3], body[4], body[5]]) as usize;
            if envelope_length == 0 {
                return Err(handoff_error("begin request envelope must not be empty"));
            }
            if envelope_length > MAX_ENVELOPE_BYTES {
                return Err(handoff_error("begin request envelope exceeds maximum size"));
            }
            let expected = 6usize
                .checked_add(envelope_length)
                .ok_or_else(|| handoff_error("begin request envelope length overflow"))?;
            if body.len() < expected {
                return Err(handoff_error(
                    "malformed begin request: truncated envelope body",
                ));
            }
            if body.len() > expected {
                return Err(handoff_error(
                    "malformed begin request: trailing extra data",
                ));
            }
            Ok(HandoffRequest::Begin {
                envelope: body[6..].to_vec(),
            })
        }
        REQUEST_FINISH => {
            let expected = 2 + 16 + 1;
            if body.len() < expected {
                return Err(handoff_error(
                    "malformed finish request: truncated session fields",
                ));
            }
            if body.len() > expected {
                return Err(handoff_error(
                    "malformed finish request: trailing extra data",
                ));
            }
            let mut session_bytes = [0u8; 16];
            session_bytes.copy_from_slice(&body[2..18]);
            let server_success = match body[18] {
                0 => false,
                1 => true,
                _ => {
                    return Err(handoff_error(
                        "malformed finish request: server-success flag must be 0 or 1",
                    ));
                }
            };
            Ok(HandoffRequest::Finish {
                session: SessionId(session_bytes),
                server_success,
            })
        }
        _ => Err(handoff_error("unknown handoff request kind")),
    }
}

fn encode_ok_response(response: HandoffResponse) -> Vec<u8> {
    match response {
        HandoffResponse::Begin(session) => {
            let mut body = Vec::with_capacity(2 + 16);
            body.push(RESPONSE_OK);
            body.push(REQUEST_BEGIN);
            body.extend_from_slice(session.as_bytes());
            body
        }
        HandoffResponse::Finish(pending) => {
            let mut body = Vec::with_capacity(2 + 32);
            body.push(RESPONSE_OK);
            body.push(REQUEST_FINISH);
            body.extend_from_slice(pending.envelope_sha256().as_bytes());
            body
        }
    }
}

fn bounded_reason(reason: &str) -> &str {
    if reason.len() <= MAX_REASON_BYTES {
        return reason;
    }
    let mut end = MAX_REASON_BYTES;
    while end > 0 && !reason.is_char_boundary(end) {
        end -= 1;
    }
    &reason[..end]
}

fn encode_error_response(error: &PublisherError) -> Vec<u8> {
    let stage = error.stage().as_str().as_bytes();
    let reason = bounded_reason(error.reason()).as_bytes();
    let mut body = Vec::with_capacity(1 + 1 + stage.len() + 4 + reason.len());
    body.push(RESPONSE_ERROR);
    body.push(stage.len() as u8);
    body.extend_from_slice(stage);
    body.extend_from_slice(&(reason.len() as u32).to_be_bytes());
    body.extend_from_slice(reason);
    body
}

fn write_frame(stream: &mut UnixStream, body: &[u8]) -> io::Result<()> {
    let length = u32::try_from(body.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "handoff frame too large"))?;
    stream.write_all(&length.to_be_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn parse_handoff_response(body: &[u8]) -> Result<ClientResponse, PublisherError> {
    if body.len() < 2 {
        return Err(handoff_error("malformed handoff response frame"));
    }
    match body[0] {
        RESPONSE_OK => match body[1] {
            REQUEST_BEGIN => {
                if body.len() != 2 + 16 {
                    return Err(handoff_error("malformed handoff begin response"));
                }
                let mut session_bytes = [0u8; 16];
                session_bytes.copy_from_slice(&body[2..18]);
                Ok(ClientResponse::Begin(SessionId(session_bytes)))
            }
            REQUEST_FINISH => {
                if body.len() != 2 + 32 {
                    return Err(handoff_error("malformed handoff finish response"));
                }
                let mut digest = [0u8; 32];
                digest.copy_from_slice(&body[2..34]);
                Ok(ClientResponse::Finish(VerifiedPending {
                    envelope_sha256: Sha256Digest::from_bytes(digest),
                }))
            }
            _ => Err(handoff_error("malformed handoff response kind")),
        },
        RESPONSE_ERROR => {
            if body.len() < 6 {
                return Err(handoff_error("malformed handoff error response"));
            }
            let stage_length = body[1] as usize;
            let reason_offset = 2usize
                .checked_add(stage_length)
                .and_then(|value| value.checked_add(4))
                .ok_or_else(|| handoff_error("malformed handoff error response"))?;
            if body.len() < reason_offset {
                return Err(handoff_error("malformed handoff error response"));
            }
            let stage_token = std::str::from_utf8(&body[2..2 + stage_length])
                .map_err(|_| handoff_error("malformed handoff error response stage"))?;
            let stage = PublisherStage::parse(stage_token)
                .ok_or_else(|| handoff_error("unknown handoff error stage"))?;
            let reason_length = u32::from_be_bytes(
                body[2 + stage_length..2 + stage_length + 4]
                    .try_into()
                    .map_err(|_| handoff_error("malformed handoff error response"))?,
            ) as usize;
            let expected = reason_offset
                .checked_add(reason_length)
                .ok_or_else(|| handoff_error("malformed handoff error response"))?;
            if body.len() != expected {
                return Err(handoff_error("malformed handoff error response"));
            }
            let reason = std::str::from_utf8(&body[reason_offset..])
                .map_err(|_| handoff_error("handoff error reason is not valid UTF-8"))?;
            Err(PublisherError::new(stage, reason.to_owned()))
        }
        _ => Err(handoff_error("malformed handoff response status")),
    }
}

fn read_handoff_response(stream: &mut UnixStream) -> Result<ClientResponse, PublisherError> {
    let mut header = [0u8; 4];
    read_exact_stage(stream, &mut header, "handoff response frame header")?;
    let length = u32::from_be_bytes(header) as usize;
    if length == 0 {
        return Err(handoff_error("handoff response frame is empty"));
    }
    if length > MAX_HANDOFF_RESPONSE_BYTES {
        return Err(handoff_error("handoff response frame exceeds maximum size"));
    }
    let mut body = vec![0u8; length];
    read_exact_stage(stream, &mut body, "handoff response frame")?;
    parse_handoff_response(&body)
}

#[derive(Debug, Clone)]
pub struct PublisherClient {
    socket_path: PathBuf,
    request_timeout: Duration,
    finish_response_timeout: Duration,
}

impl PublisherClient {
    pub fn new(socket_path: PathBuf) -> Self {
        Self {
            socket_path,
            request_timeout: IO_TIMEOUT,
            finish_response_timeout: DEFAULT_FINISH_RESPONSE_TIMEOUT,
        }
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// Overrides the short timeout used for begin requests and socket writes.
    /// Clamped to the bounded `[1ms, 60s]` range.
    pub fn with_request_timeout(mut self, timeout: Duration) -> Self {
        self.request_timeout = timeout.clamp(MIN_IO_TIMEOUT, MAX_REQUEST_TIMEOUT);
        self
    }

    /// Overrides the bounded wait for a `finish` response, which covers the
    /// publisher's copy, sync, and SHA-256 verification of all artifacts.
    /// Clamped to `[1ms, MAX_FINISH_RESPONSE_TIMEOUT]`.
    pub fn with_finish_response_timeout(mut self, timeout: Duration) -> Self {
        self.finish_response_timeout = timeout.clamp(MIN_IO_TIMEOUT, MAX_FINISH_RESPONSE_TIMEOUT);
        self
    }

    pub fn finish_response_timeout(&self) -> Duration {
        self.finish_response_timeout
    }

    pub fn begin(&self, envelope: &[u8]) -> Result<SessionId, PublisherError> {
        if envelope.is_empty() {
            return Err(handoff_error("begin request envelope must not be empty"));
        }
        if envelope.len() > MAX_ENVELOPE_BYTES {
            return Err(handoff_error(format!(
                "begin request envelope exceeds maximum size of {MAX_ENVELOPE_BYTES} bytes"
            )));
        }
        let mut body = Vec::with_capacity(6 + envelope.len());
        body.push(WIRE_VERSION);
        body.push(REQUEST_BEGIN);
        body.extend_from_slice(&(envelope.len() as u32).to_be_bytes());
        body.extend_from_slice(envelope);
        match self.exchange(&body, self.request_timeout)? {
            ClientResponse::Begin(session) => Ok(session),
            ClientResponse::Finish(_) => {
                Err(handoff_error("unexpected finish response to begin request"))
            }
        }
    }

    /// Submits the server-successful transfer for verification. Waiting for
    /// the response uses the bounded finish response timeout (default
    /// [`DEFAULT_FINISH_RESPONSE_TIMEOUT`]) rather than the short request
    /// timeout, because the publisher copies, syncs, and hashes all artifacts
    /// before replying. Task 4.1 may adjust it with
    /// [`PublisherClient::with_finish_response_timeout`] within the bounded
    /// range while keeping the short request timeout for begin/write.
    pub fn finish(
        &self,
        session: SessionId,
        server_success: bool,
    ) -> Result<VerifiedPending, PublisherError> {
        let mut body = Vec::with_capacity(19);
        body.push(WIRE_VERSION);
        body.push(REQUEST_FINISH);
        body.extend_from_slice(session.as_bytes());
        body.push(if server_success { 1 } else { 0 });
        match self.exchange(&body, self.finish_response_timeout)? {
            ClientResponse::Finish(pending) => Ok(pending),
            ClientResponse::Begin(_) => {
                Err(handoff_error("unexpected begin response to finish request"))
            }
        }
    }

    fn exchange(
        &self,
        request_body: &[u8],
        response_timeout: Duration,
    ) -> Result<ClientResponse, PublisherError> {
        let mut stream = UnixStream::connect(&self.socket_path).map_err(|error| {
            handoff_error(format!(
                "cannot connect to publisher handoff socket: {error}"
            ))
        })?;
        let _ = stream.set_write_timeout(Some(self.request_timeout));
        let _ = stream.set_read_timeout(Some(response_timeout));
        if let Err(write_error) = write_frame(&mut stream, request_body) {
            // A disallowed peer is rejected without reading the request, so
            // the server may close before the request write completes. Prefer
            // its sanitized error response when it is already readable.
            let _ = stream.set_read_timeout(Some(self.request_timeout));
            return match read_handoff_response(&mut stream) {
                Ok(response) => Ok(response),
                Err(_) => Err(handoff_error(format!(
                    "cannot write handoff request: {write_error}"
                ))),
            };
        }
        read_handoff_response(&mut stream)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_pending_storage_on_a_different_filesystem() {
        let staging_root = fs::canonicalize(std::env::temp_dir()).unwrap();
        let pending_dir = if cfg!(target_os = "linux") {
            Path::new("/proc")
        } else {
            Path::new("/dev")
        };
        let Ok(pending_meta) = fs::symlink_metadata(pending_dir) else {
            return;
        };
        let staging_meta = fs::symlink_metadata(&staging_root).unwrap();
        if staging_meta.dev() == pending_meta.dev() {
            return;
        }
        let error = validate_pending_same_device(&staging_root, pending_dir).unwrap_err();
        assert_eq!(error.stage(), PublisherStage::Pending, "{error}");
        assert!(
            error.reason().contains("same filesystem") || error.reason().contains("device"),
            "{error}"
        );
    }
}
