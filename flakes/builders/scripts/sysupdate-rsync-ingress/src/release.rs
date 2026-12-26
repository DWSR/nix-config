use std::fmt;
use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};

use sha2::{Digest, Sha256};

/// Largest CMS DER envelope accepted or produced by the release contract.
pub const MAX_ENVELOPE_BYTES: usize = 5000;
/// Bound on the canonical manifest text inside an envelope.
pub const MAX_MANIFEST_BYTES: usize = 1024;

const TARGET_MAX_BYTES: usize = 64;
const VERSION_MAX_BYTES: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReleaseError {
    Io(String),
    InvalidTarget(String),
    InvalidVersion(String),
    InvalidDigest(String),
    InvalidArtifactName(String),
    InvalidManifest(String),
    InvalidLength(String),
    ZeroLength(ArtifactKind),
    LengthOverflow,
    DuplicateArtifactKind(ArtifactKind),
    ManifestTooLarge(usize),
    EnvelopeTooLarge(usize),
    UnsupportedFormat(String),
    InvalidSignature(String),
    TargetMismatch { expected: String, actual: String },
    Crypto(String),
}

impl fmt::Display for ReleaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
            Self::InvalidTarget(msg) => write!(f, "invalid target: {msg}"),
            Self::InvalidVersion(msg) => write!(f, "invalid version: {msg}"),
            Self::InvalidDigest(msg) => write!(f, "invalid SHA-256 digest: {msg}"),
            Self::InvalidArtifactName(msg) => write!(f, "invalid artifact name: {msg}"),
            Self::InvalidManifest(msg) => write!(f, "invalid release manifest: {msg}"),
            Self::InvalidLength(msg) => write!(f, "invalid artifact length: {msg}"),
            Self::ZeroLength(kind) => {
                write!(f, "artifact length must not be zero: {}", kind.as_str())
            }
            Self::LengthOverflow => write!(f, "artifact length sum overflows u64"),
            Self::DuplicateArtifactKind(kind) => {
                write!(f, "duplicate artifact kind: {}", kind.as_str())
            }
            Self::ManifestTooLarge(size) => write!(
                f,
                "release manifest is {size} bytes, limit is {MAX_MANIFEST_BYTES}"
            ),
            Self::EnvelopeTooLarge(size) => write!(
                f,
                "release envelope is {size} bytes, limit is {MAX_ENVELOPE_BYTES}"
            ),
            Self::UnsupportedFormat(format) => {
                write!(f, "unsupported release manifest format: {format}")
            }
            Self::InvalidSignature(msg) => {
                write!(f, "release envelope signature rejected: {msg}")
            }
            Self::TargetMismatch { expected, actual } => {
                write!(
                    f,
                    "release target mismatch: expected {expected}, got {actual}"
                )
            }
            Self::Crypto(msg) => write!(f, "OpenSSL CMS failure: {msg}"),
        }
    }
}

impl std::error::Error for ReleaseError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactKind {
    Root,
    Verity,
    Uki,
}

impl ArtifactKind {
    pub const ALL: [ArtifactKind; 3] = [Self::Root, Self::Verity, Self::Uki];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Root => "root",
            Self::Verity => "verity",
            Self::Uki => "uki",
        }
    }

    fn suffix(self) -> &'static str {
        match self {
            Self::Root => ".root.zst",
            Self::Verity => ".verity.zst",
            Self::Uki => ".efi.zst",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sha256Digest([u8; 32]);

impl Sha256Digest {
    pub(crate) fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub(crate) fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn parse_hex(hex: &str) -> Result<Self, ReleaseError> {
        let bytes = hex.as_bytes();
        if bytes.len() != 64 {
            return Err(ReleaseError::InvalidDigest(format!(
                "expected 64 lowercase hex characters, got {}",
                bytes.len()
            )));
        }
        let mut digest = [0u8; 32];
        for (index, pair) in bytes.chunks_exact(2).enumerate() {
            let high = lowercase_hex_value(pair[0]).ok_or_else(|| {
                ReleaseError::InvalidDigest("digest must be lowercase hex".to_owned())
            })?;
            let low = lowercase_hex_value(pair[1]).ok_or_else(|| {
                ReleaseError::InvalidDigest("digest must be lowercase hex".to_owned())
            })?;
            digest[index] = (high << 4) | low;
        }
        Ok(Self(digest))
    }

    pub fn to_hex(&self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::with_capacity(64);
        for byte in self.0 {
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0f) as usize] as char);
        }
        out
    }
}

impl fmt::Display for Sha256Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

fn lowercase_hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artifact {
    kind: ArtifactKind,
    basename: String,
    length: u64,
    sha256: Sha256Digest,
}

impl Artifact {
    pub fn kind(&self) -> ArtifactKind {
        self.kind
    }

    pub fn basename(&self) -> &str {
        &self.basename
    }

    pub fn length(&self) -> u64 {
        self.length
    }

    pub fn sha256(&self) -> Sha256Digest {
        self.sha256
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseManifest {
    target: String,
    version: String,
    artifacts: [Artifact; 3],
    total_compressed_bytes: u64,
}

impl ReleaseManifest {
    /// Builds the manifest from the actual artifact bytes on disk.
    pub fn from_artifact_files(
        target: &str,
        version: &str,
        root: &Path,
        verity: &Path,
        uki: &Path,
    ) -> Result<Self, ReleaseError> {
        validate_target(target)?;
        validate_version(version)?;
        let artifacts = [
            artifact_from_file(ArtifactKind::Root, version, root)?,
            artifact_from_file(ArtifactKind::Verity, version, verity)?,
            artifact_from_file(ArtifactKind::Uki, version, uki)?,
        ];
        Self::from_parts(target, version, artifacts)
    }

    fn from_parts(
        target: &str,
        version: &str,
        artifacts: [Artifact; 3],
    ) -> Result<Self, ReleaseError> {
        validate_target(target)?;
        validate_version(version)?;
        for (index, kind) in ArtifactKind::ALL.into_iter().enumerate() {
            let artifact = &artifacts[index];
            if artifact.kind != kind {
                return Err(ReleaseError::InvalidManifest(format!(
                    "artifact row {} must be {}",
                    index + 1,
                    kind.as_str()
                )));
            }
            validate_basename(kind, version, &artifact.basename)?;
            if artifact.length == 0 {
                return Err(ReleaseError::ZeroLength(kind));
            }
        }
        let total_compressed_bytes = checked_total(&artifacts)?;
        Ok(Self {
            target: target.to_owned(),
            version: version.to_owned(),
            artifacts,
            total_compressed_bytes,
        })
    }

    pub fn parse(wire: &str) -> Result<Self, ReleaseError> {
        if wire.len() > MAX_MANIFEST_BYTES {
            return Err(ReleaseError::ManifestTooLarge(wire.len()));
        }
        if wire.contains('\r') {
            return Err(ReleaseError::InvalidManifest(
                "carriage return not allowed".to_owned(),
            ));
        }
        let mut lines = wire.split('\n');
        let format_line = lines
            .next()
            .ok_or_else(|| ReleaseError::InvalidManifest("empty manifest".to_owned()))?;
        let target_line = lines
            .next()
            .ok_or_else(|| ReleaseError::InvalidManifest("missing target line".to_owned()))?;
        let version_line = lines
            .next()
            .ok_or_else(|| ReleaseError::InvalidManifest("missing version line".to_owned()))?;
        let root_line = lines
            .next()
            .ok_or_else(|| ReleaseError::InvalidManifest("missing root row".to_owned()))?;
        let verity_line = lines
            .next()
            .ok_or_else(|| ReleaseError::InvalidManifest("missing verity row".to_owned()))?;
        let uki_line = lines
            .next()
            .ok_or_else(|| ReleaseError::InvalidManifest("missing uki row".to_owned()))?;
        if lines.next() != Some("") || lines.next().is_some() {
            return Err(ReleaseError::InvalidManifest(
                "manifest must contain exactly six newline-terminated lines".to_owned(),
            ));
        }
        if format_line != "format 1" {
            let reported = format_line
                .strip_prefix("format ")
                .filter(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
                .unwrap_or(format_line);
            return Err(ReleaseError::UnsupportedFormat(reported.to_owned()));
        }
        let target = target_line
            .strip_prefix("target ")
            .ok_or_else(|| ReleaseError::InvalidTarget("missing target field".to_owned()))?;
        let version = version_line
            .strip_prefix("version ")
            .ok_or_else(|| ReleaseError::InvalidVersion("missing version field".to_owned()))?;
        validate_target(target)?;
        validate_version(version)?;

        let mut seen = Vec::with_capacity(3);
        let mut artifacts = Vec::with_capacity(3);
        for (kind, line) in ArtifactKind::ALL
            .into_iter()
            .zip([root_line, verity_line, uki_line])
        {
            let artifact = parse_artifact_row(kind, version, line, &seen)?;
            seen.push(artifact.kind);
            artifacts.push(artifact);
        }
        let artifacts: [Artifact; 3] = artifacts.try_into().map_err(|_| {
            ReleaseError::InvalidManifest("expected exactly three artifact rows".to_owned())
        })?;
        let manifest = Self::from_parts(target, version, artifacts)?;
        if manifest.to_wire() != wire {
            return Err(ReleaseError::InvalidManifest(
                "manifest is not in canonical form".to_owned(),
            ));
        }
        Ok(manifest)
    }

    pub fn to_wire(&self) -> String {
        let mut wire = format!(
            "format 1\ntarget {}\nversion {}\n",
            self.target, self.version
        );
        for artifact in &self.artifacts {
            wire.push_str(&format!(
                "{} {} {}\n",
                artifact.length,
                artifact.sha256.to_hex(),
                artifact.basename
            ));
        }
        wire
    }

    pub fn target(&self) -> &str {
        &self.target
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn artifacts(&self) -> &[Artifact; 3] {
        &self.artifacts
    }

    pub fn total_compressed_bytes(&self) -> u64 {
        self.total_compressed_bytes
    }
}

fn parse_artifact_row(
    expected_kind: ArtifactKind,
    version: &str,
    line: &str,
    seen: &[ArtifactKind],
) -> Result<Artifact, ReleaseError> {
    let mut fields = line.split(' ');
    let length_text = fields
        .next()
        .ok_or_else(|| ReleaseError::InvalidManifest("missing artifact length".to_owned()))?;
    let digest_text = fields
        .next()
        .ok_or_else(|| ReleaseError::InvalidManifest("missing artifact digest".to_owned()))?;
    let basename = fields
        .next()
        .ok_or_else(|| ReleaseError::InvalidManifest("missing artifact basename".to_owned()))?;
    if fields.next().is_some() {
        return Err(ReleaseError::InvalidManifest(
            "artifact row has extra fields".to_owned(),
        ));
    }
    if length_text.is_empty() || digest_text.is_empty() || basename.is_empty() {
        return Err(ReleaseError::InvalidManifest(
            "artifact row has empty fields".to_owned(),
        ));
    }
    let inferred = infer_kind(basename)
        .ok_or_else(|| ReleaseError::InvalidArtifactName(basename.to_owned()))?;
    if inferred != expected_kind {
        if seen.contains(&inferred) {
            return Err(ReleaseError::DuplicateArtifactKind(inferred));
        }
        return Err(ReleaseError::InvalidManifest(format!(
            "artifact row must be {}, found {}",
            expected_kind.as_str(),
            inferred.as_str()
        )));
    }
    let length = parse_length(length_text, expected_kind)?;
    let sha256 = Sha256Digest::parse_hex(digest_text)?;
    validate_basename(expected_kind, version, basename)?;
    Ok(Artifact {
        kind: expected_kind,
        basename: basename.to_owned(),
        length,
        sha256,
    })
}

fn parse_length(text: &str, kind: ArtifactKind) -> Result<u64, ReleaseError> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(ReleaseError::InvalidLength(text.to_owned()));
    }
    if text.len() > 1 && text.starts_with('0') {
        return Err(ReleaseError::InvalidLength(format!(
            "leading zero in {text}"
        )));
    }
    let value = text
        .parse::<u64>()
        .map_err(|_| ReleaseError::InvalidLength(text.to_owned()))?;
    if value == 0 {
        return Err(ReleaseError::ZeroLength(kind));
    }
    Ok(value)
}

fn infer_kind(basename: &str) -> Option<ArtifactKind> {
    ArtifactKind::ALL
        .into_iter()
        .find(|kind| basename.ends_with(kind.suffix()))
}

fn checked_total(artifacts: &[Artifact; 3]) -> Result<u64, ReleaseError> {
    artifacts.iter().try_fold(0u64, |total, artifact| {
        total
            .checked_add(artifact.length)
            .ok_or(ReleaseError::LengthOverflow)
    })
}

fn validate_target(target: &str) -> Result<(), ReleaseError> {
    if target.is_empty() || target.len() > TARGET_MAX_BYTES {
        return Err(ReleaseError::InvalidTarget(target.to_owned()));
    }
    let bytes = target.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        return Err(ReleaseError::InvalidTarget(target.to_owned()));
    }
    if !bytes
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err(ReleaseError::InvalidTarget(target.to_owned()));
    }
    if target.ends_with('.') || target.contains("..") {
        return Err(ReleaseError::InvalidTarget(target.to_owned()));
    }
    Ok(())
}

pub(crate) fn validate_version(version: &str) -> Result<(), ReleaseError> {
    if version.is_empty() || version.len() > VERSION_MAX_BYTES {
        return Err(ReleaseError::InvalidVersion(version.to_owned()));
    }
    let bytes = version.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() || !bytes[bytes.len() - 1].is_ascii_alphanumeric() {
        return Err(ReleaseError::InvalidVersion(version.to_owned()));
    }
    if !bytes
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+'))
    {
        return Err(ReleaseError::InvalidVersion(version.to_owned()));
    }
    if version.contains("..") {
        return Err(ReleaseError::InvalidVersion(version.to_owned()));
    }
    Ok(())
}

fn validate_uuid(uuid: &str) -> Result<(), ReleaseError> {
    let bytes = uuid.as_bytes();
    if bytes.len() != 36 {
        return Err(ReleaseError::InvalidArtifactName(format!(
            "UUID must be 36 characters: {uuid:?}"
        )));
    }
    for (index, byte) in bytes.iter().enumerate() {
        let valid = if matches!(index, 8 | 13 | 18 | 23) {
            *byte == b'-'
        } else {
            matches!(*byte, b'0'..=b'9' | b'a'..=b'f')
        };
        if !valid {
            return Err(ReleaseError::InvalidArtifactName(format!(
                "invalid UUID {uuid:?}"
            )));
        }
    }
    Ok(())
}

fn validate_basename(
    kind: ArtifactKind,
    version: &str,
    basename: &str,
) -> Result<(), ReleaseError> {
    if basename.is_empty() || basename.contains(['/', '\\', '\0']) {
        return Err(ReleaseError::InvalidArtifactName(format!(
            "artifact basename must be one safe path component: {basename:?}"
        )));
    }
    match kind {
        ArtifactKind::Root | ArtifactKind::Verity => {
            let suffix = kind.suffix();
            let inner = basename
                .strip_prefix("nixos_")
                .and_then(|rest| rest.strip_suffix(suffix))
                .ok_or_else(|| ReleaseError::InvalidArtifactName(basename.to_owned()))?;
            let (base_version, uuid) = inner
                .split_once('_')
                .ok_or_else(|| ReleaseError::InvalidArtifactName(basename.to_owned()))?;
            if base_version != version {
                return Err(ReleaseError::InvalidArtifactName(format!(
                    "basename version {base_version:?} does not match manifest version {version:?}"
                )));
            }
            validate_uuid(uuid)?;
            let expected = format!("nixos_{version}_{uuid}{suffix}");
            if basename != expected {
                return Err(ReleaseError::InvalidArtifactName(basename.to_owned()));
            }
        }
        ArtifactKind::Uki => {
            let expected = format!("nixos_{version}.efi.zst");
            if basename != expected {
                return Err(ReleaseError::InvalidArtifactName(format!(
                    "expected UKI basename {expected}, got {basename}"
                )));
            }
        }
    }
    Ok(())
}

fn artifact_from_file(
    kind: ArtifactKind,
    version: &str,
    path: &Path,
) -> Result<Artifact, ReleaseError> {
    let basename = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            ReleaseError::InvalidArtifactName(format!(
                "artifact path has no UTF-8 file name: {}",
                path.display()
            ))
        })?;
    validate_basename(kind, version, basename)?;
    let file = File::open(path)
        .map_err(|e| ReleaseError::Io(format!("cannot open {}: {e}", path.display())))?;
    let metadata = file
        .metadata()
        .map_err(|e| ReleaseError::Io(format!("cannot stat {}: {e}", path.display())))?;
    if !metadata.is_file() {
        return Err(ReleaseError::Io(format!(
            "artifact is not a regular file: {}",
            path.display()
        )));
    }
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut length = 0u64;
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|e| ReleaseError::Io(format!("cannot read {}: {e}", path.display())))?;
        if read == 0 {
            break;
        }
        length = length
            .checked_add(read as u64)
            .ok_or(ReleaseError::LengthOverflow)?;
        hasher.update(&buffer[..read]);
    }
    if length == 0 {
        return Err(ReleaseError::ZeroLength(kind));
    }
    let mut digest = [0u8; 32];
    digest.copy_from_slice(&hasher.finalize());
    Ok(Artifact {
        kind,
        basename: basename.to_owned(),
        length,
        sha256: Sha256Digest(digest),
    })
}

/// SHA-256 of the exact envelope bytes; this is the receipt identifier.
pub fn envelope_sha256(envelope: &[u8]) -> Sha256Digest {
    let mut digest = [0u8; 32];
    digest.copy_from_slice(&Sha256::digest(envelope));
    Sha256Digest(digest)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedRelease {
    manifest: ReleaseManifest,
    envelope_sha256: Sha256Digest,
}

impl VerifiedRelease {
    pub fn manifest(&self) -> &ReleaseManifest {
        &self.manifest
    }

    pub fn envelope_sha256(&self) -> Sha256Digest {
        self.envelope_sha256
    }
}

pub fn sign_envelope(
    manifest: &ReleaseManifest,
    signer_cert: &Path,
    signer_key: &Path,
) -> Result<Vec<u8>, ReleaseError> {
    let cert = path_str(signer_cert)?;
    let key = path_str(signer_key)?;
    let wire = manifest.to_wire();
    let output = run_openssl(
        &[
            "cms",
            "-sign",
            "-binary",
            "-nodetach",
            "-outform",
            "DER",
            "-md",
            "sha256",
            "-signer",
            cert,
            "-inkey",
            key,
            "-in",
            "-",
            "-out",
            "-",
        ],
        wire.as_bytes(),
    )?;
    if !output.status.success() {
        return Err(ReleaseError::Crypto(openssl_error(&output)));
    }
    if output.stdout.len() > MAX_ENVELOPE_BYTES {
        return Err(ReleaseError::EnvelopeTooLarge(output.stdout.len()));
    }
    if output.stdout.is_empty() {
        return Err(ReleaseError::Crypto(
            "openssl produced an empty envelope".to_owned(),
        ));
    }
    Ok(output.stdout)
}

pub fn verify_envelope(
    envelope: &[u8],
    pinned_certs: &Path,
    expected_target: &str,
) -> Result<VerifiedRelease, ReleaseError> {
    if envelope.len() > MAX_ENVELOPE_BYTES {
        return Err(ReleaseError::EnvelopeTooLarge(envelope.len()));
    }
    if envelope.is_empty() {
        return Err(ReleaseError::InvalidSignature("empty envelope".to_owned()));
    }
    validate_der_sequence(envelope)?;
    validate_target(expected_target)?;
    let pinned = path_str(pinned_certs)?;
    let output = run_openssl(
        &[
            "cms",
            "-verify",
            "-binary",
            "-inform",
            "DER",
            "-nointern",
            "-certfile",
            pinned,
            "-CAfile",
            pinned,
            "-purpose",
            "any",
            "-in",
            "-",
            "-out",
            "-",
        ],
        envelope,
    )?;
    if !output.status.success() {
        return Err(ReleaseError::InvalidSignature(openssl_error(&output)));
    }
    let wire = std::str::from_utf8(&output.stdout).map_err(|_| {
        ReleaseError::InvalidManifest("signed manifest is not valid UTF-8".to_owned())
    })?;
    let manifest = ReleaseManifest::parse(wire)?;
    if manifest.target() != expected_target {
        return Err(ReleaseError::TargetMismatch {
            expected: expected_target.to_owned(),
            actual: manifest.target().to_owned(),
        });
    }
    Ok(VerifiedRelease {
        manifest,
        envelope_sha256: envelope_sha256(envelope),
    })
}

pub fn read_envelope_file(path: &Path) -> Result<Vec<u8>, ReleaseError> {
    let file = File::open(path)
        .map_err(|e| ReleaseError::Io(format!("cannot open {}: {e}", path.display())))?;
    let metadata = file
        .metadata()
        .map_err(|e| ReleaseError::Io(format!("cannot stat {}: {e}", path.display())))?;
    if !metadata.is_file() {
        return Err(ReleaseError::Io(format!(
            "envelope is not a regular file: {}",
            path.display()
        )));
    }
    if metadata.len() > MAX_ENVELOPE_BYTES as u64 {
        return Err(ReleaseError::EnvelopeTooLarge(
            usize::try_from(metadata.len()).unwrap_or(usize::MAX),
        ));
    }
    let mut data = Vec::new();
    file.take(MAX_ENVELOPE_BYTES as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| ReleaseError::Io(format!("cannot read {}: {e}", path.display())))?;
    if data.len() > MAX_ENVELOPE_BYTES {
        return Err(ReleaseError::EnvelopeTooLarge(data.len()));
    }
    Ok(data)
}

fn validate_der_sequence(envelope: &[u8]) -> Result<(), ReleaseError> {
    if envelope.len() < 2 || envelope[0] != 0x30 {
        return Err(ReleaseError::InvalidSignature(
            "envelope is not a DER sequence".to_owned(),
        ));
    }
    let first = envelope[1];
    let (content_length, header_length) = if first & 0x80 == 0 {
        (usize::from(first), 2usize)
    } else {
        let count = usize::from(first & 0x7f);
        if count == 0 || count > std::mem::size_of::<usize>() || envelope.len() < 2 + count {
            return Err(ReleaseError::InvalidSignature(
                "invalid DER length encoding".to_owned(),
            ));
        }
        let length_bytes = &envelope[2..2 + count];
        if length_bytes[0] == 0 {
            return Err(ReleaseError::InvalidSignature(
                "non-minimal DER length encoding".to_owned(),
            ));
        }
        let mut length = 0usize;
        for byte in length_bytes {
            length = length
                .checked_mul(256)
                .and_then(|value| value.checked_add(usize::from(*byte)))
                .ok_or_else(|| {
                    ReleaseError::InvalidSignature("DER length overflows usize".to_owned())
                })?;
        }
        if length < 0x80 {
            return Err(ReleaseError::InvalidSignature(
                "non-minimal DER length encoding".to_owned(),
            ));
        }
        (length, 2 + count)
    };
    let total = header_length
        .checked_add(content_length)
        .ok_or_else(|| ReleaseError::InvalidSignature("DER envelope length overflow".to_owned()))?;
    if total != envelope.len() {
        return Err(ReleaseError::InvalidSignature(
            "DER envelope length does not match envelope bytes".to_owned(),
        ));
    }
    Ok(())
}

fn path_str(path: &Path) -> Result<&str, ReleaseError> {
    path.to_str()
        .ok_or_else(|| ReleaseError::Io(format!("path is not valid UTF-8: {}", path.display())))
}

fn run_openssl(args: &[&str], input: &[u8]) -> Result<Output, ReleaseError> {
    let mut child = Command::new("openssl")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| ReleaseError::Crypto(format!("cannot start openssl: {e}")))?;
    let write_result = {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| ReleaseError::Crypto("openssl stdin unavailable".to_owned()))?;
        stdin.write_all(input)
    };
    let output = child
        .wait_with_output()
        .map_err(|e| ReleaseError::Crypto(format!("cannot wait for openssl: {e}")))?;
    if let Err(error) = write_result {
        if output.status.success() {
            return Err(ReleaseError::Crypto(format!(
                "cannot write openssl stdin: {error}"
            )));
        }
    }
    Ok(output)
}

fn openssl_error(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let trimmed = stderr.trim();
    if trimmed.is_empty() {
        format!("openssl exited with {}", output.status)
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use sha2::{Digest, Sha256};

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
                "sysupdate-rsync-ingress-release-{label}-{}",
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

    fn write_release_files(dir: &TestDir) -> (PathBuf, PathBuf, PathBuf) {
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

    fn valid_wire() -> String {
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

    fn row(_kind: ArtifactKind, length: &str, digest: &str, basename: &str) -> String {
        format!("{length} {digest} {basename}")
    }

    fn wire_with_row(index: usize, replacement: &str) -> String {
        let mut lines: Vec<String> = valid_wire().lines().map(str::to_owned).collect();
        lines[3 + index] = replacement.to_owned();
        format!("{}\n", lines.join("\n"))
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

    fn build_manifest(dir: &TestDir) -> (ReleaseManifest, PathBuf, PathBuf, PathBuf) {
        let (root, verity, uki) = write_release_files(dir);
        let manifest =
            ReleaseManifest::from_artifact_files(TARGET, VERSION, &root, &verity, &uki).unwrap();
        (manifest, root, verity, uki)
    }

    #[test]
    fn builds_manifest_from_actual_artifact_bytes() {
        let dir = TestDir::new("actual-bytes");
        let (manifest, _, _, _) = build_manifest(&dir);
        let [root_name, verity_name, uki_name] = artifact_names();

        assert_eq!(manifest.target(), TARGET);
        assert_eq!(manifest.version(), VERSION);
        assert_eq!(manifest.to_wire(), valid_wire());
        assert_eq!(
            manifest.total_compressed_bytes(),
            (ROOT_BYTES.len() + VERITY_BYTES.len() + UKI_BYTES.len()) as u64
        );

        let artifacts = manifest.artifacts();
        assert_eq!(artifacts[0].kind(), ArtifactKind::Root);
        assert_eq!(artifacts[0].basename(), root_name);
        assert_eq!(artifacts[0].length(), ROOT_BYTES.len() as u64);
        assert_eq!(artifacts[0].sha256().to_hex(), hex_digest(ROOT_BYTES));
        assert_eq!(artifacts[1].kind(), ArtifactKind::Verity);
        assert_eq!(artifacts[1].basename(), verity_name);
        assert_eq!(artifacts[1].length(), VERITY_BYTES.len() as u64);
        assert_eq!(artifacts[1].sha256().to_hex(), hex_digest(VERITY_BYTES));
        assert_eq!(artifacts[2].kind(), ArtifactKind::Uki);
        assert_eq!(artifacts[2].basename(), uki_name);
        assert_eq!(artifacts[2].length(), UKI_BYTES.len() as u64);
        assert_eq!(artifacts[2].sha256().to_hex(), hex_digest(UKI_BYTES));
    }

    #[test]
    fn manifest_reflects_actual_bytes_not_external_metadata() {
        let dir = TestDir::new("changed-bytes");
        let (root, verity, uki) = write_release_files(&dir);
        fs::write(
            dir.join("IMAGE-INFO.txt"),
            "sysupdate_root=untrusted.root.zst\nimage_sha256=0000\n",
        )
        .unwrap();
        let first =
            ReleaseManifest::from_artifact_files(TARGET, VERSION, &root, &verity, &uki).unwrap();

        let changed = b"replacement root bytes";
        fs::write(&root, changed).unwrap();
        let second =
            ReleaseManifest::from_artifact_files(TARGET, VERSION, &root, &verity, &uki).unwrap();

        assert_eq!(second.artifacts()[0].length(), changed.len() as u64);
        assert_eq!(second.artifacts()[0].sha256().to_hex(), hex_digest(changed));
        assert_ne!(
            first.artifacts()[0].sha256(),
            second.artifacts()[0].sha256()
        );
        assert_ne!(first.to_wire(), second.to_wire());
    }

    #[test]
    fn parses_canonical_wire_and_round_trips() {
        let wire = valid_wire();
        let manifest = ReleaseManifest::parse(&wire).unwrap();
        assert_eq!(manifest.to_wire(), wire);
        assert_eq!(manifest.target(), TARGET);
        assert_eq!(manifest.version(), VERSION);
        assert_eq!(manifest.artifacts()[0].kind(), ArtifactKind::Root);
        assert_eq!(manifest.artifacts()[1].kind(), ArtifactKind::Verity);
        assert_eq!(manifest.artifacts()[2].kind(), ArtifactKind::Uki);
    }

    #[test]
    fn signs_verifies_and_does_not_need_private_key() {
        let dir = TestDir::new("sign-verify");
        let (cert, key) = generate_signer(&dir, "release-signer");
        let (manifest, _, _, _) = build_manifest(&dir);

        let envelope = sign_envelope(&manifest, &cert, &key).unwrap();
        assert_eq!(envelope.first(), Some(&0x30));
        assert!(envelope.len() <= MAX_ENVELOPE_BYTES);
        fs::remove_file(&key).unwrap();
        let verified = verify_envelope(&envelope, &cert, TARGET).unwrap();
        assert_eq!(verified.manifest(), &manifest);
        assert_eq!(verified.envelope_sha256(), envelope_sha256(&envelope));
        assert_eq!(verified.envelope_sha256().to_hex(), hex_digest(&envelope));
    }

    #[test]
    fn rejects_wrong_signer_key_and_embedded_certificates() {
        let dir = TestDir::new("wrong-key");
        let (good_cert, good_key) = generate_signer(&dir, "good-signer");
        let (bad_cert, bad_key) = generate_signer(&dir, "attacker");
        let (manifest, _, _, _) = build_manifest(&dir);

        let bad_envelope = sign_envelope(&manifest, &bad_cert, &bad_key).unwrap();
        assert!(matches!(
            verify_envelope(&bad_envelope, &good_cert, TARGET),
            Err(ReleaseError::InvalidSignature(_))
        ));

        let good_envelope = sign_envelope(&manifest, &good_cert, &good_key).unwrap();
        assert!(matches!(
            verify_envelope(&good_envelope, &bad_cert, TARGET),
            Err(ReleaseError::InvalidSignature(_))
        ));
    }

    #[test]
    fn rejects_wrong_target_binding() {
        let dir = TestDir::new("wrong-target");
        let (cert, key) = generate_signer(&dir, "release-signer");
        let (manifest, root, verity, uki) = build_manifest(&dir);
        let envelope = sign_envelope(&manifest, &cert, &key).unwrap();

        assert!(matches!(
            verify_envelope(&envelope, &cert, "other-host"),
            Err(ReleaseError::TargetMismatch { .. })
        ));

        let other =
            ReleaseManifest::from_artifact_files("other-host", VERSION, &root, &verity, &uki)
                .unwrap();
        let other_envelope = sign_envelope(&other, &cert, &key).unwrap();
        assert!(matches!(
            verify_envelope(&other_envelope, &cert, TARGET),
            Err(ReleaseError::TargetMismatch { .. })
        ));
    }

    #[test]
    fn rejects_unsigned_malformed_and_signed_invalid_manifests() {
        let dir = TestDir::new("malformed");
        let (cert, key) = generate_signer(&dir, "release-signer");
        let (manifest, _, _, _) = build_manifest(&dir);
        let valid_envelope = sign_envelope(&manifest, &cert, &key).unwrap();

        assert!(verify_envelope(b"", &cert, TARGET).is_err());
        assert!(verify_envelope(valid_wire().as_bytes(), &cert, TARGET).is_err());
        assert!(verify_envelope(b"not a cms envelope", &cert, TARGET).is_err());
        assert!(
            verify_envelope(&valid_envelope[..valid_envelope.len() / 2], &cert, TARGET).is_err()
        );

        let mut trailing_byte = valid_envelope.clone();
        trailing_byte.push(b'x');
        assert!(verify_envelope(&trailing_byte, &cert, TARGET).is_err());

        let mut trailing_zero = valid_envelope.clone();
        trailing_zero.push(0);
        assert!(verify_envelope(&trailing_zero, &cert, TARGET).is_err());

        let invalid_wire = valid_wire().replace("format 1", "format 2");
        let signed_invalid = sign_raw_manifest(invalid_wire.as_bytes(), &cert, &key);
        assert!(verify_envelope(&signed_invalid, &cert, TARGET).is_err());

        let signed_non_utf8 =
            sign_raw_manifest(b"format 1\ntarget hephaestus\n\xff\n", &cert, &key);
        assert!(verify_envelope(&signed_non_utf8, &cert, TARGET).is_err());
    }

    #[test]
    fn rejects_oversized_envelopes_and_manifests() {
        let dir = TestDir::new("oversized");
        let (cert, _key) = generate_signer(&dir, "release-signer");
        let oversized = vec![0u8; MAX_ENVELOPE_BYTES + 1];
        assert!(matches!(
            verify_envelope(&oversized, &cert, TARGET),
            Err(ReleaseError::EnvelopeTooLarge(5001))
        ));

        let path = dir.join("too-large.der");
        fs::write(&path, &oversized).unwrap();
        assert!(matches!(
            read_envelope_file(&path),
            Err(ReleaseError::EnvelopeTooLarge(5001))
        ));
        fs::write(&path, vec![0u8; MAX_ENVELOPE_BYTES]).unwrap();
        assert_eq!(read_envelope_file(&path).unwrap().len(), MAX_ENVELOPE_BYTES);

        let [root_name, _, _] = artifact_names();
        let huge_wire = valid_wire().replace(&root_name, &"a".repeat(2000));
        assert!(matches!(
            ReleaseManifest::parse(&huge_wire),
            Err(ReleaseError::ManifestTooLarge(_))
        ));
    }

    #[test]
    fn rejects_noncanonical_wire_and_extra_fields() {
        let wire = valid_wire();
        let root_line = row(
            ArtifactKind::Root,
            &ROOT_BYTES.len().to_string(),
            &hex_digest(ROOT_BYTES),
            &artifact_names()[0],
        );
        let root_prefix = format!("{} {} ", ROOT_BYTES.len(), hex_digest(ROOT_BYTES));
        let no_uki = {
            let mut lines: Vec<&str> = wire.lines().collect();
            lines.pop();
            format!("{}\n", lines.join("\n"))
        };

        let cases = [
            (
                "missing trailing newline",
                wire.trim_end_matches('\n').to_owned(),
            ),
            ("crlf", wire.replace('\n', "\r\n")),
            ("extra line", format!("{wire}extra\n")),
            ("blank line", format!("{wire}\n")),
            ("format 2", wire.replacen("format 1", "format 2", 1)),
            (
                "format extra field",
                wire.replacen("format 1", "format 1 0", 1),
            ),
            ("leading space", format!(" {wire}")),
            (
                "row extra field",
                wire.replace(&root_line, &format!("{root_line} extra")),
            ),
            (
                "row double space",
                wire.replace(&root_prefix, &root_prefix.replace(' ', "  ")),
            ),
            (
                "target extra field",
                wire.replace(
                    &format!("target {TARGET}"),
                    &format!("target {TARGET} extra"),
                ),
            ),
            (
                "version extra field",
                wire.replace(
                    &format!("version {VERSION}"),
                    &format!("version {VERSION} extra"),
                ),
            ),
            ("tab separator", wire.replace(' ', "\t")),
            ("missing uki row", no_uki),
        ];

        for (label, bad) in cases {
            assert!(
                ReleaseManifest::parse(&bad).is_err(),
                "accepted noncanonical case {label}: {bad:?}"
            );
        }
    }

    #[test]
    fn rejects_duplicate_kinds_and_wrong_order() {
        let [root_name, verity_name, _] = artifact_names();
        let root_line = row(
            ArtifactKind::Root,
            &ROOT_BYTES.len().to_string(),
            &hex_digest(ROOT_BYTES),
            &root_name,
        );
        let verity_line = row(
            ArtifactKind::Verity,
            &VERITY_BYTES.len().to_string(),
            &hex_digest(VERITY_BYTES),
            &verity_name,
        );

        let duplicate_root = wire_with_row(1, &root_line);
        assert!(matches!(
            ReleaseManifest::parse(&duplicate_root),
            Err(ReleaseError::DuplicateArtifactKind(ArtifactKind::Root))
        ));

        let duplicate_verity = wire_with_row(2, &verity_line);
        assert!(matches!(
            ReleaseManifest::parse(&duplicate_verity),
            Err(ReleaseError::DuplicateArtifactKind(ArtifactKind::Verity))
        ));

        let swapped = valid_wire()
            .replace(&root_line, "__ROOT__")
            .replace(&verity_line, &root_line)
            .replace("__ROOT__", &verity_line);
        assert!(ReleaseManifest::parse(&swapped).is_err());
    }

    #[test]
    fn rejects_paths_traversal_and_name_bindings() {
        let [root_name, verity_name, uki_name] = artifact_names();
        let root_line = row(
            ArtifactKind::Root,
            &ROOT_BYTES.len().to_string(),
            &hex_digest(ROOT_BYTES),
            &root_name,
        );

        let cases = [
            (
                "parent traversal",
                valid_wire().replace(&root_name, &format!("../{root_name}")),
            ),
            (
                "absolute path",
                valid_wire().replace(&root_name, &format!("/tmp/{root_name}")),
            ),
            (
                "nested path",
                valid_wire().replace(&root_name, &format!("sub/{root_name}")),
            ),
            (
                "backslash path",
                valid_wire().replace(&root_name, &format!("..\\{root_name}")),
            ),
            (
                "wrong version in root basename",
                valid_wire().replace(&root_name, &format!("nixos_0.0.1_{DATA_UUID}.root.zst")),
            ),
            (
                "uppercase uuid",
                valid_wire().replace(DATA_UUID, &DATA_UUID.to_uppercase()),
            ),
            (
                "uuid without hyphens",
                valid_wire().replace(DATA_UUID, &DATA_UUID.replace('-', "")),
            ),
            (
                "root suffix on verity row",
                valid_wire().replace(&verity_name, &root_name),
            ),
            (
                "wrong uki name",
                valid_wire().replace(&uki_name, &format!("nixos_{VERSION}_{DATA_UUID}.efi.zst")),
            ),
            (
                "uki extra suffix",
                valid_wire().replace(&uki_name, &format!("{uki_name}.bak")),
            ),
            (
                "row with missing field",
                wire_with_row(0, &root_line.rsplit_once(' ').unwrap().0),
            ),
        ];

        for (label, bad) in cases {
            assert!(
                ReleaseManifest::parse(&bad).is_err(),
                "accepted bad name binding {label}: {bad:?}"
            );
        }
    }

    #[test]
    fn rejects_zero_lengths_and_size_overflow() {
        let [root_name, verity_name, uki_name] = artifact_names();
        let zero_root = wire_with_row(
            0,
            &row(ArtifactKind::Root, "0", &hex_digest(ROOT_BYTES), &root_name),
        );
        assert!(matches!(
            ReleaseManifest::parse(&zero_root),
            Err(ReleaseError::ZeroLength(ArtifactKind::Root))
        ));

        let zero_uki = wire_with_row(
            2,
            &row(ArtifactKind::Uki, "0", &hex_digest(UKI_BYTES), &uki_name),
        );
        assert!(matches!(
            ReleaseManifest::parse(&zero_uki),
            Err(ReleaseError::ZeroLength(ArtifactKind::Uki))
        ));

        let leading_zero = ROOT_BYTES.len().to_string();
        let leading_zero = format!("0{leading_zero}");
        let cases = [
            (
                "leading zero",
                wire_with_row(
                    0,
                    &row(
                        ArtifactKind::Root,
                        &leading_zero,
                        &hex_digest(ROOT_BYTES),
                        &root_name,
                    ),
                ),
            ),
            (
                "plus sign",
                wire_with_row(
                    0,
                    &row(
                        ArtifactKind::Root,
                        &format!("+{}", ROOT_BYTES.len()),
                        &hex_digest(ROOT_BYTES),
                        &root_name,
                    ),
                ),
            ),
            (
                "negative",
                wire_with_row(
                    0,
                    &row(
                        ArtifactKind::Root,
                        "-1",
                        &hex_digest(ROOT_BYTES),
                        &root_name,
                    ),
                ),
            ),
            (
                "token overflow",
                wire_with_row(
                    0,
                    &row(
                        ArtifactKind::Root,
                        "18446744073709551616",
                        &hex_digest(ROOT_BYTES),
                        &root_name,
                    ),
                ),
            ),
        ];
        for (label, bad) in cases {
            assert!(
                matches!(
                    ReleaseManifest::parse(&bad),
                    Err(ReleaseError::InvalidLength(_))
                ),
                "accepted invalid length {label}"
            );
        }

        let mut lines: Vec<String> = valid_wire().lines().map(str::to_owned).collect();
        lines[3] = row(
            ArtifactKind::Root,
            &u64::MAX.to_string(),
            &hex_digest(ROOT_BYTES),
            &root_name,
        );
        lines[4] = row(
            ArtifactKind::Verity,
            "1",
            &hex_digest(VERITY_BYTES),
            &verity_name,
        );
        let overflow = format!("{}\n", lines.join("\n"));
        assert!(matches!(
            ReleaseManifest::parse(&overflow),
            Err(ReleaseError::LengthOverflow)
        ));

        let dir = TestDir::new("zero-file");
        let (root, verity, uki) = write_release_files(&dir);
        fs::write(&root, b"").unwrap();
        assert!(matches!(
            ReleaseManifest::from_artifact_files(TARGET, VERSION, &root, &verity, &uki),
            Err(ReleaseError::ZeroLength(ArtifactKind::Root))
        ));
    }

    #[test]
    fn rejects_invalid_target_version_uuid_and_digest() {
        let dir = TestDir::new("invalid-fields");
        let (root, verity, uki) = write_release_files(&dir);
        let [root_name, _, _] = artifact_names();

        let long_target = "a".repeat(65);
        for target in ["", "../hephaestus", "host name", long_target.as_str()] {
            let bad =
                valid_wire().replacen(&format!("target {TARGET}"), &format!("target {target}"), 1);
            assert!(
                matches!(
                    ReleaseManifest::parse(&bad),
                    Err(ReleaseError::InvalidTarget(_))
                ),
                "accepted target {target:?}"
            );
        }

        let long_version = "1".repeat(65);
        for version in [
            "",
            "1.2/3",
            "1_2",
            "-1.2.3",
            "1.2.3.",
            "1..2",
            long_version.as_str(),
        ] {
            let bad = valid_wire().replacen(
                &format!("version {VERSION}"),
                &format!("version {version}"),
                1,
            );
            assert!(
                matches!(
                    ReleaseManifest::parse(&bad),
                    Err(ReleaseError::InvalidVersion(_))
                ),
                "accepted version {version:?}"
            );
        }

        for digest in [
            hex_digest(ROOT_BYTES).to_uppercase(),
            hex_digest(ROOT_BYTES)[..62].to_owned(),
            "z".repeat(64),
        ] {
            let bad = wire_with_row(
                0,
                &row(
                    ArtifactKind::Root,
                    &ROOT_BYTES.len().to_string(),
                    &digest,
                    &root_name,
                ),
            );
            assert!(
                matches!(
                    ReleaseManifest::parse(&bad),
                    Err(ReleaseError::InvalidDigest(_))
                ),
                "accepted digest {digest:?}"
            );
        }

        assert!(
            ReleaseManifest::from_artifact_files("../hephaestus", VERSION, &root, &verity, &uki)
                .is_err()
        );
        assert!(
            ReleaseManifest::from_artifact_files(TARGET, "1.2/3", &root, &verity, &uki).is_err()
        );

        let renamed_root = dir.join(&format!("nixos_9.9.9_{DATA_UUID}.root.zst"));
        fs::copy(&root, &renamed_root).unwrap();
        assert!(
            ReleaseManifest::from_artifact_files(TARGET, VERSION, &renamed_root, &verity, &uki)
                .is_err()
        );
    }

    #[test]
    fn envelope_digest_is_stable_receipt_identifier() {
        let dir = TestDir::new("digest");
        let (cert, key) = generate_signer(&dir, "release-signer");
        let (manifest, _, _, _) = build_manifest(&dir);
        let envelope = sign_envelope(&manifest, &cert, &key).unwrap();

        let first = envelope_sha256(&envelope);
        let second = envelope_sha256(&envelope);
        assert_eq!(first, second);
        assert_eq!(first.to_hex(), hex_digest(&envelope));
        assert_eq!(first.to_hex().len(), 64);

        let first_verify = verify_envelope(&envelope, &cert, TARGET).unwrap();
        let second_verify = verify_envelope(&envelope, &cert, TARGET).unwrap();
        assert_eq!(first_verify.envelope_sha256(), first);
        assert_eq!(second_verify.envelope_sha256(), first);

        let mut tampered = envelope.clone();
        *tampered.last_mut().unwrap() ^= 0x01;
        assert_ne!(envelope_sha256(&tampered), first);
        assert!(verify_envelope(&tampered, &cert, TARGET).is_err());
    }
}
