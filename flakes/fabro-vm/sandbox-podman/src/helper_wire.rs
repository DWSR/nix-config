//! Framed protocol between the sandbox driver and the fixed guest helper.
//!
//! One frame is a tag byte, a big-endian `u32` payload length, and the
//! payload. Tag 1 carries one typed message (a [`Request`] driver-to-helper
//! or a [`Response`] helper-to-driver); tags 2-4 carry a bounded byte chunk
//! for the transfer in progress: data (stdin, file content), workload
//! stdout, and workload stderr. Sizes are bounded before allocation, so a
//! desynchronized or hostile peer cannot make either side buffer without
//! limit.

use serde::{Deserialize, Serialize};
use std::io::{self, ErrorKind, Read, Write};

/// Protocol revision reported by the keeper handshake. The driver retires a
/// session whose keeper reports anything else.
pub const PROTOCOL_VERSION: u16 = 1;

/// Upper bound for one typed message: the contract's serialized-JSON budget.
pub const MESSAGE_LIMIT: usize = 2 * 1024 * 1024;

/// Upper bound for one byte chunk: the worker's 64 KiB write chunk.
pub const CHUNK_LIMIT: usize = 64 * 1024;

const MESSAGE_TAG: u8 = 1;
const DATA_TAG: u8 = 2;
const STDOUT_TAG: u8 = 3;
const STDERR_TAG: u8 = 4;

/// Workload stream a [`write_stream_chunk`] frame belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stream {
    Stdout,
    Stderr,
}

/// Keeper operations. The keeper is the container's fixed entry point; the
/// probe is how the driver proves the helper is alive and protocol-compatible
/// before admitting a workload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeeperRequest {
    Probe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeeperResponse {
    pub protocol: u16,
}

/// One workload execution. `argv`, `env`, and `workdir` are interpreted only
/// inside the container; `stdin_len` bytes of data chunks follow the request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecRequest {
    pub argv: Vec<String>,
    pub env: Vec<(String, String)>,
    pub workdir: String,
    pub stdin_len: u32,
    pub timeout_ms: u32,
}

/// Terminal status of a workload, framed separately from its streams. Any
/// exit value is a normal status, including 125-127; `timed_out` marks a child
/// the helper terminated at the request's deadline, and the truncation flags
/// report a stream that hit the capture budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecResponse {
    pub exit_code: i32,
    pub duration_ms: u64,
    pub timed_out: bool,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryKind {
    File,
    Directory,
    Symlink,
    Other,
}

/// Metadata for one workspace entry, described without following symlinks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub kind: EntryKind,
    pub size: u64,
    pub mode: u32,
    pub mtime_ms: i64,
}

/// One grep hit. `line` counts from 1; `content` is the matched line with its
/// line ending removed, cut to `max_line_bytes` with a trailing ellipsis when it
/// was longer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrepMatch {
    pub path: String,
    pub line: u64,
    pub content: String,
}

/// One `sed` file-level outcome. A file this helper could not rewrite reports
/// `success: false` and keeps `error` empty: the outcome alone is enough for the
/// adapter, and a message could only repeat what the caller already submitted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SedFileResult {
    pub path: String,
    pub replacements: u64,
    pub success: bool,
    pub error: Option<String>,
}

/// Workspace file operation. Paths are sandbox absolute paths under the
/// workspace root. `Read` and `Write` carry their bytes in data chunks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileRequest {
    Ls {
        path: String,
    },
    Stat {
        path: String,
    },
    Mkdir {
        path: String,
        mode: u32,
        parents: bool,
    },
    Rm {
        path: String,
        recursive: bool,
    },
    Chmod {
        path: String,
        mode: u32,
        uid: Option<u32>,
        gid: Option<u32>,
        recursive: bool,
    },
    Mv {
        src: String,
        dst: String,
        overwrite: bool,
    },
    Grep {
        path: String,
        pattern: String,
        recursive: bool,
        ignore_case: bool,
        include_glob: Vec<String>,
        exclude_glob: Vec<String>,
        max_matches: u64,
        max_line_bytes: u64,
    },
    Sed {
        files: Vec<String>,
        path: Option<String>,
        recursive: bool,
        include_glob: Vec<String>,
        exclude_glob: Vec<String>,
        pattern: String,
        replacement: String,
        regex: bool,
        first_only: bool,
        ignore_case: bool,
    },
    Read {
        path: String,
    },
    Write {
        path: String,
        mode: u32,
        parents: bool,
        size: u32,
    },
}

/// Result of one workspace file operation. `Read` reports the snapshot size,
/// mode, and mtime, after which that many bytes arrive as data chunks; `Write`
/// consumes the request's declared bytes before it replies. `Updated` counts
/// the entries a chmod changed: a symlink has no mode of its own and is not one
/// of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileResponse {
    Ls {
        entries: Vec<Entry>,
    },
    Stat {
        entry: Entry,
    },
    Created,
    Removed,
    Updated {
        count: u64,
    },
    Moved,
    Grep {
        matches: Vec<GrepMatch>,
        truncated: bool,
    },
    Sed {
        results: Vec<SedFileResult>,
        total_replacements: u64,
    },
    Read {
        size: u32,
        mode: u32,
        mtime_ms: i64,
    },
    Written {
        bytes_written: u32,
    },
}

/// Failure category of one helper operation. The helper never reports iii
/// contract codes and never echoes paths or bytes back, so the driver owns
/// the public error mapping and the logs stay free of submitted data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireError {
    Unsupported,
    InvalidRequest,
    InvalidPattern,
    InvalidPath,
    NotFound,
    NotDirectory,
    NotFile,
    AlreadyExists,
    DirectoryNotEmpty,
    PermissionDenied,
    LimitExceeded,
    Io,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    Keeper(KeeperRequest),
    Exec(ExecRequest),
    File(FileRequest),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Response {
    Keeper(KeeperResponse),
    Exec(ExecResponse),
    File(FileResponse),
    Error(WireError),
}

pub fn write_request(output: &mut impl Write, request: &Request) -> io::Result<()> {
    write_message(output, request)
}

pub fn read_request(input: &mut impl Read) -> io::Result<Request> {
    read_message(input)
}

pub fn write_response(output: &mut impl Write, response: &Response) -> io::Result<()> {
    write_message(output, response)
}

pub fn read_response(input: &mut impl Read) -> io::Result<Response> {
    read_message(input)
}

/// Write one bounded data chunk.
pub fn write_chunk(output: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    write_frame(output, DATA_TAG, bytes, CHUNK_LIMIT)
}

/// Read one data chunk. An empty chunk is a legal zero-length read.
pub fn read_chunk(input: &mut impl Read) -> io::Result<Vec<u8>> {
    let (tag, bytes) = read_frame(input, CHUNK_LIMIT)?;
    if tag != DATA_TAG {
        return Err(invalid("unexpected data chunk tag"));
    }
    Ok(bytes)
}

/// Write one chunk of a workload stream.
pub fn write_stream_chunk(output: &mut impl Write, stream: Stream, bytes: &[u8]) -> io::Result<()> {
    let tag = match stream {
        Stream::Stdout => STDOUT_TAG,
        Stream::Stderr => STDERR_TAG,
    };
    write_frame(output, tag, bytes, CHUNK_LIMIT)
}

/// Read one chunk of a workload stream and report which stream it belongs to.
pub fn read_stream_chunk(input: &mut impl Read) -> io::Result<(Stream, Vec<u8>)> {
    let (tag, bytes) = read_frame(input, CHUNK_LIMIT)?;
    match tag {
        STDOUT_TAG => Ok((Stream::Stdout, bytes)),
        STDERR_TAG => Ok((Stream::Stderr, bytes)),
        _ => Err(invalid("unexpected stream chunk tag")),
    }
}

fn write_message(output: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let payload = serde_json::to_vec(message).map_err(|_| invalid("unserializable message"))?;
    write_frame(output, MESSAGE_TAG, &payload, MESSAGE_LIMIT)
}

fn read_message<T: for<'de> Deserialize<'de>>(input: &mut impl Read) -> io::Result<T> {
    let (tag, payload) = read_frame(input, MESSAGE_LIMIT)?;
    if tag != MESSAGE_TAG {
        return Err(invalid("unexpected message tag"));
    }
    serde_json::from_slice(&payload).map_err(|_| invalid("malformed message payload"))
}

fn write_frame(output: &mut impl Write, tag: u8, payload: &[u8], limit: usize) -> io::Result<()> {
    let length = frame_length(payload.len(), limit)?;
    output.write_all(&[tag])?;
    output.write_all(&length.to_be_bytes())?;
    output.write_all(payload)
}

fn read_frame(input: &mut impl Read, limit: usize) -> io::Result<(u8, Vec<u8>)> {
    let mut header = [0u8; 5];
    input.read_exact(&mut header)?;
    let length = usize::try_from(u32::from_be_bytes([
        header[1], header[2], header[3], header[4],
    ]))
    .map_err(|_| invalid("frame length out of range"))?;
    frame_length(length, limit)?;
    let mut payload = vec![0; length];
    input.read_exact(&mut payload)?;
    Ok((header[0], payload))
}

fn frame_length(length: usize, limit: usize) -> io::Result<u32> {
    if length > limit {
        return Err(invalid("frame exceeds limit"));
    }
    u32::try_from(length).map_err(|_| invalid("frame length out of range"))
}

fn invalid(reason: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, reason)
}
