use sandbox_podman::helper_wire::{
    CHUNK_LIMIT, Entry, EntryKind, ExecRequest, ExecResponse, FileRequest, FileResponse, GrepMatch,
    KeeperRequest, KeeperResponse, MESSAGE_LIMIT, Request, Response, SedFileResult, Stream,
    WireError, read_chunk, read_request, read_response, read_stream_chunk, write_chunk,
    write_request, write_response, write_stream_chunk,
};
use std::io::{Cursor, ErrorKind};

fn exec_request() -> ExecRequest {
    ExecRequest {
        argv: vec!["/bin/sh".into(), "-c".into(), "exit 7".into()],
        env: vec![("LANG".into(), "C".into())],
        workdir: "/workspace".into(),
        stdin_len: 2,
        timeout_ms: 10_000,
    }
}

#[test]
fn helper_wire_round_trips_typed_messages_and_data_chunks() {
    let requests = [
        Request::Keeper(KeeperRequest::Probe),
        Request::Exec(exec_request()),
        Request::File(FileRequest::Write {
            path: "/workspace/blob".into(),
            mode: 0o600,
            parents: false,
            size: 3,
        }),
        Request::File(FileRequest::Grep {
            path: "/workspace".into(),
            pattern: "^fn ".into(),
            recursive: true,
            ignore_case: false,
            include_glob: vec!["**/*.rs".into()],
            exclude_glob: Vec::new(),
            max_matches: 10_000,
            max_line_bytes: 4_096,
        }),
        Request::File(FileRequest::Sed {
            files: vec!["/workspace/main.rs".into()],
            path: None,
            recursive: true,
            include_glob: Vec::new(),
            exclude_glob: vec!["**/skip.rs".into()],
            pattern: "^fn ".into(),
            replacement: "fn ".into(),
            regex: true,
            first_only: false,
            ignore_case: true,
        }),
    ];
    let responses = [
        Response::Keeper(KeeperResponse { protocol: 1 }),
        Response::Exec(ExecResponse {
            exit_code: 7,
            duration_ms: 12,
            timed_out: false,
            stdout_truncated: false,
            stderr_truncated: true,
        }),
        Response::File(FileResponse::Written { bytes_written: 3 }),
        Response::File(FileResponse::Grep {
            matches: vec![GrepMatch {
                path: "src/main.rs".into(),
                line: 4,
                content: "fn main() {}".into(),
            }],
            truncated: true,
        }),
        Response::File(FileResponse::Sed {
            results: vec![SedFileResult {
                path: "src/main.rs".into(),
                replacements: 2,
                success: true,
                error: None,
            }],
            total_replacements: 2,
        }),
        Response::Error(WireError::Unsupported),
    ];

    let mut bytes = Vec::new();
    for request in &requests {
        write_request(&mut bytes, request).unwrap();
        write_chunk(&mut bytes, &[0, 0xff, 0x80]).unwrap();
    }
    for response in &responses {
        write_response(&mut bytes, response).unwrap();
        write_stream_chunk(&mut bytes, Stream::Stdout, b"out").unwrap();
        write_stream_chunk(&mut bytes, Stream::Stderr, b"err").unwrap();
    }

    let mut wire = Cursor::new(bytes);
    for request in &requests {
        assert_eq!(&read_request(&mut wire).unwrap(), request);
        assert_eq!(read_chunk(&mut wire).unwrap(), [0, 0xff, 0x80]);
    }
    for response in &responses {
        assert_eq!(&read_response(&mut wire).unwrap(), response);
        assert_eq!(
            read_stream_chunk(&mut wire).unwrap(),
            (Stream::Stdout, b"out".to_vec())
        );
        assert_eq!(
            read_stream_chunk(&mut wire).unwrap(),
            (Stream::Stderr, b"err".to_vec())
        );
    }
}

#[test]
fn helper_wire_round_trips_workspace_listing_metadata() {
    let entry = Entry {
        name: "notes.txt".into(),
        kind: EntryKind::Symlink,
        size: 0,
        mode: 0o777,
        mtime_ms: 1_700_000_000_000,
    };
    let response = Response::File(FileResponse::Ls {
        entries: vec![entry.clone()],
    });
    let mut bytes = Vec::new();
    write_response(&mut bytes, &response).unwrap();
    assert_eq!(read_response(&mut &bytes[..]).unwrap(), response);
    assert_eq!(
        serde_json::from_slice::<Entry>(&serde_json::to_vec(&entry).unwrap()).unwrap(),
        entry
    );
}

#[test]
fn helper_wire_rejects_invalid_sizes_tags_and_partial_frames() {
    // A declared length longer than the bytes present is a truncated frame.
    assert_eq!(
        read_request(&mut &b"\x01\0\0\0\x11{"[..])
            .unwrap_err()
            .kind(),
        ErrorKind::UnexpectedEof
    );
    // A frame longer than its limit is rejected before any allocation.
    for (tag, limit) in [(1, MESSAGE_LIMIT), (2, CHUNK_LIMIT)] {
        let mut header = vec![tag];
        header.extend_from_slice(&((limit + 1) as u32).to_be_bytes());
        let error = match tag {
            1 => read_request(&mut header.as_slice()).unwrap_err(),
            _ => read_chunk(&mut header.as_slice()).unwrap_err(),
        };
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert!(!error.to_string().contains("blob"));
    }
    // Only a typed message frame is a request; a data chunk is not.
    assert_eq!(
        read_request(&mut &b"\x02\0\0\0\0"[..]).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
    // Unknown tags and malformed payloads are rejected without echoing them.
    assert_eq!(
        read_response(&mut &b"\x09\0\0\0\0"[..]).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
    let mut malformed = vec![1u8];
    malformed.extend_from_slice(&2u32.to_be_bytes());
    malformed.extend_from_slice(b"{}");
    assert_eq!(
        read_request(&mut malformed.as_slice()).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
    // An over-limit write is refused before it emits a header.
    let mut output = Vec::new();
    assert_eq!(
        write_chunk(&mut output, &vec![0; CHUNK_LIMIT + 1])
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );
    assert!(output.is_empty());
}
