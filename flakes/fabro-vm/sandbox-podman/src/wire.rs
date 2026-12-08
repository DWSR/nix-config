//! Pinned ephemeral wire contract for the private `sandbox-podman` adapter.
//!
//! These types transcribe the iii 0.26.0 ephemeral contract 1.2: the 16 public
//! operation IDs, the request and result shapes with their schema defaults,
//! the `adapter::info` handshake, and the `S-code` error envelope. They are
//! authored independently of the upstream contract crate; the checkout fixture
//! under `tests/fixtures/` pins the wire shapes the adapter must keep.
//!
//! The types only describe the wire. Policy limits, session state, Podman, and
//! the guest helper are separate modules, so a field accepted here still has
//! to pass validation before it reaches a driver.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Public router prefix shared by every sandbox operation.
pub const PUBLIC_PREFIX: &str = "sandbox::";

/// Worker name that this package registers, and the prefix of the adapter's
/// own function IDs.
pub const ADAPTER_NAME: &str = "sandbox-podman";

/// Handshake suffix answered by the adapter itself.
pub const ADAPTER_INFO_SUFFIX: &str = "adapter::info";

/// Router-owned handshake that wraps [`RouterInfo`].
pub const ROUTER_INFO_ID: &str = "sandbox::adapter::info";

/// Contract major version. A different major is incompatible.
pub const CONTRACT_MAJOR: u32 = 1;

/// Contract minor version. A newer minor only adds fields.
pub const CONTRACT_MINOR: u32 = 2;

/// Anchor base for the pinned `S-code` documentation.
pub const DOCS_BASE: &str = "https://iii.dev/docs/creating-workers/sandboxes#";

/// Error body code used by the engine's `invocation_failed` envelope.
pub const INVOCATION_FAILED: &str = "invocation_failed";

/// The 16 ephemeral operation suffixes in the pinned registration order.
pub const OPERATION_SUFFIXES: [&str; 16] = [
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

/// `sandbox::<suffix>` — the public router ID callers use.
pub fn public_operation_id(suffix: &str) -> String {
    format!("{PUBLIC_PREFIX}{}", suffix.strip_prefix(PUBLIC_PREFIX).unwrap_or(suffix))
}

/// `sandbox-podman::<suffix>` — the function ID the worker registers.
pub fn adapter_function_id(suffix: &str) -> String {
    format!(
        "{ADAPTER_NAME}::{}",
        suffix.strip_prefix(PUBLIC_PREFIX).unwrap_or(suffix)
    )
}

// ---------------------------------------------------------------------------
// Discovery metadata
// ---------------------------------------------------------------------------

/// Contract version exchanged by the handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractVersion {
    pub major: u32,
    pub minor: u32,
}

impl ContractVersion {
    pub const CURRENT: Self = Self {
        major: CONTRACT_MAJOR,
        minor: CONTRACT_MINOR,
    };
}

/// Request of `<adapter>::adapter::info`; carries no fields.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterInfoRequest {}

/// Reply of `<adapter>::adapter::info`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterInfo {
    pub adapter: String,
    pub adapter_version: String,
    pub contract: ContractVersion,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
}

impl AdapterInfo {
    /// The adapter is ready to answer the public contract without any extra
    /// worker-hosting feature.
    pub fn current() -> Self {
        Self {
            adapter: ADAPTER_NAME.to_string(),
            adapter_version: env!("CARGO_PKG_VERSION").to_string(),
            contract: ContractVersion::CURRENT,
            features: Vec::new(),
        }
    }

    /// Whether the adapter announced `feature`.
    pub fn supports(&self, feature: &str) -> bool {
        self.features.iter().any(|announced| announced == feature)
    }
}

/// Reply of `sandbox::adapter::info`, which the router answers itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouterInfo {
    pub adapter: Option<String>,
    pub namespace: Option<String>,
    pub contract: ContractVersion,
    pub info: Option<AdapterInfo>,
}

// ---------------------------------------------------------------------------
// Shared argument shapes
// ---------------------------------------------------------------------------

/// Environment input. Agents send a `{ K: V }` map; the original wire shape is
/// a `Vec<"K=V">`. Both are accepted and [`EnvShape::into_kv_vec`] normalizes
/// the map form to sorted `K=V` entries.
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
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Vec(entries) => entries.is_empty(),
            Self::Map(entries) => entries.is_empty(),
        }
    }

    /// Normalize to the canonical `Vec<"K=V">` form. Map keys must match
    /// `[A-Za-z_][A-Za-z0-9_]*`; the `Err` names the rejected keys so the
    /// adapter can wrap it as `S001`.
    pub fn into_kv_vec(self) -> Result<Vec<String>, String> {
        match self {
            Self::Vec(entries) => Ok(entries),
            Self::Map(entries) => {
                let bad: Vec<&str> = entries
                    .keys()
                    .filter(|key| !is_valid_env_name(key))
                    .map(String::as_str)
                    .collect();
                if !bad.is_empty() {
                    return Err(format!(
                        "env contains invalid variable name(s): {bad:?}. \
                         Names must match `[A-Za-z_][A-Za-z0-9_]*`."
                    ));
                }
                Ok(entries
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
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    chars.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

/// Streaming byte channel reference, identical to the SDK's wire shape.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChannelDirection {
    #[default]
    Read,
    Write,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamChannelRef {
    pub channel_id: String,
    pub access_key: String,
    pub direction: ChannelDirection,
}

// ---------------------------------------------------------------------------
// sandbox::create and sandbox::catalog::list
// ---------------------------------------------------------------------------

/// `sandbox::catalog::list` request; no fields.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogListRequest {}

/// One approved catalog row. `name` is the only image selector callers pass;
/// `oci_ref` is the immutable local reference the driver boots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub name: String,
    pub oci_ref: String,
    pub kind: CatalogEntryKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogEntryKind {
    /// Bundled with the daemon binary.
    Preset,
    /// Operator-registered in the adapter configuration.
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogListResponse {
    pub images: Vec<CatalogEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateRequest {
    /// Catalog key of the approved image. Never an arbitrary OCI ref.
    pub image: String,
    #[serde(default)]
    pub cpus: Option<u32>,
    #[serde(default)]
    pub memory_mb: Option<u32>,
    /// Display-only label; not an identifier.
    #[serde(default)]
    pub name: Option<String>,
    /// Omitted or `false` is offline; `true` is rejected by policy.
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

// ---------------------------------------------------------------------------
// sandbox::list and sandbox::stop
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListRequest {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxSummary {
    pub sandbox_id: String,
    #[serde(default)]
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

// ---------------------------------------------------------------------------
// sandbox::exec and sandbox::run
// ---------------------------------------------------------------------------

/// Which argument alternative an [`ExecRequest`] selected. The wire accepts
/// all three forms; splitting the shell-line `cmd` and staging the request
/// happen in the adapter, not in the type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandForm {
    /// A nonempty `argv`; the first element is the binary.
    Argv,
    /// A `cmd` plus an explicit `args` tail (also a single-token `cmd`).
    CmdArgs,
    /// A `cmd` containing whitespace and no explicit `args`, split like shlex.
    ShellLine,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecRequest {
    pub sandbox_id: String,
    #[serde(default)]
    pub cmd: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub argv: Vec<String>,
    /// Base64-encoded bytes piped to the child's stdin.
    #[serde(default)]
    pub stdin: Option<String>,
    #[serde(default)]
    pub env: EnvShape,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    /// Working directory inside the sandbox; `/` when omitted.
    #[serde(default)]
    pub workdir: Option<String>,
}

impl ExecRequest {
    /// Select the argument alternative in the pinned precedence order: a
    /// nonempty `argv` wins, then explicit `args`, then a whitespace `cmd`.
    pub fn command_form(&self) -> Option<CommandForm> {
        if !self.argv.is_empty() {
            Some(CommandForm::Argv)
        } else if !self.args.is_empty() {
            Some(CommandForm::CmdArgs)
        } else if self.cmd.is_empty() {
            None
        } else if self.cmd.chars().any(char::is_whitespace) {
            Some(CommandForm::ShellLine)
        } else {
            Some(CommandForm::CmdArgs)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecResponse {
    pub stdout: String,
    pub stderr: String,
    /// `null` only for a confirmed timeout; exact normal exits including
    /// 125–127 are preserved.
    #[serde(default)]
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub duration_ms: u64,
    pub success: bool,
    #[serde(default)]
    pub stdout_truncated: bool,
    #[serde(default)]
    pub stderr_truncated: bool,
}

/// Optional sibling file to stage before the main code runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunFile {
    /// Absolute sandbox path under `/workspace`.
    pub path: String,
    /// Inline UTF-8 body; streaming and base64 use `fs::write` instead.
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRequest {
    /// Catalog key of the approved image.
    pub image: String,
    pub code: String,
    /// Approved language key selecting the interpreter.
    pub lang: String,
    #[serde(default)]
    pub files: Vec<RunFile>,
    #[serde(default)]
    pub env: EnvShape,
    /// Base64-encoded bytes piped to the interpreter's stdin.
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
    #[serde(default)]
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub duration_ms: u64,
    pub success: bool,
    #[serde(default)]
    pub stdout_truncated: bool,
    #[serde(default)]
    pub stderr_truncated: bool,
    /// Present only for a retained `run`; otherwise omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_id: Option<String>,
}

// ---------------------------------------------------------------------------
// sandbox::fs::* shared results
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// Octal permission string such as `"0644"`.
    pub mode: String,
    /// Unix seconds.
    pub mtime: i64,
    /// Reflects the entry itself; the operation does not follow it.
    pub is_symlink: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsMatch {
    #[serde(alias = "file")]
    pub path: String,
    /// 1-based line number.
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

// ---------------------------------------------------------------------------
// sandbox::fs::ls, ::stat, ::mkdir, ::rm, ::chmod, ::mv
// ---------------------------------------------------------------------------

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

impl From<FsEntry> for StatResponse {
    fn from(entry: FsEntry) -> Self {
        Self {
            name: entry.name,
            is_dir: entry.is_dir,
            size: entry.size,
            mode: entry.mode,
            mtime: entry.mtime,
            is_symlink: entry.is_symlink,
        }
    }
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

// ---------------------------------------------------------------------------
// sandbox::fs::grep and sandbox::fs::sed
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrepRequest {
    pub sandbox_id: String,
    pub path: String,
    pub pattern: String,
    #[serde(default = "default_recursive")]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrepResponse {
    pub matches: Vec<FsMatch>,
    pub truncated: bool,
}

/// Which files a `sandbox::fs::sed` call rewrites.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SedSelection<'a> {
    /// Walk `path` like grep does.
    Path(&'a str),
    /// Rewrite this explicit list.
    Files(&'a [String]),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SedRequest {
    pub sandbox_id: String,
    /// Legacy explicit list; mutually exclusive with `path`.
    #[serde(default)]
    pub files: Vec<String>,
    /// Walked like grep; mutually exclusive with a nonempty `files`.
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

impl SedRequest {
    /// Accept exactly one of a nonempty `path` and a nonempty `files` list.
    pub fn selection(&self) -> Result<SedSelection<'_>, &'static str> {
        match (&self.path, self.files.is_empty()) {
            (Some(path), true) if !path.is_empty() => Ok(SedSelection::Path(path)),
            (None, false) => Ok(SedSelection::Files(&self.files)),
            (Some(_), true) => Err("sed path must not be empty"),
            _ => Err("sed accepts exactly one of path and files"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SedResponse {
    pub results: Vec<FsSedFileResult>,
    pub total_replacements: u64,
}

// ---------------------------------------------------------------------------
// sandbox::fs::read and sandbox::fs::write
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadRequest {
    pub sandbox_id: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadResponse {
    /// Reader channel for the file body; always present.
    pub content: StreamChannelRef,
    /// Inline UTF-8 body for files under the inline cap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    pub size: u64,
    pub mode: String,
    pub mtime: i64,
}

/// File body alternative for `sandbox::fs::write`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WriteContent {
    /// Inline UTF-8 text.
    Utf8(String),
    /// Streaming channel for large or binary uploads.
    Stream(StreamChannelRef),
}

/// Which body alternative a [`WriteRequest`] selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteBody<'a> {
    Utf8(&'a str),
    Stream(&'a StreamChannelRef),
    Base64(&'a str),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteRequest {
    pub sandbox_id: String,
    pub path: String,
    #[serde(default = "default_file_mode")]
    pub mode: String,
    #[serde(default)]
    pub parents: bool,
    /// Inline UTF-8 or channel body; mutually exclusive with `content_b64`.
    #[serde(default)]
    pub content: Option<WriteContent>,
    /// Base64-encoded inline body; mutually exclusive with `content`.
    #[serde(default)]
    pub content_b64: Option<String>,
}

impl WriteRequest {
    /// Accept exactly one of `content` and `content_b64`, and classify the
    /// selected body so the adapter can route it without string sniffing.
    pub fn body(&self) -> Result<WriteBody<'_>, &'static str> {
        match (&self.content, &self.content_b64) {
            (Some(WriteContent::Utf8(text)), None) => Ok(WriteBody::Utf8(text)),
            (Some(WriteContent::Stream(channel)), None) => Ok(WriteBody::Stream(channel)),
            (None, Some(encoded)) => Ok(WriteBody::Base64(encoded)),
            (Some(_), Some(_)) => Err("write accepts exactly one of content and content_b64"),
            (None, None) => Err("write requires one of content and content_b64"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteResponse {
    pub bytes_written: u64,
    pub path: String,
}

fn default_true() -> bool {
    true
}

fn default_dir_mode() -> String {
    "0755".to_string()
}

fn default_file_mode() -> String {
    "0644".to_string()
}

fn default_recursive() -> bool {
    true
}

fn default_max_matches() -> u64 {
    10_000
}

fn default_max_line_bytes() -> u64 {
    4096
}

// ---------------------------------------------------------------------------
// Error envelope
// ---------------------------------------------------------------------------

/// The pinned `S-code` categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SandboxErrorCode {
    S001,
    S002,
    S003,
    S004,
    S100,
    S101,
    S102,
    S200,
    S210,
    S211,
    S212,
    S213,
    S214,
    S215,
    S216,
    S217,
    S218,
    S219,
    S300,
    S301,
    S302,
    S303,
    S304,
    S400,
    S501,
    S502,
    S503,
    S504,
    S505,
    S506,
}

/// Every pinned code, for fixtures and diagnostics that must not miss one.
pub const ALL_CODES: [SandboxErrorCode; 30] = [
    SandboxErrorCode::S001,
    SandboxErrorCode::S002,
    SandboxErrorCode::S003,
    SandboxErrorCode::S004,
    SandboxErrorCode::S100,
    SandboxErrorCode::S101,
    SandboxErrorCode::S102,
    SandboxErrorCode::S200,
    SandboxErrorCode::S210,
    SandboxErrorCode::S211,
    SandboxErrorCode::S212,
    SandboxErrorCode::S213,
    SandboxErrorCode::S214,
    SandboxErrorCode::S215,
    SandboxErrorCode::S216,
    SandboxErrorCode::S217,
    SandboxErrorCode::S218,
    SandboxErrorCode::S219,
    SandboxErrorCode::S300,
    SandboxErrorCode::S301,
    SandboxErrorCode::S302,
    SandboxErrorCode::S303,
    SandboxErrorCode::S304,
    SandboxErrorCode::S400,
    SandboxErrorCode::S501,
    SandboxErrorCode::S502,
    SandboxErrorCode::S503,
    SandboxErrorCode::S504,
    SandboxErrorCode::S505,
    SandboxErrorCode::S506,
];

impl SandboxErrorCode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::S001 => "S001",
            Self::S002 => "S002",
            Self::S003 => "S003",
            Self::S004 => "S004",
            Self::S100 => "S100",
            Self::S101 => "S101",
            Self::S102 => "S102",
            Self::S200 => "S200",
            Self::S210 => "S210",
            Self::S211 => "S211",
            Self::S212 => "S212",
            Self::S213 => "S213",
            Self::S214 => "S214",
            Self::S215 => "S215",
            Self::S216 => "S216",
            Self::S217 => "S217",
            Self::S218 => "S218",
            Self::S219 => "S219",
            Self::S300 => "S300",
            Self::S301 => "S301",
            Self::S302 => "S302",
            Self::S303 => "S303",
            Self::S304 => "S304",
            Self::S400 => "S400",
            Self::S501 => "S501",
            Self::S502 => "S502",
            Self::S503 => "S503",
            Self::S504 => "S504",
            Self::S505 => "S505",
            Self::S506 => "S506",
        }
    }

    pub fn error_type(&self) -> &'static str {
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

    pub fn retryable(&self) -> bool {
        matches!(
            self,
            Self::S102 | Self::S218 | Self::S301 | Self::S506
        )
    }

    pub fn docs_url(&self) -> String {
        format!("{DOCS_BASE}{}", self.as_str())
    }
}

/// The flat `{type, code, message, docs_url, retryable, fix, fix_note}`
/// payload an SDK caller receives inside `invocation_failed.message`.
pub fn error_payload(
    code: SandboxErrorCode,
    message: &str,
    fix: Option<Value>,
    fix_note: Option<&str>,
) -> Value {
    json!({
        "type": code.error_type(),
        "code": code.as_str(),
        "message": message,
        "docs_url": code.docs_url(),
        "retryable": code.retryable(),
        "fix": fix,
        "fix_note": fix_note,
    })
}

/// `{code: "invocation_failed", message: "<flat payload JSON>"}`. The engine
/// forwards this body unchanged; the adapter never invents another route or
/// error shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxErrorBody {
    pub code: String,
    pub message: String,
}

impl SandboxErrorBody {
    pub fn new(
        code: SandboxErrorCode,
        message: &str,
        fix: Option<Value>,
        fix_note: Option<&str>,
    ) -> Self {
        Self {
            code: INVOCATION_FAILED.to_string(),
            message: error_payload(code, message, fix, fix_note).to_string(),
        }
    }

    /// Parse the flat payload back out of the envelope message.
    pub fn payload(&self) -> Value {
        serde_json::from_str(&self.message).unwrap_or(Value::Null)
    }

    /// The sandbox error code carried by this envelope.
    pub fn code(&self) -> Option<SandboxErrorCode> {
        code_of(&self.message)
    }
}

/// Parse an `invocation_failed.message` and return its `S-code`. Accepts the
/// SDK's `handler error: ` prefix and ignores anything before the first `{`.
pub fn code_of(message: &str) -> Option<SandboxErrorCode> {
    let start = message.find('{')?;
    let payload: Value = serde_json::from_str(&message[start..]).ok()?;
    serde_json::from_value(payload.as_object()?.get("code")?.clone()).ok()
}
