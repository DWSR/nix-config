//! Publishing sender flow for task 4.1.
//!
//! The sender signs one exact release envelope, persists it without replacing
//! an existing file, pushes the three artifact files through rsync over the
//! guarded Tailscale connect helper, and then fetches the exact
//! `accepted/<version>.der` receipt over the same guarded stream on a bounded
//! wait. A matching receipt is the only success signal; rsync exit zero alone
//! is never acceptance. `status` retries receipt confirmation for an existing
//! exact envelope without uploading or re-signing.
//!
//! Host wiring (task 4.2) must expose the write-only `images` module with
//! `--early-input` envelope handling and the read-only `accepted` module that
//! serves `accepted/<version>.der`, both using the same rsync service
//! credential. The rsync credential file is passed only by path; its contents
//! are never read or printed, and parent rsync connection/proxy/password
//! environment variables are cleared before invoking rsync.

use std::ffi::OsString;
use std::fmt;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::release::{
    ArtifactKind, MAX_ENVELOPE_BYTES, ReleaseManifest, Sha256Digest, envelope_sha256,
    read_envelope_file, sign_envelope, validate_version, verify_envelope,
};
use crate::transport::{SenderEndpoint, SenderPurpose, SenderTransport};

pub const UPLOAD_MODULE: &str = "images";
pub const RECEIPT_MODULE: &str = "accepted";
pub const DEFAULT_RECEIPT_WAIT: Duration = Duration::from_secs(30 * 60);
pub const MAX_RECEIPT_WAIT: Duration = Duration::from_secs(60 * 60);
const INITIAL_RECEIPT_POLL: Duration = Duration::from_millis(100);
const MAX_RECEIPT_POLL: Duration = Duration::from_secs(2);
const MAX_USER_BYTES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SenderStage {
    Config,
    Signing,
    Envelope,
    Verification,
    Upload,
    Receipt,
}

impl SenderStage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Config => "config",
            Self::Signing => "signing",
            Self::Envelope => "envelope",
            Self::Verification => "verification",
            Self::Upload => "upload",
            Self::Receipt => "receipt",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SenderError {
    stage: SenderStage,
    version: Option<String>,
    reason: String,
    unconfirmed: bool,
}

impl SenderError {
    fn new(stage: SenderStage, reason: impl Into<String>) -> Self {
        Self {
            stage,
            version: None,
            reason: reason.into(),
            unconfirmed: false,
        }
    }

    fn with_version(mut self, version: &str) -> Self {
        self.version = Some(version.to_owned());
        self
    }

    fn unconfirmed(version: &str, reason: impl Into<String>) -> Self {
        Self {
            stage: SenderStage::Receipt,
            version: Some(version.to_owned()),
            reason: reason.into(),
            unconfirmed: true,
        }
    }

    pub fn config(reason: impl Into<String>) -> Self {
        Self::new(SenderStage::Config, reason)
    }

    pub fn stage(&self) -> SenderStage {
        self.stage
    }

    pub fn is_unconfirmed(&self) -> bool {
        self.unconfirmed
    }
}

impl fmt::Display for SenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let version = self.version.as_deref().unwrap_or("unknown");
        if self.unconfirmed {
            write!(
                f,
                "unconfirmed: stage={} version={version} reason={}; use 'status --envelope <file>' for a status-only retry",
                self.stage.as_str(),
                self.reason
            )
        } else {
            write!(
                f,
                "failed: stage={} version={version} reason={}",
                self.stage.as_str(),
                self.reason
            )
        }
    }
}

impl std::error::Error for SenderError {}

/// Validated sender endpoint, tool paths, service credential path, and bounded
/// receipt wait. Fixed module names are not configurable.
#[derive(Debug, Clone)]
pub struct SenderConfig {
    endpoint: SenderEndpoint,
    tailscale_program: String,
    rsync_program: PathBuf,
    connect_program: PathBuf,
    rsync_user: String,
    password_file: PathBuf,
    receipt_wait: Duration,
}

impl SenderConfig {
    pub fn new(
        endpoint: SenderEndpoint,
        tailscale_program: String,
        rsync_program: PathBuf,
        connect_program: PathBuf,
        rsync_user: String,
        password_file: PathBuf,
        receipt_wait: Duration,
    ) -> Result<Self, SenderError> {
        SenderTransport::new(endpoint.clone(), tailscale_program.clone())
            .map_err(|error| SenderError::new(SenderStage::Config, error.to_string()))?;
        validate_program(&rsync_program, "rsync program")?;
        validate_program(&connect_program, "connect program")?;
        validate_rsync_user(&rsync_user)?;
        let metadata = fs::metadata(&password_file).map_err(|error| {
            SenderError::new(
                SenderStage::Config,
                format!(
                    "rsync password file is missing or unreadable: {} ({error})",
                    password_file.display()
                ),
            )
        })?;
        if !metadata.is_file() {
            return Err(SenderError::new(
                SenderStage::Config,
                format!(
                    "rsync password file is not a regular file: {}",
                    password_file.display()
                ),
            ));
        }
        if receipt_wait.is_zero() || receipt_wait > MAX_RECEIPT_WAIT {
            return Err(SenderError::new(
                SenderStage::Config,
                format!(
                    "receipt wait must be between 1 and {} seconds",
                    MAX_RECEIPT_WAIT.as_secs()
                ),
            ));
        }
        Ok(Self {
            endpoint,
            tailscale_program,
            rsync_program,
            connect_program,
            rsync_user,
            password_file,
            receipt_wait,
        })
    }

    fn upload_remote_spec(&self) -> String {
        format!(
            "{}@{}::{}/",
            self.rsync_user,
            self.endpoint.peer_ipv4(),
            UPLOAD_MODULE
        )
    }

    fn receipt_remote_spec(&self, version: &str) -> Result<String, SenderError> {
        validate_version(version)
            .map_err(|error| SenderError::new(SenderStage::Config, error.to_string()))?;
        Ok(format!(
            "{}@{}::{}/{}.der",
            self.rsync_user,
            self.endpoint.peer_ipv4(),
            RECEIPT_MODULE,
            version
        ))
    }

    fn connect_program_for(&self, purpose: SenderPurpose) -> Result<String, SenderError> {
        let connect_program = self.connect_program.to_str().ok_or_else(|| {
            SenderError::new(
                SenderStage::Config,
                "connect program path must be valid UTF-8",
            )
        })?;
        let port = self.endpoint.port().to_string();
        let peer_ipv4 = self.endpoint.peer_ipv4().to_string();
        let purpose = match purpose {
            SenderPurpose::Upload => "upload",
            SenderPurpose::Receipt => "receipt",
        };
        let tokens = [
            connect_program,
            "connect",
            "--tailscale",
            &self.tailscale_program,
            "--peer-id",
            self.endpoint.peer_id(),
            "--peer-ipv4",
            &peer_ipv4,
            "--port",
            &port,
            "--purpose",
            purpose,
        ];
        let mut parts = Vec::with_capacity(tokens.len());
        for token in tokens {
            parts.push(shell_quote(token)?);
        }
        Ok(parts.join(" "))
    }
}

fn validate_program(path: &Path, label: &str) -> Result<(), SenderError> {
    let Some(text) = path.to_str() else {
        return Err(SenderError::new(
            SenderStage::Config,
            format!("{label} path must be valid UTF-8"),
        ));
    };
    if text.is_empty()
        || text
            .bytes()
            .any(|byte| byte == 0 || byte == b'\n' || byte == b'\r')
    {
        return Err(SenderError::new(
            SenderStage::Config,
            format!("{label} must be one non-empty path without control characters"),
        ));
    }
    Ok(())
}

fn validate_rsync_user(user: &str) -> Result<(), SenderError> {
    let bytes = user.as_bytes();
    let first_ok = bytes
        .first()
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_');
    if user.is_empty()
        || user.len() > MAX_USER_BYTES
        || !first_ok
        || !bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
    {
        return Err(SenderError::new(
            SenderStage::Config,
            "rsync user must be one safe token ([A-Za-z0-9_.-], starting alphanumeric or _)",
        ));
    }
    Ok(())
}

/// Shell-quotes one token for rsync's `RSYNC_CONNECT_PROG`, which rsync runs
/// through a shell. All tokens are single-quoted so caller-supplied paths and
/// validated identifiers cannot introduce shell syntax or extra arguments.
fn shell_quote(token: &str) -> Result<String, SenderError> {
    if token.is_empty() {
        return Err(SenderError::new(
            SenderStage::Config,
            "connect program argument must not be empty",
        ));
    }
    if token
        .bytes()
        .any(|byte| byte == 0 || byte == b'\n' || byte == b'\r')
    {
        return Err(SenderError::new(
            SenderStage::Config,
            "connect program argument must not contain control characters",
        ));
    }
    Ok(format!("'{}'", token.replace('\'', "'\\''")))
}

#[derive(Debug)]
pub struct PublishRequest {
    pub target: String,
    pub version: String,
    pub root: PathBuf,
    pub verity: PathBuf,
    pub uki: PathBuf,
    pub signer_cert: PathBuf,
    pub signer_key: PathBuf,
    pub pinned_cert: PathBuf,
    pub envelope_out: PathBuf,
    pub config: SenderConfig,
}

#[derive(Debug)]
pub struct StatusRequest {
    pub target: String,
    pub version: String,
    pub envelope: PathBuf,
    pub pinned_cert: PathBuf,
    pub config: SenderConfig,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Acceptance {
    version: String,
    envelope_sha256: Sha256Digest,
}

impl Acceptance {
    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn envelope_sha256(&self) -> Sha256Digest {
        self.envelope_sha256
    }
}

pub fn publish(request: PublishRequest) -> Result<Acceptance, SenderError> {
    let PublishRequest {
        target,
        version,
        root,
        verity,
        uki,
        signer_cert,
        signer_key,
        pinned_cert,
        envelope_out,
        config,
    } = request;

    let artifact_paths = [root.as_path(), verity.as_path(), uki.as_path()];
    for (path, kind) in artifact_paths.iter().zip(ArtifactKind::ALL) {
        validate_artifact_regular(path, kind, SenderStage::Signing)?;
    }
    require_regular_file(&signer_cert, "signing certificate", SenderStage::Signing)?;
    require_regular_file(&signer_key, "signing key", SenderStage::Signing)?;
    require_regular_file(
        &pinned_cert,
        "pinned certificate",
        SenderStage::Verification,
    )?;

    let manifest = ReleaseManifest::from_artifact_files(&target, &version, &root, &verity, &uki)
        .map_err(|error| SenderError::new(SenderStage::Signing, error.to_string()))?;
    validate_artifact_snapshot(&manifest, artifact_paths, SenderStage::Signing)?;

    let envelope = sign_envelope(&manifest, &signer_cert, &signer_key)
        .map_err(|error| SenderError::new(SenderStage::Signing, error.to_string()))?;
    let verified = verify_envelope(&envelope, &pinned_cert, &target).map_err(|error| {
        SenderError::new(SenderStage::Verification, error.to_string()).with_version(&version)
    })?;
    if verified.manifest() != &manifest {
        return Err(SenderError::new(
            SenderStage::Verification,
            "signed envelope does not match the built release manifest",
        )
        .with_version(&version));
    }
    let digest = envelope_sha256(&envelope);
    if verified.envelope_sha256() != digest {
        return Err(SenderError::new(
            SenderStage::Verification,
            "verified envelope digest does not match the signed envelope",
        )
        .with_version(&version));
    }

    persist_envelope(&envelope_out, &envelope, &version)?;
    validate_artifact_snapshot(&manifest, artifact_paths, SenderStage::Upload)
        .map_err(|error| error.with_version(manifest.version()))?;
    upload_artifacts(&config, &envelope_out, artifact_paths, &manifest)
        .map_err(|error| error.with_version(manifest.version()))?;
    let confirmed = fetch_matching_receipt(&config, manifest.version(), &envelope)?;
    if confirmed != digest {
        return Err(SenderError::unconfirmed(
            manifest.version(),
            "confirmed receipt digest does not match the signed envelope",
        ));
    }
    Ok(Acceptance {
        version: manifest.version().to_owned(),
        envelope_sha256: digest,
    })
}

pub fn status(request: StatusRequest) -> Result<Acceptance, SenderError> {
    let StatusRequest {
        target,
        version,
        envelope: envelope_path,
        pinned_cert,
        config,
    } = request;

    validate_version(&version)
        .map_err(|error| SenderError::new(SenderStage::Verification, error.to_string()))?;
    require_regular_file(
        &pinned_cert,
        "pinned certificate",
        SenderStage::Verification,
    )?;
    validate_envelope_regular(&envelope_path)?;
    let envelope = read_envelope_file(&envelope_path)
        .map_err(|error| SenderError::new(SenderStage::Verification, error.to_string()))?;
    let verified = verify_envelope(&envelope, &pinned_cert, &target)
        .map_err(|error| SenderError::new(SenderStage::Verification, error.to_string()))?;
    if verified.manifest().version() != version {
        return Err(SenderError::new(
            SenderStage::Verification,
            format!(
                "envelope version {} does not match expected version {version}",
                verified.manifest().version()
            ),
        )
        .with_version(verified.manifest().version()));
    }
    let digest = verified.envelope_sha256();
    let confirmed = fetch_matching_receipt(&config, &version, &envelope)
        .map_err(|error| error.with_version(&version))?;
    if confirmed != digest {
        return Err(SenderError::unconfirmed(
            &version,
            "confirmed receipt digest does not match the signed envelope",
        ));
    }
    Ok(Acceptance {
        version,
        envelope_sha256: digest,
    })
}

fn validate_artifact_regular(
    path: &Path,
    kind: ArtifactKind,
    stage: SenderStage,
) -> Result<(), SenderError> {
    if path.as_os_str().as_bytes().starts_with(b"-") {
        return Err(SenderError::new(
            stage,
            format!(
                "{} artifact path must not start with '-': {}",
                kind.as_str(),
                path.display()
            ),
        ));
    }
    let metadata = fs::symlink_metadata(path).map_err(|error| {
        SenderError::new(
            stage,
            format!(
                "{} artifact is missing or inaccessible: {} ({error})",
                kind.as_str(),
                path.display()
            ),
        )
    })?;
    if !metadata.file_type().is_file() {
        return Err(SenderError::new(
            stage,
            format!(
                "{} artifact is not a regular file: {}",
                kind.as_str(),
                path.display()
            ),
        ));
    }
    Ok(())
}

fn validate_artifact_snapshot(
    manifest: &ReleaseManifest,
    paths: [&Path; 3],
    stage: SenderStage,
) -> Result<(), SenderError> {
    for (artifact, path) in manifest.artifacts().iter().zip(paths) {
        validate_artifact_regular(path, artifact.kind(), stage)?;
        let metadata = fs::symlink_metadata(path).map_err(|error| {
            SenderError::new(
                stage,
                format!(
                    "{} artifact is missing or inaccessible: {} ({error})",
                    artifact.kind().as_str(),
                    path.display()
                ),
            )
        })?;
        if metadata.len() != artifact.length() {
            return Err(SenderError::new(
                stage,
                format!(
                    "{} artifact changed after signing: {} has {} bytes, signed {}",
                    artifact.kind().as_str(),
                    path.display(),
                    metadata.len(),
                    artifact.length()
                ),
            ));
        }
    }
    Ok(())
}

fn require_regular_file(path: &Path, label: &str, stage: SenderStage) -> Result<(), SenderError> {
    let metadata = fs::metadata(path).map_err(|error| {
        SenderError::new(
            stage,
            format!(
                "{label} is missing or unreadable: {} ({error})",
                path.display()
            ),
        )
    })?;
    if !metadata.is_file() {
        return Err(SenderError::new(
            stage,
            format!("{label} is not a regular file: {}", path.display()),
        ));
    }
    Ok(())
}

fn validate_envelope_regular(path: &Path) -> Result<(), SenderError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| {
        SenderError::new(
            SenderStage::Verification,
            format!(
                "envelope file is missing or inaccessible: {} ({error})",
                path.display()
            ),
        )
    })?;
    if !metadata.file_type().is_file() {
        return Err(SenderError::new(
            SenderStage::Verification,
            format!("envelope is not a regular file: {}", path.display()),
        ));
    }
    Ok(())
}

fn persist_envelope(path: &Path, envelope: &[u8], version: &str) -> Result<(), SenderError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| {
            let reason = if error.kind() == std::io::ErrorKind::AlreadyExists {
                format!(
                    "envelope path already exists; refusing to overwrite: {}",
                    path.display()
                )
            } else {
                format!("cannot create envelope {}: {error}", path.display())
            };
            SenderError::new(SenderStage::Envelope, reason).with_version(version)
        })?;
    if let Err(error) = file.write_all(envelope).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(SenderError::new(
            SenderStage::Envelope,
            format!("cannot persist envelope {}: {error}", path.display()),
        )
        .with_version(version));
    }
    Ok(())
}

fn upload_artifacts(
    config: &SenderConfig,
    envelope_path: &Path,
    artifacts: [&Path; 3],
    manifest: &ReleaseManifest,
) -> Result<(), SenderError> {
    let connect_program = config.connect_program_for(SenderPurpose::Upload)?;
    let mut args = Vec::with_capacity(6);
    let mut early_input = OsString::from("--early-input=");
    early_input.push(envelope_path.as_os_str());
    args.push(early_input);
    let mut password_file = OsString::from("--password-file=");
    password_file.push(config.password_file.as_os_str());
    args.push(password_file);
    for path in artifacts {
        args.push(path.as_os_str().to_owned());
    }
    args.push(OsString::from(config.upload_remote_spec()));

    let status = run_rsync(config, &args, &connect_program).map_err(|error| {
        SenderError::new(
            SenderStage::Upload,
            format!("cannot start rsync upload: {error}"),
        )
        .with_version(manifest.version())
    })?;
    if !status.success() {
        let reason = match status.code() {
            Some(code) => format!(
                "rsync upload failed: exit status {code} ({})",
                rsync_status_description(code)
            ),
            None => "rsync upload was terminated by a signal".to_owned(),
        };
        return Err(SenderError::new(SenderStage::Upload, reason).with_version(manifest.version()));
    }
    Ok(())
}

fn fetch_matching_receipt(
    config: &SenderConfig,
    version: &str,
    envelope: &[u8],
) -> Result<Sha256Digest, SenderError> {
    let remote_spec = config
        .receipt_remote_spec(version)
        .map_err(|error| error.with_version(version))?;
    let connect_program = config
        .connect_program_for(SenderPurpose::Receipt)
        .map_err(|error| error.with_version(version))?;
    let temp = PrivateTempDir::create().map_err(|error| error.with_version(version))?;
    let destination = temp.path().join(format!("{version}.der"));
    let deadline = Instant::now() + config.receipt_wait;
    let mut poll = INITIAL_RECEIPT_POLL;
    let mut last_reason: String;

    loop {
        remove_path(&destination).map_err(|error| {
            SenderError::unconfirmed(
                version,
                format!("cannot prepare private receipt destination: {error}"),
            )
        })?;
        match fetch_receipt_once(
            config,
            &remote_spec,
            &connect_program,
            &destination,
            envelope,
        ) {
            FetchOutcome::Exact => return Ok(envelope_sha256(envelope)),
            FetchOutcome::Retry(reason) => last_reason = reason,
            FetchOutcome::Fatal(reason) => return Err(SenderError::unconfirmed(version, reason)),
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(SenderError::unconfirmed(
                version,
                format!(
                    "matching receipt not confirmed within {} seconds: {last_reason}",
                    config.receipt_wait.as_secs()
                ),
            ));
        }
        let sleep = poll.min(deadline.saturating_duration_since(now));
        if !sleep.is_zero() {
            thread::sleep(sleep);
        }
        poll = (poll * 2).min(MAX_RECEIPT_POLL);
    }
}

enum FetchOutcome {
    Exact,
    Retry(String),
    Fatal(String),
}

fn fetch_receipt_once(
    config: &SenderConfig,
    remote_spec: &str,
    connect_program: &str,
    destination: &Path,
    envelope: &[u8],
) -> FetchOutcome {
    let mut args = Vec::with_capacity(3);
    let mut password_file = OsString::from("--password-file=");
    password_file.push(config.password_file.as_os_str());
    args.push(password_file);
    args.push(OsString::from(remote_spec));
    args.push(destination.as_os_str().to_owned());

    let status = match run_rsync(config, &args, connect_program) {
        Ok(status) => status,
        Err(error) => {
            return FetchOutcome::Fatal(format!("cannot start rsync receipt fetch: {error}"));
        }
    };
    let Some(code) = status.code() else {
        return FetchOutcome::Fatal("rsync receipt fetch was terminated by a signal".to_owned());
    };
    match code {
        0 => {}
        23 | 24 => {
            return FetchOutcome::Retry(format!(
                "receipt not yet available (rsync exit status {code})"
            ));
        }
        _ => {
            return FetchOutcome::Fatal(format!(
                "rsync receipt fetch failed: exit status {code} ({})",
                rsync_status_description(code)
            ));
        }
    }

    let metadata = match fs::symlink_metadata(destination) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return FetchOutcome::Retry("receipt file is missing after rsync success".to_owned());
        }
        Err(error) => {
            return FetchOutcome::Fatal(format!("cannot inspect fetched receipt: {error}"));
        }
    };
    if !metadata.file_type().is_file() {
        return FetchOutcome::Retry("fetched receipt is not a regular file".to_owned());
    }
    if metadata.len() > MAX_ENVELOPE_BYTES as u64 {
        return FetchOutcome::Retry(format!(
            "fetched receipt is {} bytes, exceeding the {} byte envelope limit",
            metadata.len(),
            MAX_ENVELOPE_BYTES
        ));
    }
    if metadata.len() != envelope.len() as u64 {
        return FetchOutcome::Retry(
            "fetched receipt length does not match the signed envelope".to_owned(),
        );
    }
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(destination)
    {
        Ok(file) => file,
        Err(error) => {
            return FetchOutcome::Retry(format!("cannot open fetched receipt: {error}"));
        }
    };
    let mut bytes = Vec::with_capacity(envelope.len());
    let mut limited = file.take(MAX_ENVELOPE_BYTES as u64 + 1);
    if let Err(error) = limited.read_to_end(&mut bytes) {
        return FetchOutcome::Retry(format!("cannot read fetched receipt: {error}"));
    }
    if bytes.len() > MAX_ENVELOPE_BYTES || bytes != envelope {
        return FetchOutcome::Retry(
            "fetched receipt bytes do not match the signed envelope".to_owned(),
        );
    }
    FetchOutcome::Exact
}

fn run_rsync(
    config: &SenderConfig,
    args: &[OsString],
    connect_program: &str,
) -> std::io::Result<std::process::ExitStatus> {
    Command::new(&config.rsync_program)
        .args(args)
        .env_remove("RSYNC_PROXY")
        .env_remove("RSYNC_RSH")
        .env_remove("RSYNC_SHELL")
        .env_remove("RSYNC_PASSWORD")
        .env_remove("RSYNC_TEMP_DIR")
        .env_remove("RSYNC_PARTIAL_DIR")
        .env("RSYNC_CONNECT_PROG", connect_program)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
}

fn rsync_status_description(code: i32) -> &'static str {
    match code {
        1 => "syntax or usage error",
        2 => "protocol incompatibility",
        3 => "errors selecting input/output files",
        4 => "requested action not supported",
        5 => "error starting client-server protocol or authentication failure",
        6 => "daemon unable to append to log",
        10 => "error in socket I/O",
        11 => "error in file I/O",
        12 => "error in rsync protocol data stream",
        13 => "errors with program diagnostics",
        14 => "error in IPC code",
        20 => "received SIGUSR1 or SIGINT",
        21 => "error returned by waitpid",
        22 => "error allocating core memory",
        23 => "partial transfer due to error",
        24 => "partial transfer due to vanished source files",
        25 => "the --max-delete limit stopped deletions",
        30 => "timeout in data send/receive",
        35 => "timeout waiting for daemon connection",
        _ => "rsync failure",
    }
}

fn remove_path(path: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_dir() {
                fs::remove_dir_all(path)
            } else {
                fs::remove_file(path)
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

struct PrivateTempDir {
    path: PathBuf,
}

impl PrivateTempDir {
    fn create() -> Result<Self, SenderError> {
        let base = std::env::temp_dir();
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        for attempt in 0..128u32 {
            let path = base.join(format!(
                "sysupdate-rsync-receipt-{}-{stamp}-{attempt}",
                std::process::id()
            ));
            let mut builder = DirBuilder::new();
            builder.mode(0o700);
            match builder.create(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(SenderError::new(
                        SenderStage::Receipt,
                        format!("cannot create private receipt temp directory: {error}"),
                    ));
                }
            }
        }
        Err(SenderError::new(
            SenderStage::Receipt,
            "cannot allocate a unique private receipt temp directory",
        ))
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PrivateTempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config_with_user(user: &str) -> Result<SenderConfig, SenderError> {
        let dir =
            std::env::temp_dir().join(format!("sender-unit-{}-{}", std::process::id(), user.len()));
        let _ = fs::create_dir_all(&dir);
        let password = dir.join("password");
        let _ = fs::write(&password, "unit-secret");
        let endpoint =
            SenderEndpoint::new("nPeer456", "127.0.0.1".parse().unwrap(), 41641).unwrap();
        let result = SenderConfig::new(
            endpoint,
            "tailscale".to_owned(),
            PathBuf::from("rsync"),
            PathBuf::from("sysupdate-rsync-ingress"),
            user.to_owned(),
            password,
            DEFAULT_RECEIPT_WAIT,
        );
        let _ = fs::remove_dir_all(&dir);
        result
    }

    #[test]
    fn rsync_user_rejects_shell_and_remote_spec_metacharacters() {
        for user in ["bad;user", "user@evil", "user:module", "-o", "a b", ""] {
            assert!(config_with_user(user).is_err(), "{user:?}");
        }
        assert!(config_with_user("release_uploader-1.0").is_ok());
    }

    #[test]
    fn shell_quote_keeps_each_token_single_quoted() {
        assert_eq!(shell_quote("plain").unwrap(), "'plain'");
        assert_eq!(shell_quote("a b").unwrap(), "'a b'");
        assert_eq!(shell_quote("a'b").unwrap(), "'a'\\''b'");
        assert!(shell_quote("a\nb").is_err());
    }
}
