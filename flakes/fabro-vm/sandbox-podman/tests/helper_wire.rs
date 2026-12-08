//! Protocol tests for the typed, size-bounded helper frames and the fixed
//! keeper entry point.

use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::process::{Command, Stdio};

use sandbox_podman::helper_wire::{
    data_frame, decode_data, decode_request, decode_response, encode_request, encode_response,
    read_frame, serve, write_frame, ExecRequest, ExecStatus, FileOp, FileRequest, FileResponse,
    Frame, FrameKind, HelperError, HelperErrorCode, HelperRequest, HelperResponse, KeeperRequest,
    KeeperResponse, Stream, WireError, FRAME_HEADER_LEN, FRAME_MAGIC, FRAME_VERSION,
    MAX_CONTROL_BYTES, MAX_DATA_CHUNK_BYTES, MAX_EXEC_STDIN_BYTES, MAX_EXEC_TIMEOUT_MS,
    MAX_FILE_TRANSFER_BYTES,
};
use serde_json::json;

fn frame_bytes(frame: &Frame) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_frame(&mut bytes, frame).unwrap();
    bytes
}

fn frames(bytes: Vec<u8>) -> Vec<Frame> {
    let mut cursor = Cursor::new(bytes);
    let mut out = Vec::new();
    while let Some(frame) = read_frame(&mut cursor).unwrap() {
        out.push(frame);
    }
    out
}

fn request_bytes(requests: &[HelperRequest]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for request in requests {
        write_frame(&mut bytes, &encode_request(request).unwrap()).unwrap();
    }
    bytes
}

fn round_trip_request(request: HelperRequest) {
    let frame = encode_request(&request).unwrap();
    assert_eq!(
        (frame.kind, frame.stream),
        (FrameKind::Request, Stream::Control)
    );
    let decoded = frames(frame_bytes(&frame));
    assert_eq!(decoded, vec![frame.clone()]);
    assert_eq!(decode_request(&decoded[0]).unwrap(), request);
}

fn round_trip_response(response: HelperResponse) {
    let frame = encode_response(&response).unwrap();
    assert_eq!(
        (frame.kind, frame.stream),
        (FrameKind::Response, Stream::Control)
    );
    let decoded = frames(frame_bytes(&frame));
    assert_eq!(decoded, vec![frame.clone()]);
    assert_eq!(decode_response(&decoded[0]).unwrap(), response);
}

fn file(op: FileOp, path: &str) -> FileRequest {
    FileRequest {
        op,
        path: path.to_string(),
        ..Default::default()
    }
}

fn exec() -> ExecRequest {
    ExecRequest {
        argv: vec!["/bin/sh".to_string(), "-c".to_string(), "true".to_string()],
        env: BTreeMap::from([("LANG".to_string(), "C".to_string())]),
        workdir: Some("/workspace".to_string()),
        timeout_ms: 10_000,
        stdin_len: 0,
    }
}

fn requests() -> Vec<HelperRequest> {
    let mut read = file(FileOp::Read, "/workspace/a.txt");
    read.size = 4096;
    let mut write = file(FileOp::Write, "/workspace/a.txt");
    write.size = 12;
    let mut grep = file(FileOp::Grep, "/workspace");
    grep.options = json!({ "pattern": "needle" });

    vec![
        HelperRequest::Keeper(KeeperRequest::Ping),
        HelperRequest::Keeper(KeeperRequest::Shutdown),
        HelperRequest::Exec(exec()),
        HelperRequest::File(file(FileOp::Ls, "/workspace")),
        HelperRequest::File(file(FileOp::Mkdir, "/workspace/dir")),
        HelperRequest::File(grep),
        HelperRequest::File(read),
        HelperRequest::File(write),
    ]
}

fn responses() -> Vec<HelperResponse> {
    vec![
        HelperResponse::Keeper(KeeperResponse::Ready {
            version: "0.1.0".to_string(),
        }),
        HelperResponse::Exec(ExecStatus {
            exit_code: 127,
            duration_ms: 3,
        }),
        HelperResponse::File(FileResponse {
            op: FileOp::Read,
            path: "/workspace/a.txt".to_string(),
            size: 12,
        }),
        HelperResponse::Error(HelperError {
            code: HelperErrorCode::PermissionDenied,
            message: "permission denied".to_string(),
        }),
    ]
}

fn header(kind: FrameKind, stream: Stream, length: usize) -> Vec<u8> {
    let mut bytes = FRAME_MAGIC.to_vec();
    bytes.extend_from_slice(&[FRAME_VERSION, kind as u8, stream as u8, 0]);
    bytes.extend_from_slice(&u32::try_from(length).unwrap().to_be_bytes());
    bytes
}

#[test]
fn every_request_and_response_category_round_trips() {
    for request in requests() {
        round_trip_request(request);
    }
    for response in responses() {
        round_trip_response(response);
    }
}

#[test]
fn data_frames_round_trip() {
    for stream in [Stream::Stdout, Stream::FileOutput] {
        let frame = data_frame(stream, b"bounded bytes").unwrap();
        assert_eq!(decode_data(&frame).unwrap(), b"bounded bytes");
        assert_eq!(frames(frame_bytes(&frame)), vec![frame]);
    }
    assert!(matches!(
        data_frame(Stream::Control, b"x"),
        Err(WireError::BadFrame(_))
    ));
}

#[test]
fn oversized_declared_frames_are_rejected_before_payload_read() {
    for (kind, stream, max) in [
        (FrameKind::Request, Stream::Control, MAX_CONTROL_BYTES),
        (FrameKind::Data, Stream::Stdout, MAX_DATA_CHUNK_BYTES),
    ] {
        match read_frame(&mut Cursor::new(header(kind, stream, max + 1))) {
            Err(WireError::TooLarge { max: seen, .. }) => assert_eq!(seen, max),
            other => panic!("expected TooLarge, got {other:?}"),
        }
    }
    assert!(matches!(
        data_frame(Stream::Stdout, &vec![0_u8; MAX_DATA_CHUNK_BYTES + 1]),
        Err(WireError::TooLarge { .. })
    ));
}

#[test]
fn malformed_frames_fail_closed() {
    assert!(read_frame(&mut Cursor::new(Vec::new())).unwrap().is_none());
    assert!(matches!(
        read_frame(&mut Cursor::new(vec![0_u8; FRAME_HEADER_LEN])),
        Err(WireError::BadFrame("magic"))
    ));

    let mut truncated =
        frame_bytes(&encode_request(&HelperRequest::Keeper(KeeperRequest::Ping)).unwrap());
    truncated.truncate(FRAME_HEADER_LEN + 2);
    assert!(matches!(
        read_frame(&mut Cursor::new(truncated)),
        Err(WireError::Truncated("payload"))
    ));
}

#[test]
fn exec_and_file_budgets_are_enforced() {
    let mut request = exec();
    request.argv.clear();
    assert!(matches!(
        encode_request(&HelperRequest::Exec(request)),
        Err(WireError::InvalidField("argv"))
    ));

    let mut request = exec();
    request.timeout_ms = MAX_EXEC_TIMEOUT_MS + 1;
    assert!(matches!(
        encode_request(&HelperRequest::Exec(request)),
        Err(WireError::InvalidField("timeout_ms"))
    ));

    let mut request = exec();
    request.stdin_len = MAX_EXEC_STDIN_BYTES as u64 + 1;
    assert!(matches!(
        encode_request(&HelperRequest::Exec(request)),
        Err(WireError::TooLarge { .. })
    ));

    let mut write = file(FileOp::Write, "/workspace/a.bin");
    write.size = MAX_FILE_TRANSFER_BYTES as u64 + 1;
    assert!(matches!(
        encode_request(&HelperRequest::File(write)),
        Err(WireError::TooLarge { .. })
    ));
}

fn exchange(input: Vec<u8>) -> Vec<HelperResponse> {
    let mut output = Vec::new();
    serve(Cursor::new(input), &mut output).unwrap();
    frames(output)
        .iter()
        .map(|frame| decode_response(frame).unwrap())
        .collect()
}

#[test]
fn keeper_answers_control_and_rejects_workload_frames() {
    let responses = exchange(request_bytes(&[
        HelperRequest::Keeper(KeeperRequest::Ping),
        HelperRequest::Exec(exec()),
        HelperRequest::File(file(FileOp::Stat, "/workspace/a.txt")),
        HelperRequest::Keeper(KeeperRequest::Shutdown),
    ]));
    assert_eq!(responses.len(), 4);
    assert!(matches!(
        responses[0],
        HelperResponse::Keeper(KeeperResponse::Ready { .. })
    ));
    for response in &responses[1..3] {
        match response {
            HelperResponse::Error(error) => {
                assert_eq!(error.code, HelperErrorCode::UnsupportedOperation)
            }
            other => panic!("expected unsupported operation, got {other:?}"),
        }
    }
    assert!(matches!(
        responses[3],
        HelperResponse::Keeper(KeeperResponse::Stopping { .. })
    ));
    assert!(exchange(Vec::new()).is_empty());
}

fn spawn_keeper() -> std::process::Child {
    Command::new(env!("CARGO_BIN_EXE_sandbox-helper"))
        .arg("keeper")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("sandbox-helper keeper must start")
}

#[test]
fn helper_keeper_entry_point_serves_frames_over_pipes() {
    let mut child = spawn_keeper();
    let mut stdin = child.stdin.take().unwrap();
    stdin
        .write_all(&request_bytes(&[
            HelperRequest::Keeper(KeeperRequest::Ping),
            HelperRequest::Keeper(KeeperRequest::Shutdown),
        ]))
        .unwrap();
    drop(stdin);

    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(frames(output.stdout).len(), 2);
}

#[test]
fn helper_keeper_fails_closed_without_echoing_payloads() {
    const MARKER: &str = "SENSITIVE-MARKER-MUST-NOT-BE-LOGGED";
    let mut child = spawn_keeper();
    let mut stdin = child.stdin.take().unwrap();
    let mut bytes = b"BAD!".to_vec();
    bytes.extend_from_slice(&[
        FRAME_VERSION,
        FrameKind::Request as u8,
        Stream::Control as u8,
        0,
    ]);
    bytes.extend_from_slice(&(MARKER.len() as u32).to_be_bytes());
    bytes.extend_from_slice(MARKER.as_bytes());
    stdin.write_all(&bytes).unwrap();
    drop(stdin);

    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert!(!String::from_utf8_lossy(&output.stderr).contains(MARKER));
}

#[test]
fn helper_keeper_rejects_extra_arguments() {
    let output = Command::new(env!("CARGO_BIN_EXE_sandbox-helper"))
        .args(["keeper", "extra"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("usage: sandbox-helper"));
}
