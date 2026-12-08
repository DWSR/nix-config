//! Typed, size-bounded frames between the worker driver and the fixed
//! `sandbox-helper`: a 12-byte header declares each payload's kind, stream,
//! and length before JSON control bytes or raw data bytes follow.

use std::collections::BTreeMap;
use std::io::{self, Read, Write};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub const FRAME_MAGIC: [u8; 4] = *b"SPF1";
pub const FRAME_VERSION: u8 = 1;
pub const FRAME_HEADER_LEN: usize = 12;
pub const MAX_CONTROL_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_DATA_CHUNK_BYTES: usize = 64 * 1024;
pub const MAX_EXEC_STDIN_BYTES: usize = 1024 * 1024;
pub const MAX_FILE_TRANSFER_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_EXEC_TIMEOUT_MS: u64 = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    Request = 1,
    Response = 2,
    Data = 3,
}

impl FrameKind {
    fn from_byte(byte: u8) -> Result<Self, WireError> {
        match byte {
            1 => Ok(Self::Request),
            2 => Ok(Self::Response),
            3 => Ok(Self::Data),
            _ => Err(WireError::BadFrame("kind")),
        }
    }

    fn limit(self) -> usize {
        match self {
            Self::Request | Self::Response => MAX_CONTROL_BYTES,
            Self::Data => MAX_DATA_CHUNK_BYTES,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Control = 0,
    Stdin = 1,
    Stdout = 2,
    Stderr = 3,
    FileInput = 4,
    FileOutput = 5,
}

impl Stream {
    fn from_byte(byte: u8) -> Result<Self, WireError> {
        match byte {
            0 => Ok(Self::Control),
            1 => Ok(Self::Stdin),
            2 => Ok(Self::Stdout),
            3 => Ok(Self::Stderr),
            4 => Ok(Self::FileInput),
            5 => Ok(Self::FileOutput),
            _ => Err(WireError::BadFrame("stream")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub kind: FrameKind,
    pub stream: Stream,
    pub payload: Vec<u8>,
}

#[derive(Debug)]
pub enum WireError {
    Io(io::Error),
    TooLarge {
        kind: &'static str,
        size: usize,
        max: usize,
    },
    Truncated(&'static str),
    BadFrame(&'static str),
    InvalidField(&'static str),
}

impl From<io::Error> for WireError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeeperRequest {
    Ping,
    Shutdown,
}

/// An exec request; stdin bytes follow on stdin data frames.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecRequest {
    pub argv: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub workdir: Option<String>,
    pub timeout_ms: u64,
    pub stdin_len: u64,
}

/// One workspace operation kind and its budgeted options.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileOp {
    #[default]
    Ls,
    Stat,
    Mkdir,
    Rm,
    Chmod,
    Mv,
    Grep,
    Sed,
    Read,
    Write,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRequest {
    pub op: FileOp,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub options: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HelperRequest {
    Keeper(KeeperRequest),
    Exec(ExecRequest),
    File(FileRequest),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeeperResponse {
    Ready { version: String },
    Stopping { version: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecStatus {
    pub exit_code: i32,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileResponse {
    pub op: FileOp,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HelperErrorCode {
    InvalidRequest,
    PermissionDenied,
    UnsupportedOperation,
    Io,
    Truncated,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelperError {
    pub code: HelperErrorCode,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HelperResponse {
    Keeper(KeeperResponse),
    Exec(ExecStatus),
    File(FileResponse),
    Error(HelperError),
}

fn check_stream(kind: FrameKind, stream: Stream) -> Result<(), WireError> {
    match (kind, stream) {
        (FrameKind::Request | FrameKind::Response, Stream::Control) => Ok(()),
        (FrameKind::Data, Stream::Control) => {
            Err(WireError::BadFrame("data needs a non-control stream"))
        }
        (FrameKind::Data, _) => Ok(()),
        _ => Err(WireError::BadFrame(
            "control frames need the control stream",
        )),
    }
}

fn bounded(field: &'static str, size: u64, max: usize) -> Result<(), WireError> {
    if size > max as u64 {
        Err(WireError::TooLarge {
            kind: field,
            size: usize::try_from(size).unwrap_or(usize::MAX),
            max,
        })
    } else {
        Ok(())
    }
}

fn validate_exec(request: &ExecRequest) -> Result<(), WireError> {
    if request.argv.is_empty() {
        return Err(WireError::InvalidField("argv"));
    }
    if request.timeout_ms == 0 || request.timeout_ms > MAX_EXEC_TIMEOUT_MS {
        return Err(WireError::InvalidField("timeout_ms"));
    }
    bounded("stdin_len", request.stdin_len, MAX_EXEC_STDIN_BYTES)
}

fn validate_file(request: &FileRequest) -> Result<(), WireError> {
    if matches!(request.op, FileOp::Read | FileOp::Write) {
        bounded("size", request.size, MAX_FILE_TRANSFER_BYTES)?;
    }
    Ok(())
}

fn validate_request(request: &HelperRequest) -> Result<(), WireError> {
    match request {
        HelperRequest::Keeper(_) => Ok(()),
        HelperRequest::Exec(request) => validate_exec(request),
        HelperRequest::File(request) => validate_file(request),
    }
}

fn serialize<T: Serialize>(value: &T, kind: &'static str) -> Result<Vec<u8>, WireError> {
    let payload = serde_json::to_vec(value).map_err(|_| WireError::BadFrame("json"))?;
    bounded(kind, payload.len() as u64, MAX_CONTROL_BYTES)?;
    Ok(payload)
}

fn deserialize<T: DeserializeOwned>(payload: &[u8]) -> Result<T, WireError> {
    serde_json::from_slice(payload).map_err(|_| WireError::BadFrame("json"))
}

pub fn encode_request(request: &HelperRequest) -> Result<Frame, WireError> {
    validate_request(request)?;
    let payload = serialize(request, "request")?;
    Ok(Frame {
        kind: FrameKind::Request,
        stream: Stream::Control,
        payload,
    })
}

pub fn decode_request(frame: &Frame) -> Result<HelperRequest, WireError> {
    if frame.kind != FrameKind::Request || frame.stream != Stream::Control {
        return Err(WireError::BadFrame(
            "request frames need the control stream",
        ));
    }
    let request: HelperRequest = deserialize(&frame.payload)?;
    validate_request(&request)?;
    Ok(request)
}

pub fn encode_response(response: &HelperResponse) -> Result<Frame, WireError> {
    let payload = serialize(response, "response")?;
    Ok(Frame {
        kind: FrameKind::Response,
        stream: Stream::Control,
        payload,
    })
}

pub fn decode_response(frame: &Frame) -> Result<HelperResponse, WireError> {
    if frame.kind != FrameKind::Response || frame.stream != Stream::Control {
        return Err(WireError::BadFrame(
            "response frames need the control stream",
        ));
    }
    deserialize(&frame.payload)
}

pub fn data_frame(stream: Stream, bytes: &[u8]) -> Result<Frame, WireError> {
    check_stream(FrameKind::Data, stream)?;
    bounded("data", bytes.len() as u64, MAX_DATA_CHUNK_BYTES)?;
    Ok(Frame {
        kind: FrameKind::Data,
        stream,
        payload: bytes.to_vec(),
    })
}

pub fn decode_data(frame: &Frame) -> Result<&[u8], WireError> {
    if frame.kind != FrameKind::Data {
        return Err(WireError::BadFrame("expected a data frame"));
    }
    check_stream(frame.kind, frame.stream)?;
    Ok(&frame.payload)
}

pub fn write_frame<W: Write>(writer: &mut W, frame: &Frame) -> Result<(), WireError> {
    check_stream(frame.kind, frame.stream)?;
    let max = frame.kind.limit();
    bounded("frame", frame.payload.len() as u64, max)?;
    let length = u32::try_from(frame.payload.len()).map_err(|_| WireError::TooLarge {
        kind: "frame",
        size: frame.payload.len(),
        max,
    })?;

    let mut header = [0_u8; FRAME_HEADER_LEN];
    header[..4].copy_from_slice(&FRAME_MAGIC);
    header[4] = FRAME_VERSION;
    header[5] = frame.kind as u8;
    header[6] = frame.stream as u8;
    header[8..].copy_from_slice(&length.to_be_bytes());
    writer.write_all(&header)?;
    writer.write_all(&frame.payload)?;
    Ok(())
}

fn read_exact<R: Read>(reader: &mut R, buffer: &mut [u8]) -> Result<(), WireError> {
    reader.read_exact(buffer).map_err(|error| {
        if error.kind() == io::ErrorKind::UnexpectedEof {
            WireError::Truncated("payload")
        } else {
            WireError::Io(error)
        }
    })
}

/// Read one frame, returning `None` only for a clean end of stream. The
/// declared length is checked before any payload byte is allocated or read.
pub fn read_frame<R: Read>(reader: &mut R) -> Result<Option<Frame>, WireError> {
    let mut header = [0_u8; FRAME_HEADER_LEN];
    let mut read = 0;
    while read < FRAME_HEADER_LEN {
        match reader.read(&mut header[read..]) {
            Ok(0) if read == 0 => return Ok(None),
            Ok(0) => return Err(WireError::Truncated("header")),
            Ok(count) => read += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(WireError::Io(error)),
        }
    }

    if header[..4] != FRAME_MAGIC {
        return Err(WireError::BadFrame("magic"));
    }
    if header[4] != FRAME_VERSION {
        return Err(WireError::BadFrame("version"));
    }
    if header[7] != 0 {
        return Err(WireError::BadFrame("reserved flags"));
    }

    let kind = FrameKind::from_byte(header[5])?;
    let stream = Stream::from_byte(header[6])?;
    check_stream(kind, stream)?;
    let length = u32::from_be_bytes(header[8..12].try_into().expect("four length bytes")) as usize;
    bounded("frame", length as u64, kind.limit())?;

    let mut payload = vec![0_u8; length];
    read_exact(reader, &mut payload)?;
    Ok(Some(Frame {
        kind,
        stream,
        payload,
    }))
}

/// Run the fixed keeper control loop. Keeper requests are answered; exec and
/// file frames are rejected with a typed `unsupported_operation` response
/// until the exec and workspace helper tasks add those handlers.
pub fn serve<R: Read, W: Write>(mut reader: R, mut writer: W) -> Result<(), WireError> {
    let version = env!("CARGO_PKG_VERSION").to_string();

    loop {
        let Some(frame) = read_frame(&mut reader)? else {
            return Ok(());
        };
        let (response, stop) = match decode_request(&frame)? {
            HelperRequest::Keeper(KeeperRequest::Ping) => (
                HelperResponse::Keeper(KeeperResponse::Ready {
                    version: version.clone(),
                }),
                false,
            ),
            HelperRequest::Keeper(KeeperRequest::Shutdown) => (
                HelperResponse::Keeper(KeeperResponse::Stopping {
                    version: version.clone(),
                }),
                true,
            ),
            HelperRequest::Exec(_) | HelperRequest::File(_) => (
                HelperResponse::Error(HelperError {
                    code: HelperErrorCode::UnsupportedOperation,
                    message: "the keeper control entry point has no workload handler".to_string(),
                }),
                false,
            ),
        };

        let frame = encode_response(&response)?;
        write_frame(&mut writer, &frame)?;
        writer.flush()?;
        if stop {
            return Ok(());
        }
    }
}
