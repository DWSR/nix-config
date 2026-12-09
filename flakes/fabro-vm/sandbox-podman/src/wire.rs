//! Independently authored Serde models for the pinned iii sandbox contract
//! 1.2 ephemeral surface.
//!
//! The worker deliberately does not import `iii-sandbox-contract`; these types
//! mirror the pinned `operation_schemas.json`, `wire_examples.json`, and
//! `sandbox_error_codes.json` fixtures so the adapter can translate the wire
//! shape into validated session requests without depending on the SDK runtime.
//! Field optionality, defaults, aliases, and serialization names are part of
//! the wire ABI and must not drift.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
/// Public router prefix for the ephemeral operations.
pub const PUBLIC_PREFIX: &str = "sandbox::";
/// Adapter name bound behind the public `sandbox::` router.
pub const ADAPTER_NAME: &str = "sandbox-podman";
/// Private worker namespace used by the reference setup.
pub const NAMESPACE: &str = "podman-sandbox";
/// Handshake suffix served by the adapter itself.
pub const ADAPTER_INFO_SUFFIX: &str = "adapter::info";
/// Contract version implemented by these wire types.
pub const CONTRACT_VERSION: ContractVersion = ContractVersion { major: 1, minor: 2 };
/// The sixteen ephemeral suffixes in the daemon's registration order.
pub const EPHEMERAL_OPERATION_SUFFIXES: [&str; 16] = [
    "create",
    "exec",
    "stop",
    "list",
    "catalog::list",
    "run",
    "fs::ls",
    "fs::stat",
    "fs::mkdir",
    "fs::rm",
    "fs::chmod",
    "fs::mv",
    "fs::grep",
    "fs::sed",
    "fs::write",
    "fs::read",
];
/// `PUBLIC_PREFIX` plus one ephemeral suffix.
pub fn public_id(suffix: &str) -> String {
    format!("{PUBLIC_PREFIX}{suffix}")
}
/// Adapter function id; a leading `PUBLIC_PREFIX` on `id` is stripped.
pub fn adapter_function_id(adapter: &str, id: &str) -> String {
    format!(
        "{adapter}::{}",
        id.strip_prefix(PUBLIC_PREFIX).unwrap_or(id)
    )
}
// Discovery metadata
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractVersion {
    pub major: u32,
    pub minor: u32,
}
/// Request of both `<adapter>::adapter::info` and `sandbox::adapter::info`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterInfoRequest {}
/// Reply of `<adapter>::adapter::info`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterInfo {
    pub adapter: String,
    pub adapter_version: String,
    pub contract: ContractVersion,
    pub features: Vec<String>,
}
impl AdapterInfo {
    /// Discovery reply of this package: the pinned contract with no optional
    /// feature announcements.
    pub fn for_this_adapter() -> Self {
        Self {
            adapter: ADAPTER_NAME.to_string(),
            adapter_version: env!("CARGO_PKG_VERSION").to_string(),
            contract: CONTRACT_VERSION,
            features: Vec::new(),
        }
    }
}
// Shared input/output shapes
/// Environment input accepts both `Vec<"K=V">` and `{K: V}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum EnvShape {
    Vec(Vec<String>),
    Map(BTreeMap<String, String>),
}
impl Default for EnvShape {
    fn default() -> Self {
        Self::Vec(Vec::new())
    }
}
impl EnvShape {
    /// Normalise to the canonical `K=V` vector the execution path consumes.
    /// Map keys must be POSIX-shell-portable names (plus lowercase).
    pub fn into_kv_vec(self) -> Result<Vec<String>, String> {
        match self {
            Self::Vec(entries) => Ok(entries),
            Self::Map(map) => {
                let mut bad = Vec::new();
                for key in map.keys() {
                    if !is_valid_env_name(key) {
                        bad.push(key.clone());
                    }
                }
                if !bad.is_empty() {
                    return Err(format!(
                        "env contains invalid variable name(s): {bad:?}. \
                         Names must match `[A-Za-z_][A-Za-z0-9_]*`."
                    ));
                }
                Ok(map
                    .into_iter()
                    .map(|(key, value)| format!("{key}={value}"))
                    .collect())
            }
        }
    }
}
fn is_valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChannelDirection {
    #[default]
    Read,
    Write,
}
/// Same JSON as `iii_sdk::channels::StreamChannelRef`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamChannelRef {
    pub channel_id: String,
    pub access_key: String,
    pub direction: ChannelDirection,
}
/// File body for `fs::write`: inline UTF-8 or a streaming channel ref.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WriteContent {
    Utf8(String),
    Stream(StreamChannelRef),
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub mode: String,
    pub mtime: i64,
    pub is_symlink: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsMatch {
    #[serde(alias = "file")]
    pub path: String,
    pub line: u64,
    pub content: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsSedFileResult {
    #[serde(alias = "file")]
    pub path: String,
    pub replacements: u64,
    pub success: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
// sandbox::create
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateRequest {
    pub image: String,
    #[serde(default)]
    pub cpus: Option<u32>,
    #[serde(default)]
    pub memory_mb: Option<u32>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub network: Option<bool>,
    #[serde(default)]
    pub idle_timeout_secs: Option<u64>,
    #[serde(default)]
    pub env: EnvShape,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateResponse {
    pub sandbox_id: String,
    pub image: String,
}
// sandbox::exec
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecRequest {
    pub sandbox_id: String,
    #[serde(default)]
    pub cmd: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub argv: Vec<String>,
    #[serde(default)]
    pub stdin: Option<String>,
    #[serde(default)]
    pub env: EnvShape,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub workdir: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecResponse {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub duration_ms: u64,
    pub success: bool,
    #[serde(default)]
    pub stdout_truncated: bool,
    #[serde(default)]
    pub stderr_truncated: bool,
}
// sandbox::stop and sandbox::list
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopRequest {
    pub sandbox_id: String,
    #[serde(default)]
    pub wait: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopResponse {
    pub sandbox_id: String,
    pub stopped: bool,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListRequest {}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxSummary {
    pub sandbox_id: String,
    pub name: Option<String>,
    pub image: String,
    pub age_secs: u64,
    pub exec_in_progress: bool,
    pub exec_in_flight: u32,
    pub exec_slots_free: u32,
    pub stopped: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListResponse {
    pub sandboxes: Vec<SandboxSummary>,
}
// sandbox::catalog::list
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogListRequest {}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub name: String,
    pub oci_ref: String,
    pub kind: CatalogEntryKind,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogEntryKind {
    Preset,
    Custom,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogListResponse {
    pub images: Vec<CatalogEntry>,
}
// sandbox::run
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunFile {
    pub path: String,
    pub content: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRequest {
    pub image: String,
    pub code: String,
    pub lang: String,
    #[serde(default)]
    pub files: Vec<RunFile>,
    #[serde(default)]
    pub env: EnvShape,
    #[serde(default)]
    pub stdin: Option<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub keep_sandbox: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunResponse {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub duration_ms: u64,
    pub success: bool,
    #[serde(default)]
    pub stdout_truncated: bool,
    #[serde(default)]
    pub stderr_truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_id: Option<String>,
}
// sandbox::fs::*
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LsRequest {
    pub sandbox_id: String,
    pub path: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LsResponse {
    pub entries: Vec<FsEntry>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatRequest {
    pub sandbox_id: String,
    pub path: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatResponse {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub mode: String,
    pub mtime: i64,
    pub is_symlink: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MkdirRequest {
    pub sandbox_id: String,
    pub path: String,
    #[serde(default = "default_dir_mode")]
    pub mode: String,
    #[serde(default)]
    pub parents: bool,
}
fn default_dir_mode() -> String {
    "0755".to_string()
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MkdirResponse {
    pub created: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RmRequest {
    pub sandbox_id: String,
    pub path: String,
    #[serde(default)]
    pub recursive: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RmResponse {
    pub removed: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChmodRequest {
    pub sandbox_id: String,
    pub path: String,
    pub mode: String,
    #[serde(default)]
    pub uid: Option<u32>,
    #[serde(default)]
    pub gid: Option<u32>,
    #[serde(default)]
    pub recursive: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChmodResponse {
    pub updated: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MvRequest {
    pub sandbox_id: String,
    pub src: String,
    pub dst: String,
    #[serde(default)]
    pub overwrite: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MvResponse {
    pub moved: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrepRequest {
    pub sandbox_id: String,
    pub path: String,
    pub pattern: String,
    #[serde(default = "default_true")]
    pub recursive: bool,
    #[serde(default)]
    pub ignore_case: bool,
    #[serde(default)]
    pub include_glob: Vec<String>,
    #[serde(default)]
    pub exclude_glob: Vec<String>,
    #[serde(default = "default_max_matches")]
    pub max_matches: u64,
    #[serde(default = "default_max_line_bytes")]
    pub max_line_bytes: u64,
}
fn default_true() -> bool {
    true
}
fn default_max_matches() -> u64 {
    10_000
}
fn default_max_line_bytes() -> u64 {
    4096
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrepResponse {
    pub matches: Vec<FsMatch>,
    pub truncated: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SedRequest {
    pub sandbox_id: String,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default = "default_true")]
    pub recursive: bool,
    #[serde(default)]
    pub include_glob: Vec<String>,
    #[serde(default)]
    pub exclude_glob: Vec<String>,
    pub pattern: String,
    pub replacement: String,
    #[serde(default = "default_true")]
    pub regex: bool,
    #[serde(default)]
    pub first_only: bool,
    #[serde(default)]
    pub ignore_case: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SedResponse {
    pub results: Vec<FsSedFileResult>,
    pub total_replacements: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteRequest {
    pub sandbox_id: String,
    pub path: String,
    #[serde(default = "default_file_mode")]
    pub mode: String,
    #[serde(default)]
    pub parents: bool,
    #[serde(default)]
    pub content: Option<WriteContent>,
    #[serde(default)]
    pub content_b64: Option<String>,
}
fn default_file_mode() -> String {
    "0644".to_string()
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteResponse {
    pub bytes_written: u64,
    pub path: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadRequest {
    pub sandbox_id: String,
    pub path: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadResponse {
    pub content: StreamChannelRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    pub size: u64,
    pub mode: String,
    pub mtime: i64,
}
// Error envelopes
macro_rules! sandbox_error_codes {
    ($($variant:ident => $code:literal),+ $(,)?) => {
        /// `ErrorBody.message` carries one of these pinned codes as a JSON string.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum SandboxErrorCode {
            $(#[serde(rename = $code)] $variant,)+
        }
        pub const ALL_SANDBOX_ERROR_CODES: [SandboxErrorCode; 30] =
            [$(SandboxErrorCode::$variant),+];
        impl SandboxErrorCode {
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $code,)+
                }
            }
        }
    };
}
sandbox_error_codes! {
    S001 => "S001", S002 => "S002", S003 => "S003", S004 => "S004",
    S100 => "S100", S101 => "S101", S102 => "S102", S200 => "S200",
    S210 => "S210", S211 => "S211", S212 => "S212", S213 => "S213",
    S214 => "S214", S215 => "S215", S216 => "S216", S217 => "S217",
    S218 => "S218", S219 => "S219", S300 => "S300", S301 => "S301",
    S302 => "S302", S303 => "S303", S304 => "S304", S400 => "S400",
    S501 => "S501", S502 => "S502", S503 => "S503", S504 => "S504",
    S505 => "S505", S506 => "S506",
}
impl SandboxErrorCode {
    pub fn error_type(self) -> &'static str {
        match self {
            Self::S001
            | Self::S002
            | Self::S003
            | Self::S004
            | Self::S501
            | Self::S502
            | Self::S503
            | Self::S504
            | Self::S505 => "validation",
            Self::S100 | Self::S302 | Self::S303 | Self::S400 => "config",
            Self::S101 => "internal",
            Self::S102 | Self::S218 | Self::S301 | Self::S506 => "transient",
            Self::S200 => "execution",
            Self::S210
            | Self::S211
            | Self::S212
            | Self::S213
            | Self::S214
            | Self::S215
            | Self::S216
            | Self::S217
            | Self::S219 => "filesystem",
            Self::S300 | Self::S304 => "platform",
        }
    }
    pub fn retryable(self) -> bool {
        matches!(self, Self::S102 | Self::S218 | Self::S301 | Self::S506)
    }
    /// Build the flat payload inside the SDK's `ErrorBody.message` string.
    pub fn payload(
        self,
        message: impl Into<String>,
        fix: Option<Value>,
        fix_note: Option<&str>,
    ) -> SandboxErrorPayload {
        SandboxErrorPayload {
            error_type: self.error_type().to_string(),
            code: self,
            message: message.into(),
            docs_url: format!("{DOCS_BASE}{}", self.as_str()),
            retryable: self.retryable(),
            fix,
            fix_note: fix_note.map(str::to_string),
        }
    }
}
pub const DOCS_BASE: &str = "https://iii.dev/docs/creating-workers/sandboxes#";
/// Flat `{type, code, message, docs_url, retryable, fix, fix_note}` payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SandboxErrorPayload {
    #[serde(rename = "type")]
    pub error_type: String,
    pub code: SandboxErrorCode,
    pub message: String,
    pub docs_url: String,
    pub retryable: bool,
    pub fix: Option<Value>,
    pub fix_note: Option<String>,
}
impl SandboxErrorPayload {
    /// Wrap the payload in the pinned SDK `{code: invocation_failed, message}`
    /// envelope, where `message` is the compact JSON payload string.
    pub fn to_error_body(&self) -> Result<ErrorBody, serde_json::Error> {
        Ok(ErrorBody {
            code: INVOCATION_FAILED.to_string(),
            message: serde_json::to_string(self)?,
        })
    }
}
pub const INVOCATION_FAILED: &str = "invocation_failed";
/// SDK invocation error body. A successful call never carries this shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
}
