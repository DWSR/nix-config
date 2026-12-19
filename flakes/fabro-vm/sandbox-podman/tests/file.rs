//! Bounded file reads and staged atomic writes through the helper's byte
//! dispatch. Each case builds a real tree under the platform temp directory and
//! drives the same dispatch the keeper serves, so the `aarch64-linux` package
//! build is where these assertions execute.
#![cfg(target_os = "linux")]

use sandbox_podman::helper::file;
use sandbox_podman::helper::workspace::{FILE_LIMIT, Workspace};
use sandbox_podman::helper_wire::{
    CHUNK_LIMIT, FileRequest, FileResponse, KeeperRequest, KeeperResponse, PROTOCOL_VERSION,
    Request, Response, WireError, read_chunk, read_request, read_response, write_chunk,
    write_request,
};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

/// Bytes no encoding may change: a NUL, a high byte, and a sequence that is not
/// valid UTF-8.
const BINARY: &[u8] = &[0x00, 0xff, 0x80, 0xc3, 0x28, 0x00, 0x0a];
const SMALL: &[u8] = b"hello workspace\n";

/// Larger than one 64 KiB frame, so a read spans several chunks.
const MULTI: usize = 3 * CHUNK_LIMIT + 1;

struct Fixture {
    /// The directory holding both the workspace root and its sibling, so a link
    /// inside the root points at something that really exists outside it.
    base: PathBuf,
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir().join(format!(
            "sandbox-podman-file-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("root/sub")).unwrap();
        fs::create_dir_all(base.join("outside")).unwrap();
        fs::write(base.join("outside/sentinel"), b"outside the workspace\n").unwrap();
        fs::write(base.join("root/small"), SMALL).unwrap();
        fs::write(base.join("root/binary"), BINARY).unwrap();
        fs::write(base.join("root/multi"), vec![b'x'; MULTI]).unwrap();
        fs::write(base.join("root/over"), vec![b'x'; FILE_LIMIT as usize + 1]).unwrap();
        // A symlinked file that leaves the workspace: reading it must never
        // reach the bytes it names.
        std::os::unix::fs::symlink(base.join("outside/sentinel"), base.join("root/link")).unwrap();

        let base = fs::canonicalize(&base).unwrap();
        Self {
            root: base.join("root"),
            base,
        }
    }

    /// The guest path a caller would submit for `relative` (which starts with
    /// `/`).
    fn guest(&self, relative: &str) -> String {
        format!("{}{relative}", self.root.display())
    }

    /// The host path of one workspace entry, for asserting what the kernel did.
    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative.trim_start_matches('/'))
    }

    /// Answer one file request with the given request-stream frames.
    fn transfer(&self, request: FileRequest, frames: &[u8]) -> Transfer {
        let mut workspace = Some(Workspace::open(self.root.to_str().unwrap()).unwrap());
        let mut input = frames;
        let mut written = Vec::new();
        match file::dispatch(&mut workspace, &request, &mut input, &mut written) {
            // The byte operations write their own reply, so what the caller
            // receives is read back from the frame stream they produced.
            Ok(None) => {
                let (reply, data, chunks) = decode(&written);
                Transfer {
                    reply,
                    data,
                    chunks,
                    rest: input.to_vec(),
                    broken: false,
                }
            }
            Ok(Some(response)) => Transfer {
                reply: Some(response),
                data: Vec::new(),
                chunks: 0,
                rest: input.to_vec(),
                broken: false,
            },
            Err(_) => Transfer {
                reply: None,
                data: Vec::new(),
                chunks: 0,
                rest: input.to_vec(),
                broken: true,
            },
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

/// One answer from the byte dispatch: the reply, the data bytes emitted after
/// it, how many chunks carried them, the request frames the transfer did not
/// consume, and whether it failed as a protocol error.
struct Transfer {
    reply: Option<Response>,
    data: Vec<u8>,
    chunks: usize,
    rest: Vec<u8>,
    broken: bool,
}

/// The reply and the data chunks already written to the caller, in the order
/// they were framed.
fn decode(mut written: &[u8]) -> (Option<Response>, Vec<u8>, usize) {
    let reply = read_response(&mut written).unwrap();
    let (mut data, mut chunks) = (Vec::new(), 0);
    while !written.is_empty() {
        data.extend(read_chunk(&mut written).unwrap());
        chunks += 1;
    }
    (Some(reply), data, chunks)
}

/// One data-chunk frame per `CHUNK_LIMIT` slice of `body`, framed as a writer
/// would send it.
fn frames(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for chunk in body.chunks(CHUNK_LIMIT) {
        write_chunk(&mut out, chunk).unwrap();
    }
    out
}

/// One data frame whose payload is a byte over the frame limit. The tag byte is
/// taken from a frame the wire module wrote, so this hand-builds an over-limit
/// frame without reaching into that module's private tag constants.
fn oversized_frame() -> Vec<u8> {
    let mut frame = Vec::new();
    write_chunk(&mut frame, b"").unwrap();
    let payload = vec![0u8; CHUNK_LIMIT + 1];
    frame[1..5].copy_from_slice(&(payload.len() as u32).to_be_bytes());
    frame.extend_from_slice(&payload);
    frame
}

/// The probe request, framed, so a case can prove the stream is still aligned
/// after a refusal.
fn probe_frame() -> Vec<u8> {
    let mut out = Vec::new();
    write_request(&mut out, &Request::Keeper(KeeperRequest::Probe)).unwrap();
    out
}

fn read_request_for(fixture: &Fixture, relative: &str) -> FileRequest {
    FileRequest::Read {
        path: fixture.guest(relative),
    }
}

fn write_request_for(
    fixture: &Fixture,
    relative: &str,
    mode: u32,
    parents: bool,
    size: usize,
) -> FileRequest {
    FileRequest::Write {
        path: fixture.guest(relative),
        mode,
        parents,
        size: u32::try_from(size).unwrap(),
    }
}

/// The mode bits the kernel gave one entry.
fn mode_of(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// The reply a successful read of `path` must produce: its size, mode, and the
/// mtime of the same metadata, so a frame carrying anything but that file's own
/// snapshot is a mismatch.
fn read_reply(path: &Path, size: usize) -> Response {
    let metadata = fs::metadata(path).unwrap();
    Response::File(FileResponse::Read {
        size: u32::try_from(size).unwrap(),
        mode: mode_of(path),
        mtime_ms: metadata.mtime() * 1_000 + metadata.mtime_nsec() / 1_000_000,
    })
}

/// Pin one file's mtime to `millis`, so the reply's timestamp is a value the
/// fixture chose rather than whatever the clock said when the file was written.
fn set_mtime(path: &Path, millis: i64) {
    let modified = std::time::UNIX_EPOCH
        + std::time::Duration::from_millis(u64::try_from(millis).unwrap());
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
}

/// The names under `directory` that a staged publish must never leave behind.
fn temps(directory: &Path) -> Vec<String> {
    fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".sandbox-"))
        .collect()
}

/// A keeper driven over its own pipes, so a case can prove the session survives
/// the frames a refused request consumed.
fn start_keeper() -> std::process::Child {
    Command::new(env!("CARGO_BIN_EXE_sandbox-helper"))
        .arg("keeper")
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap()
}

#[test]
fn read_returns_the_declared_size_and_exactly_those_bytes() {
    let fixture = Fixture::new();
    // A timestamp from 2023: a frame that invented "now" could not match it.
    const MTIME_MS: i64 = 1_700_000_000_123;
    for (relative, expected) in [("/small", SMALL), ("/binary", BINARY)] {
        let path = fixture.path(relative);
        set_mtime(&path, MTIME_MS);
        let answer = fixture.transfer(read_request_for(&fixture, relative), &[]);
        assert_eq!(answer.reply, Some(read_reply(&path, expected.len())), "{relative}");
        assert_eq!(answer.data, expected, "{relative}");
        assert_eq!(answer.chunks, 1, "{relative}");
        assert!(answer.rest.is_empty(), "{relative}");
    }
}

#[test]
fn read_spans_several_chunks_for_a_file_over_one_frame() {
    let fixture = Fixture::new();
    let answer = fixture.transfer(read_request_for(&fixture, "/multi"), &[]);
    assert_eq!(answer.reply, Some(read_reply(&fixture.path("/multi"), MULTI)));
    assert_eq!(answer.data, fs::read(fixture.path("/multi")).unwrap());
    assert_eq!(answer.data.len(), MULTI);
    assert!(answer.chunks > 1, "one chunk carried {}", answer.data.len());
}

#[test]
fn read_refuses_a_symlink_a_directory_a_missing_path_and_an_oversized_file() {
    let fixture = Fixture::new();
    for (relative, expected) in [
        ("/link", WireError::InvalidPath),
        ("/sub", WireError::NotFile),
        ("/missing", WireError::NotFound),
        ("/over", WireError::LimitExceeded),
    ] {
        let answer = fixture.transfer(read_request_for(&fixture, relative), &[]);
        assert_eq!(answer.reply, Some(Response::Error(expected)), "{relative}");
        // Not one byte of the refused entry may reach the caller.
        assert!(answer.data.is_empty(), "{relative} emitted bytes");
        assert_eq!(answer.chunks, 0, "{relative}");
    }
}

#[test]
fn write_publishes_the_exact_bytes_with_the_requested_mode() {
    let fixture = Fixture::new();
    // `0o666` is what the usual umask narrows to `0o644`, so an exact match
    // proves the mode is applied to the staged entry rather than requested at
    // its creation.
    let request = write_request_for(&fixture, "/written", 0o666, false, BINARY.len());
    let answer = fixture.transfer(request, &frames(BINARY));
    assert_eq!(
        answer.reply,
        Some(Response::File(FileResponse::Written {
            bytes_written: u32::try_from(BINARY.len()).unwrap(),
        }))
    );
    assert_eq!(fs::read(fixture.path("/written")).unwrap(), BINARY);
    assert_eq!(mode_of(&fixture.path("/written")), 0o666);
    assert!(temps(&fixture.root).is_empty(), "a temp entry was left behind");
}

#[test]
fn write_creates_missing_parents_and_replaces_previous_content() {
    let fixture = Fixture::new();
    // Without `parents` the missing chain is the caller's error, and nothing is
    // created for it.
    let request = write_request_for(&fixture, "/fresh/deep/file", 0o640, false, SMALL.len());
    let refused = fixture.transfer(request, &frames(SMALL));
    assert_eq!(refused.reply, Some(Response::Error(WireError::NotFound)));
    assert!(!fixture.path("/fresh").exists());

    let request = write_request_for(&fixture, "/fresh/deep/file", 0o640, true, SMALL.len());
    let answer = fixture.transfer(request, &frames(SMALL));
    assert_eq!(
        answer.reply,
        Some(Response::File(FileResponse::Written {
            bytes_written: u32::try_from(SMALL.len()).unwrap(),
        }))
    );
    assert_eq!(fs::read(fixture.path("/fresh/deep/file")).unwrap(), SMALL);
    assert_eq!(mode_of(&fixture.path("/fresh/deep/file")), 0o640);
    assert!(temps(&fixture.path("/fresh/deep")).is_empty());

    // Replacing an existing file leaves only the new bytes and no staged entry.
    let request = write_request_for(&fixture, "/small", 0o600, false, BINARY.len());
    let answer = fixture.transfer(request, &frames(BINARY));
    assert_eq!(
        answer.reply,
        Some(Response::File(FileResponse::Written {
            bytes_written: u32::try_from(BINARY.len()).unwrap(),
        }))
    );
    assert_eq!(fs::read(fixture.path("/small")).unwrap(), BINARY);
    assert_eq!(mode_of(&fixture.path("/small")), 0o600);
    assert!(temps(&fixture.root).is_empty(), "a temp entry was left behind");
}

#[test]
fn a_publish_failure_removes_its_staged_entry_and_leaves_the_target() {
    let fixture = Fixture::new();
    // Renaming the staged file over an existing directory is the one refusal
    // that happens after the temp entry exists, so its cleanup is what keeps the
    // workspace from keeping an orphan.
    let request = write_request_for(&fixture, "/sub", 0o600, false, SMALL.len());
    let answer = fixture.transfer(request, &frames(SMALL));
    assert_eq!(answer.reply, Some(Response::Error(WireError::Io)));
    assert!(fixture.path("/sub").is_dir(), "the target directory was replaced");
    assert!(temps(&fixture.root).is_empty(), "a temp entry was left behind");
}

#[test]
fn an_interrupted_write_leaves_the_target_unchanged() {
    let fixture = Fixture::new();
    let before = fs::read(fixture.path("/small")).unwrap();
    // Ten bytes declared, four sent: the stream ends inside the declaration, so
    // this is the keeper's protocol failure rather than a short file.
    let request = write_request_for(&fixture, "/small", 0o600, false, 10);
    let answer = fixture.transfer(request, &frames(b"four"));
    assert!(answer.broken, "an interrupted declaration was answered");
    assert_eq!(fs::read(fixture.path("/small")).unwrap(), before);
    assert!(temps(&fixture.root).is_empty(), "a temp entry was left behind");
}

#[test]
fn a_chunk_larger_than_its_declaration_is_a_protocol_failure() {
    let fixture = Fixture::new();
    let before = fs::read(fixture.path("/small")).unwrap();
    let request = write_request_for(&fixture, "/small", 0o600, false, 4);
    let answer = fixture.transfer(request, &frames(b"more than four"));
    assert!(answer.broken, "a chunk over its declaration was answered");
    assert_eq!(fs::read(fixture.path("/small")).unwrap(), before);
    assert!(temps(&fixture.root).is_empty(), "a temp entry was left behind");
}

#[test]
fn a_frame_over_the_chunk_limit_is_a_protocol_failure() {
    let fixture = Fixture::new();
    let before = fs::read(fixture.path("/small")).unwrap();
    let request = write_request_for(&fixture, "/small", 0o600, false, CHUNK_LIMIT + 1);
    let answer = fixture.transfer(request, &oversized_frame());
    assert!(answer.broken, "an over-limit frame was answered");
    assert_eq!(fs::read(fixture.path("/small")).unwrap(), before);
    assert!(temps(&fixture.root).is_empty(), "a temp entry was left behind");
}

#[test]
fn an_oversized_write_is_refused_after_its_bytes_are_consumed() {
    let fixture = Fixture::new();
    let before = fs::read(fixture.path("/small")).unwrap();
    let size = FILE_LIMIT as usize + 1;
    let mut payload = frames(&vec![0u8; size]);
    payload.extend(probe_frame());
    let request = write_request_for(&fixture, "/small", 0o600, false, size);
    let answer = fixture.transfer(request, &payload);
    assert_eq!(answer.reply, Some(Response::Error(WireError::LimitExceeded)));
    assert!(answer.data.is_empty());
    assert_eq!(fs::read(fixture.path("/small")).unwrap(), before);
    assert!(temps(&fixture.root).is_empty(), "a temp entry was left behind");
    // The declared bytes were consumed, so the next frame is a whole request.
    let mut rest = answer.rest.as_slice();
    assert_eq!(
        read_request(&mut rest).unwrap(),
        Request::Keeper(KeeperRequest::Probe)
    );
    assert!(rest.is_empty());
}

#[test]
fn keeper_consumes_a_refused_write_and_answers_the_next_request() {
    let mut helper = start_keeper();
    let mut stdin = helper.stdin.take().unwrap();
    let size = FILE_LIMIT + 1;
    write_request(
        &mut stdin,
        &Request::File(FileRequest::Write {
            path: "/workspace/refused".into(),
            mode: 0o600,
            parents: false,
            size: u32::try_from(size).unwrap(),
        }),
    )
    .unwrap();
    stdin
        .write_all(&frames(&vec![0u8; usize::try_from(size).unwrap()]))
        .unwrap();
    write_request(&mut stdin, &Request::Keeper(KeeperRequest::Probe)).unwrap();
    drop(stdin);

    let output = helper.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", output.status);
    let mut reply = output.stdout.as_slice();
    assert_eq!(
        read_response(&mut reply).unwrap(),
        Response::Error(WireError::LimitExceeded)
    );
    assert_eq!(
        read_response(&mut reply).unwrap(),
        Response::Keeper(KeeperResponse {
            protocol: PROTOCOL_VERSION
        })
    );
    assert!(reply.is_empty(), "keeper emitted trailing bytes");
}

#[test]
fn keeper_fails_the_session_when_a_write_ends_before_its_declaration() {
    let mut helper = start_keeper();
    let mut stdin = helper.stdin.take().unwrap();
    write_request(
        &mut stdin,
        &Request::File(FileRequest::Write {
            path: "/workspace/truncated".into(),
            mode: 0o600,
            parents: false,
            size: 10,
        }),
    )
    .unwrap();
    write_chunk(&mut stdin, b"four").unwrap();
    drop(stdin);

    // Answering would report bytes that never arrived, so the session fails.
    let output = helper.wait_with_output().unwrap();
    assert!(!output.status.success(), "{}", output.status);
    assert!(output.stdout.is_empty(), "a failed write was answered");
}
