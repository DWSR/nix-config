//! Guest exec, driven end to end through the fixed helper binary: one keeper
//! process per test, framed requests in, framed workload streams and terminal
//! status out. The helper's own environment deliberately carries a marker and a
//! `PATH` that stand in for the image baseline, so the environment tests can
//! tell the inherited baseline, the request overlay, and the helper process's
//! own environment apart.

use sandbox_podman::helper::exec::CAPTURE_LIMIT;
use sandbox_podman::helper_wire::{
    CHUNK_LIMIT, ExecRequest, ExecResponse, KeeperRequest, KeeperResponse, PROTOCOL_VERSION, Request,
    Response, Stream, WireError, write_chunk, write_request,
};
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const DEFAULT_TIMEOUT_MS: u32 = 10_000;

/// A variable only the helper process is given, standing in for the image's
/// `Env` baseline (`image.nix`). It must reach the child untouched unless the
/// request overlays it, and it must survive an exec that overlays it.
const BASELINE_MARKER: &str = "helper environment marker";

enum Reply {
    Stream(Stream, Vec<u8>),
    Message(Response),
}

struct Exec {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    status: ExecResponse,
}

struct Helper {
    process: Child,
    input: ChildStdin,
    output: ChildStdout,
}

impl Helper {
    fn start() -> Self {
        let mut process = Command::new(env!("CARGO_BIN_EXE_sandbox-helper"))
            .arg("keeper")
            .env_clear()
            .env("SANDBOX_HELPER_ONLY", BASELINE_MARKER)
            .env("PATH", host_path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = process.stdin.take().unwrap();
        let output = process.stdout.take().unwrap();
        Self {
            process,
            input,
            output,
        }
    }

    fn send(&mut self, request: &Request, stdin: &[u8]) {
        write_request(&mut self.input, request).unwrap();
        for chunk in stdin.chunks(CHUNK_LIMIT) {
            write_chunk(&mut self.input, chunk).unwrap();
        }
        self.input.flush().unwrap();
    }

    fn reply(&mut self) -> Reply {
        read_reply(&mut self.output)
    }

    fn probe(&mut self) -> Response {
        self.send(&Request::Keeper(KeeperRequest::Probe), &[]);
        match self.reply() {
            Reply::Message(response) => response,
            Reply::Stream(_, _) => panic!("the keeper answered a probe with workload output"),
        }
    }

    fn exec(&mut self, request: &ExecRequest, stdin: &[u8]) -> Exec {
        self.send(&Request::Exec(request.clone()), stdin);
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        loop {
            match self.reply() {
                Reply::Stream(Stream::Stdout, bytes) => stdout.extend_from_slice(&bytes),
                Reply::Stream(Stream::Stderr, bytes) => stderr.extend_from_slice(&bytes),
                Reply::Message(Response::Exec(status)) => {
                    return Exec {
                        stdout,
                        stderr,
                        status,
                    };
                }
                Reply::Message(other) => panic!("the workload answered with {other:?}"),
            }
        }
    }

    /// Close the request pipe and report how the helper ended.
    fn finished(mut self) -> (ExitStatus, Vec<u8>) {
        drop(self.input);
        let status = self.process.wait().unwrap();
        let mut written = Vec::new();
        self.output.read_to_end(&mut written).unwrap();
        (status, written)
    }
}

fn read_reply(input: &mut impl Read) -> Reply {
    let mut header = [0u8; 5];
    input.read_exact(&mut header).unwrap();
    let length = u32::from_be_bytes([header[1], header[2], header[3], header[4]]);
    let mut payload = vec![0; length as usize];
    input.read_exact(&mut payload).unwrap();
    match header[0] {
        1 => Reply::Message(serde_json::from_slice(&payload).unwrap()),
        3 => Reply::Stream(Stream::Stdout, payload),
        4 => Reply::Stream(Stream::Stderr, payload),
        tag => panic!("the helper framed an unknown tag {tag}"),
    }
}

/// The test's own `PATH`: the child tools (`cat`, `dd`) are resolved from it,
/// and it is set on the helper process so it also stands in for the image
/// baseline the workload inherits.
fn host_path() -> String {
    std::env::var("PATH").expect("the test environment needs a PATH")
}

fn exec_request(
    argv: &[&str],
    env: &[(&str, &str)],
    workdir: &str,
    stdin_len: u32,
    timeout_ms: u32,
) -> ExecRequest {
    ExecRequest {
        argv: argv.iter().copied().map(str::to_string).collect(),
        env: env
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect(),
        workdir: workdir.to_string(),
        stdin_len,
        timeout_ms,
    }
}

/// One `sh` workload with the request environment a real driver would supply.
fn script(source: &str) -> ExecRequest {
    let path = host_path();
    exec_request(
        &["/bin/sh", "-c", source],
        &[("PATH", path.as_str())],
        "/",
        0,
        DEFAULT_TIMEOUT_MS,
    )
}

#[test]
fn workload_streams_arrive_as_distinct_frames_before_the_terminal_status() {
    let mut helper = Helper::start();
    let result = helper.exec(&script("printf out; printf err >&2"), &[]);
    assert_eq!(result.stdout, b"out");
    assert_eq!(result.stderr, b"err");
    assert_eq!(result.status.exit_code, 0);
    assert!(!result.status.timed_out);
    assert!(!result.status.stdout_truncated);
    assert!(!result.status.stderr_truncated);
    // A probe answered after the terminal status proves the keeper framed it
    // last and stayed in sync.
    assert_eq!(
        helper.probe(),
        Response::Keeper(KeeperResponse {
            protocol: PROTOCOL_VERSION
        })
    );
}

#[test]
fn every_normal_exit_status_round_trips_including_125_to_127() {
    let mut helper = Helper::start();
    for code in [0, 1, 125, 126, 127] {
        // An error frame instead of a status would panic in `exec`.
        let result = helper.exec(&script(&format!("exit {code}")), &[]);
        assert_eq!(result.status.exit_code, code, "exit {code}");
        assert!(!result.status.timed_out, "exit {code}");
        assert!(result.stdout.is_empty(), "exit {code}");
        assert!(result.stderr.is_empty(), "exit {code}");
    }
}

#[test]
fn a_signal_terminated_child_is_an_ordinary_nonzero_status() {
    let mut helper = Helper::start();
    let result = helper.exec(&script("kill -TERM $$"), &[]);
    assert_eq!(result.status.exit_code, 128 + 15);
    assert!(!result.status.timed_out);
}

#[test]
fn the_request_environment_overlays_the_inherited_baseline() {
    let mut helper = Helper::start();
    // `SANDBOX_HELPER_ONLY` and `PATH` are on the helper process only, standing
    // in for the image's `Env` baseline.
    let probe = r#"printf '%s|%s|%s' "${SANDBOX_HELPER_ONLY-unset}" "${PATH-unset}" "${FOO-unset}""#;
    let request = exec_request(
        &["/bin/sh", "-c", probe],
        &[("SANDBOX_HELPER_ONLY", "overlaid"), ("FOO", "bar")],
        "/",
        0,
        DEFAULT_TIMEOUT_MS,
    );
    let result = helper.exec(&request, &[]);
    let seen = String::from_utf8(result.stdout).unwrap();
    let fields: Vec<&str> = seen.split('|').collect();
    assert_eq!(
        fields[0], "overlaid",
        "an unoverlaid request entry must win over the baseline"
    );
    assert_eq!(fields[1], host_path(), "the baseline PATH did not reach the child");
    assert_eq!(fields[2], "bar", "the request environment reached the child");

    // A second exec without that entry sees the pristine baseline again, so the
    // request environment was never assigned to the helper process.
    let bare = exec_request(&["/bin/sh", "-c", probe], &[], "/", 0, DEFAULT_TIMEOUT_MS);
    let result = helper.exec(&bare, &[]);
    let seen = String::from_utf8(result.stdout).unwrap();
    let fields: Vec<&str> = seen.split('|').collect();
    assert_eq!(
        fields[0], BASELINE_MARKER,
        "the previous request environment leaked into the helper process"
    );
    assert_eq!(fields[1], host_path(), "the baseline PATH did not reach the child");
    assert_eq!(fields[2], "unset", "the previous request environment reached the child");
}

#[test]
fn the_child_runs_in_the_requested_workdir() {
    let directory =
        std::env::temp_dir().join(format!("sandbox-exec-workdir-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let directory = directory.canonicalize().unwrap();
    let path = host_path();
    let request = exec_request(
        &["/bin/sh", "-c", "pwd"],
        &[("PATH", path.as_str())],
        directory.to_str().unwrap(),
        0,
        DEFAULT_TIMEOUT_MS,
    );

    let mut helper = Helper::start();
    let result = helper.exec(&request, &[]);
    std::fs::remove_dir(&directory).unwrap();
    assert_eq!(
        String::from_utf8(result.stdout).unwrap().trim_end(),
        directory.to_str().unwrap()
    );
}

#[test]
fn staged_stdin_reaches_the_child_unchanged() {
    let mut helper = Helper::start();
    let stdin: Vec<u8> = (0..=255).collect();
    let path = host_path();
    let request = exec_request(
        &["cat"],
        &[("PATH", path.as_str())],
        "/",
        stdin.len() as u32,
        DEFAULT_TIMEOUT_MS,
    );
    let result = helper.exec(&request, &stdin);
    assert_eq!(result.stdout, stdin);
    assert_eq!(result.status.exit_code, 0);

    // A child that exits without reading stdin is not a failure either.
    let request = exec_request(
        &["/bin/sh", "-c", "exit 0"],
        &[("PATH", path.as_str())],
        "/",
        3,
        DEFAULT_TIMEOUT_MS,
    );
    let result = helper.exec(&request, b"abc");
    assert_eq!(result.status.exit_code, 0);
    assert!(result.stdout.is_empty());
}

#[test]
fn capture_is_bounded_per_stream_and_the_helper_keeps_draining() {
    assert_eq!(CAPTURE_LIMIT, 128 * 1024, "the design's capture budget");
    let mut helper = Helper::start();
    let result = helper.exec(
        &script("dd if=/dev/zero bs=1024 count=300\ndd if=/dev/zero bs=1024 count=300 1>&2"),
        &[],
    );
    assert_eq!(result.stdout.len(), CAPTURE_LIMIT);
    assert_eq!(result.stderr.len(), CAPTURE_LIMIT);
    assert!(result.status.stdout_truncated);
    assert!(result.status.stderr_truncated);
    assert_eq!(result.status.exit_code, 0);
    assert!(!result.status.timed_out);
}

#[test]
fn an_empty_argv_is_a_typed_error_and_the_keeper_keeps_serving() {
    // The declared stdin is consumed before the request is judged, so the
    // stream is left at the next request frame whether or not bytes were staged.
    for (stdin_len, stdin) in [(0u32, &b""[..]), (3, &b"abc"[..])] {
        let mut helper = Helper::start();
        helper.send(
            &Request::Exec(exec_request(&[], &[], "/", stdin_len, DEFAULT_TIMEOUT_MS)),
            stdin,
        );
        match helper.reply() {
            Reply::Message(response) => {
                assert_eq!(response, Response::Error(WireError::InvalidRequest))
            }
            Reply::Stream(_, _) => panic!("an empty argv produced workload output"),
        }
        assert_eq!(
            helper.probe(),
            Response::Keeper(KeeperResponse {
                protocol: PROTOCOL_VERSION
            }),
            "the keeper lost the stream after a {stdin_len}-byte empty-argv request"
        );
    }
}

#[test]
fn a_stdin_length_mismatch_is_a_protocol_failure() {
    // More staged bytes than the request declared.
    let mut helper = Helper::start();
    helper.send(
        &Request::Exec(exec_request(&["cat"], &[], "/", 1, DEFAULT_TIMEOUT_MS)),
        b"ab",
    );
    let (status, written) = helper.finished();
    assert!(!status.success());
    assert!(written.is_empty(), "the helper reported a workload");

    // Fewer staged bytes than the request declared.
    let mut helper = Helper::start();
    helper.send(
        &Request::Exec(exec_request(&["cat"], &[], "/", 4, DEFAULT_TIMEOUT_MS)),
        b"ab",
    );
    let (status, written) = helper.finished();
    assert!(!status.success());
    assert!(written.is_empty(), "the helper reported a workload");
}

#[test]
fn a_child_that_outlives_the_deadline_is_terminated_and_reported() {
    let path = host_path();
    let request = exec_request(
        &["sleep", "30"],
        &[("PATH", path.as_str())],
        "/",
        0,
        300,
    );
    let mut helper = Helper::start();
    let started = Instant::now();
    let result = helper.exec(&request, &[]);
    let elapsed = started.elapsed();
    assert!(result.status.timed_out);
    assert_eq!(result.status.exit_code, 128 + 9);
    assert!(
        elapsed < Duration::from_secs(10),
        "the helper waited for the child's natural lifetime: {elapsed:?}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn the_child_cannot_see_the_helper_reporting_stream() {
    use std::os::unix::io::AsRawFd;

    let mut helper = Helper::start();
    // Fds 0-2 are printed with an unredirected stdout so `/proc/self` in
    // `readlink` reports the descriptors the workload was given; higher
    // numbers are probed for leaks and only named when they exist.
    let source = "readlink /proc/self/fd/0 /proc/self/fd/1 /proc/self/fd/2\n\
                  for n in 3 4 5 6 7 8 9; do\n\
                  readlink /proc/self/fd/$n >/dev/null 2>&1 || continue\n\
                  printf 'leaked fd %s\\n' \"$n\"\n\
                  done";
    let result = helper.exec(&script(source), &[]);
    assert_eq!(result.status.exit_code, 0, "{}", result.status.exit_code);
    let targets: Vec<&str> = std::str::from_utf8(&result.stdout).unwrap().lines().collect();
    assert_eq!(
        targets.len(),
        3,
        "the child holds descriptors beyond 0-2: {targets:?}"
    );
    let reporting = [
        fd_target(helper.input.as_raw_fd()),
        fd_target(helper.output.as_raw_fd()),
    ];
    let mut seen = Vec::new();
    for target in &targets {
        assert!(target.starts_with("pipe:["), "unexpected descriptor {target}");
        assert!(
            !reporting.iter().any(|pipe| pipe == target),
            "the child inherited the helper reporting pipe {target}"
        );
        assert!(!seen.contains(target), "two descriptors of the child coincide");
        seen.push(*target);
    }
}

#[cfg(target_os = "linux")]
fn fd_target(fd: std::os::unix::io::RawFd) -> String {
    std::fs::read_link(format!("/proc/self/fd/{fd}"))
        .unwrap()
        .to_string_lossy()
        .into_owned()
}
