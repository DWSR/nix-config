//! Request and result shapes, discovery metadata, and error envelopes of the
//! pinned iii sandbox contract.
//!
//! Authored independently from the pinned operation schemas: the upstream
//! contract crate is unpublished and Elastic-2.0, while `iii-sdk` is the published
//! dependency. These names, optionality, and serde defaults are the wire an
//! adapter translates into validated session requests.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// One adapter's channel end; the SDK owns the JSON (`direction` lowercased).
pub use iii_sdk::channels::{ChannelDirection, StreamChannelRef};

/// The engine owns this prefix; an adapter registers its own, e.g. `sandbox-podman::`.
pub const PUBLIC_PREFIX: &str = "sandbox::";

/// Suffix of the discovery function an adapter answers, and of the router's own reply.
pub const ADAPTER_INFO_SUFFIX: &str = "adapter::info";

/// One ephemeral operation: its id suffix and the description callers discover.
#[derive(Debug, Clone, Copy)]
pub struct Operation {
    pub suffix: &'static str,
    pub description: &'static str,
}

impl Operation {
    /// `PUBLIC_PREFIX` + suffix.
    pub fn public_id(&self) -> String {
        format!("{PUBLIC_PREFIX}{}", self.suffix)
    }
}

/// `<adapter>::<suffix>`, accepting either a public id or a bare suffix.
pub fn adapter_function_id(adapter: &str, id: &str) -> String {
    format!(
        "{adapter}::{}",
        id.strip_prefix(PUBLIC_PREFIX).unwrap_or(id)
    )
}

/// `[a-z0-9-]+`, and not `sandbox`, which names the engine's own router.
pub fn is_valid_adapter_name(name: &str) -> bool {
    !name.is_empty()
        && name != "sandbox"
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

macro_rules! operation {
    ($($suffix:literal, $description:literal;)+) => {
        /// The sixteen ephemeral operations in the pinned registration order.
        pub const OPERATIONS: &[Operation] = &[$(Operation {
            suffix: $suffix,
            description: $description,
        }),+];
    };
}

operation! {
    "create", "Boot a sandbox from an approved catalog image key.";
    "exec", "Run a command in a live sandbox and report its bounded output.";
    "stop", "Stop a sandbox and reclaim its container and workspace.";
    "list", "List the sandboxes this adapter tracks.";
    "catalog::list", "List the approved image keys and their immutable references.";
    "run", "Run code once in a fresh sandbox, then reclaim it.";
    "fs::ls", "List a workspace directory.";
    "fs::stat", "Describe one workspace path without following it.";
    "fs::mkdir", "Create a workspace directory.";
    "fs::rm", "Remove a workspace file or directory.";
    "fs::chmod", "Change workspace permissions or ownership.";
    "fs::mv", "Move or rename a workspace path.";
    "fs::grep", "Search workspace text with a regular expression.";
    "fs::sed", "Replace text across selected workspace files.";
    "fs::write", "Write a workspace file from text, base64, or a reader channel.";
    "fs::read", "Read a workspace file through a reader channel.";
}

/// Contract 1.2. A different major is incompatible; a minor only adds fields.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ContractVersion {
    pub major: u32,
    pub minor: u32,
}

impl ContractVersion {
    pub const CURRENT: Self = Self { major: 1, minor: 2 };
}

/// Reply of `<adapter>::adapter::info`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdapterInfo {
    pub adapter: String,
    pub adapter_version: String,
    pub contract: ContractVersion,
    /// Capabilities beyond the base contract. Since contract 1.2, so omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
}

/// Reply of the public `sandbox::adapter::info`, which the router answers itself.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouterInfo {
    /// The bound adapter; `None` when unbound.
    pub adapter: Option<String>,
    /// The adapter's function namespace; `None` when unbound.
    pub namespace: Option<String>,
    pub contract: ContractVersion,
    /// The adapter's own info; `None` when unbound or when it does not answer in time.
    pub info: Option<AdapterInfo>,
}

/// `image` is a catalog key, not an OCI ref; an omitted or false `network` means offline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateRequest {
    pub image: String,
    #[serde(default)]
    pub cpus: Option<u32>,
    #[serde(default)]
    pub memory_mb: Option<u32>,
    /// Display label; not an identifier.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub network: Option<bool>,
    #[serde(default)]
    pub idle_timeout_secs: Option<u64>,
    #[serde(default)]
    pub env: EnvShape,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateResponse {
    pub sandbox_id: String,
    pub image: String,
}

/// Environment input. Callers pass either the original `["K=V"]` list or the
/// natural `{ K: V }` map; [`EnvShape::into_kv_vec`] normalises both.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum EnvShape {
    Vec(Vec<String>),
    /// Sorted by key, so equal maps produce equal env ordering.
    Map(std::collections::BTreeMap<String, String>),
}

impl Default for EnvShape {
    fn default() -> Self {
        EnvShape::Vec(Vec::new())
    }
}

impl EnvShape {
    /// Normalise to `["K=V"]`. The map form must use POSIX-portable names plus
    /// lowercase, because real tooling sets `npm_config_*` and `.env` names; the
    /// `Err` message lists the offending keys and the adapter wraps it as S001.
    pub fn into_kv_vec(self) -> Result<Vec<String>, String> {
        match self {
            EnvShape::Vec(kv) => Ok(kv),
            EnvShape::Map(map) => {
                let bad: Vec<&String> = map
                    .keys()
                    .filter(|name| !is_valid_env_name(name))
                    .collect();
                if !bad.is_empty() {
                    return Err(format!(
                        "env contains invalid variable name(s): {bad:?}. \
                         Names must match `[A-Za-z_][A-Za-z0-9_]*`."
                    ));
                }
                Ok(map.into_iter().map(|(k, v)| format!("{k}={v}")).collect())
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

/// `cmd` accepts three shapes: a shell line the adapter shlex-splits, `cmd` + `args`,
/// or an `argv` array that wins over both. Shlex is not bash: metacharacters are
/// text, not syntax.
#[derive(Debug, Clone, Serialize, Deserialize)]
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
    /// `/` when omitted.
    #[serde(default)]
    pub workdir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecResponse {
    pub stdout: String,
    pub stderr: String,
    /// `None` when no exit status was observed, including a timeout.
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub duration_ms: u64,
    pub success: bool,
    /// The adapter cut this stream at its capture cap.
    #[serde(default)]
    pub stdout_truncated: bool,
    #[serde(default)]
    pub stderr_truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StopRequest {
    pub sandbox_id: String,
    /// Block until the container is reclaimed instead of acknowledging retirement.
    #[serde(default)]
    pub wait: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StopResponse {
    pub sandbox_id: String,
    pub stopped: bool,
}

/// Empty rather than `()` so unknown fields from newer callers still deserialize.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListRequest {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxSummary {
    pub sandbox_id: String,
    pub name: Option<String>,
    pub image: String,
    pub age_secs: u64,
    /// Any exec running. A caller waiting for `false` can wait forever on a resident
    /// process; `exec_slots_free` is the admission answer.
    pub exec_in_progress: bool,
    pub exec_in_flight: u32,
    /// Execs this sandbox would admit before returning S003.
    pub exec_slots_free: u32,
    pub stopped: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListResponse {
    pub sandboxes: Vec<SandboxSummary>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CatalogListRequest {}

/// `name` is the catalog key a caller passes to `create` or `run`; `oci_ref` is the
/// immutable reference the adapter resolves it to.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub name: String,
    pub oci_ref: String,
    pub kind: CatalogEntryKind,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogEntryKind {
    /// Bundled with the adapter.
    Preset,
    /// Operator-registered for this deployment.
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogListResponse {
    pub images: Vec<CatalogEntry>,
}

/// Sibling file staged before the main code runs. Text only; larger or binary inputs
/// belong to repeated `fs::write` calls.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunFile {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunRequest {
    /// Catalog key, in the same value space as `create`.
    pub image: String,
    pub code: String,
    /// Interpreter selector; there is no default because the language of the code
    /// cannot be guessed safely.
    pub lang: String,
    #[serde(default)]
    pub files: Vec<RunFile>,
    #[serde(default)]
    pub env: EnvShape,
    #[serde(default)]
    pub stdin: Option<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    /// Keep the sandbox after a normal exit instead of reclaiming it.
    #[serde(default)]
    pub keep_sandbox: bool,
}

/// The `exec` result, plus the handle only when the sandbox was retained.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunResponse {
    #[serde(flatten)]
    pub exec: ExecResponse,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_id: Option<String>,
}

/// One workspace entry, never resolved through a symlink: octal `mode`, Unix-second
/// `mtime`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub mode: String,
    pub mtime: i64,
    pub is_symlink: bool,
}

/// `fs::stat` describes one entry with the `ls` fields, so it reuses them.
pub type StatResponse = FsEntry;

/// One hit: `line` counts from 1; `content` is cut at `max_line_bytes`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsMatch {
    #[serde(alias = "file")]
    pub path: String,
    pub line: u64,
    pub content: String,
}

/// One `sed` file outcome. `success: false` carries the reason in `error`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsSedFileResult {
    #[serde(alias = "file")]
    pub path: String,
    pub replacements: u64,
    pub success: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LsResponse {
    pub entries: Vec<FsEntry>,
}

/// A handle plus one workspace path: the `ls`, `stat`, and `read` request shape.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PathRequest {
    pub sandbox_id: String,
    pub path: String,
}

pub type LsRequest = PathRequest;
pub type StatRequest = PathRequest;
pub type ReadRequest = PathRequest;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MkdirRequest {
    pub sandbox_id: String,
    pub path: String,
    #[serde(default = "default_dir_mode")]
    pub mode: String,
    #[serde(default)]
    pub parents: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MkdirResponse {
    pub created: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RmRequest {
    pub sandbox_id: String,
    pub path: String,
    #[serde(default)]
    pub recursive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RmResponse {
    pub removed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChmodRequest {
    pub sandbox_id: String,
    pub path: String,
    pub mode: String,
    /// Ownership changes are accepted only for the sandbox's own identity.
    #[serde(default)]
    pub uid: Option<u32>,
    #[serde(default)]
    pub gid: Option<u32>,
    #[serde(default)]
    pub recursive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChmodResponse {
    pub updated: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MvRequest {
    pub sandbox_id: String,
    pub src: String,
    pub dst: String,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MvResponse {
    pub moved: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrepRequest {
    pub sandbox_id: String,
    /// A directory when `recursive`, otherwise a single file.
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
    /// Longer lines are truncated with a trailing `…`.
    #[serde(default = "default_max_line_bytes")]
    pub max_line_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrepResponse {
    pub matches: Vec<FsMatch>,
    pub truncated: bool,
}

/// Exactly one of `path` and `files` selects the target set; the adapter rejects both
/// or neither with S210.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SedRequest {
    pub sandbox_id: String,
    /// Explicit list of paths to rewrite.
    #[serde(default)]
    pub files: Vec<String>,
    /// A directory or file walked like `grep`.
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SedResponse {
    pub results: Vec<FsSedFileResult>,
    pub total_replacements: u64,
}

/// File body, chosen by JSON shape: a bare string is inline UTF-8, a channel object
/// streams larger or binary bytes. Binary inline data must use `content_b64` by name.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WriteContent {
    Utf8(String),
    Stream(StreamChannelRef),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WriteRequest {
    pub sandbox_id: String,
    pub path: String,
    #[serde(default = "default_file_mode")]
    pub mode: String,
    #[serde(default)]
    pub parents: bool,
    /// Exactly one of `content` and `content_b64` must be set.
    #[serde(default)]
    pub content: Option<WriteContent>,
    #[serde(default)]
    pub content_b64: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WriteResponse {
    pub bytes_written: u64,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadResponse {
    /// Always present, even for empty or small text files.
    pub content: StreamChannelRef,
    /// Inline UTF-8 body for text below the adapter's cap; absent for large or binary
    /// files, whose bytes arrive through `content`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    pub size: u64,
    pub mode: String,
    pub mtime: i64,
}

fn default_dir_mode() -> String {
    "0755".to_string()
}

fn default_file_mode() -> String {
    "0644".to_string()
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

/// Every code has an anchor under this path.
pub const DOCS_BASE: &str = "https://iii.dev/docs/creating-workers/sandboxes#";

macro_rules! error_codes {
    ($($code:ident),+ $(,)?) => {
        /// The pinned S-codes this adapter can return: S001-S004, S100, S101,
        /// S210-S218, S300-S304 and S400. Codes owned by the router or by `worker::*`
        /// hosting are not modelled here.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum SandboxErrorCode {
            $($code),+
        }

        impl SandboxErrorCode {
            /// The wire spelling of the code.
            pub fn as_str(&self) -> &'static str {
                match self {
                    $(Self::$code => stringify!($code)),+
                }
            }
        }
    };
}

error_codes!(
    S001, S002, S003, S004, S100, S101, //
    S210, S211, S212, S213, S214, S215, S216, S217, S218, //
    S300, S301, S302, S303, S304, S400,
);

impl SandboxErrorCode {
    pub fn error_type(&self) -> &'static str {
        match self {
            Self::S001 | Self::S002 | Self::S003 | Self::S004 => "validation",
            Self::S100 | Self::S302 | Self::S303 | Self::S400 => "config",
            Self::S101 => "internal",
            Self::S218 | Self::S301 => "transient",
            Self::S210 | Self::S211 | Self::S212 | Self::S213 | Self::S214 | Self::S215
            | Self::S216 | Self::S217 => "filesystem",
            Self::S300 | Self::S304 => "platform",
        }
    }

    pub fn retryable(&self) -> bool {
        matches!(self, Self::S218 | Self::S301)
    }
}

/// The flat payload an SDK caller receives inside the engine's `invocation_failed`
/// message. `fix` and `fix_note` say what the caller could change.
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
        "docs_url": format!("{DOCS_BASE}{}", code.as_str()),
        "retryable": code.retryable(),
        "fix": fix,
        "fix_note": fix_note,
    })
}

/// The modeled code inside an `invocation_failed` message, or `None` when the message
/// carries other text. Parses from the first `{` because the SDK prefixes handler errors
/// with `handler error: `.
pub fn code_of(message: &str) -> Option<SandboxErrorCode> {
    let payload: Value = serde_json::from_str(&message[message.find('{')?..]).ok()?;
    serde_json::from_value(payload.get("code")?.clone()).ok()
}
