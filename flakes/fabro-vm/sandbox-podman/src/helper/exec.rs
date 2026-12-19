//! Guest-side execution of one typed request.
//!
//! The child is the only thing that ever sees the request: argv, environment,
//! working directory, and staged stdin are applied at spawn. The request
//! environment overlays the baseline the helper inherited from the image and
//! container, and is never assigned to the helper process itself. Workload
//! stdout and stderr are captured under a fixed budget and framed on their own
//! tags, so the terminal status frame is the only place a driver learns how the
//! child ended.

use crate::helper_wire::{
    self, CHUNK_LIMIT, ExecRequest, ExecResponse, Response, Stream, WireError,
};
use std::io::{self, ErrorKind, Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Capture budget per workload stream, from the design's data budget. Once a
/// stream fills, the helper keeps reading and discarding it so a child that
/// writes more than the budget never blocks on a full pipe.
pub const CAPTURE_LIMIT: usize = 128 * 1024;

/// How often a running child's exit is re-checked. The helper has no async
/// runtime, so the request's deadline is observed by polling.
const EXIT_POLL: Duration = Duration::from_millis(5);

/// Run one workload for `request`, frame its streams on `output`, and return
/// the terminal status for the keeper to write last. `input` supplies exactly
/// `request.stdin_len` bytes of data chunks, staged before the child starts.
///
/// A request without an executable is a typed error rather than a spawn
/// attempt, so the keeper can keep serving the session.
pub fn run(
    request: &ExecRequest,
    input: &mut impl Read,
    output: &mut impl Write,
) -> io::Result<Response> {
    // Staged stdin is consumed before the request is judged, so a rejected
    // request still leaves the stream positioned at the next request frame.
    let stdin = staged_stdin(input, request.stdin_len)?;
    let Some(executable) = request.argv.first() else {
        return Ok(Response::Error(WireError::InvalidRequest));
    };
    let mut child = spawn(executable, request)?;
    let started = Instant::now();

    // All three pipes are served while the status is awaited: a child writing
    // past a pipe buffer cannot deadlock the helper, and a child that never
    // reads its stdin cannot hold a staged write.
    let (status, timed_out, (stdout, stdout_truncated), (stderr, stderr_truncated)) =
        thread::scope(|scope| -> io::Result<_> {
            let stdin_pipe = child.stdin.take().ok_or_else(missing_pipe)?;
            let stdout_pipe = child.stdout.take().ok_or_else(missing_pipe)?;
            let stderr_pipe = child.stderr.take().ok_or_else(missing_pipe)?;
            let write = scope.spawn(move || write_stdin(stdin_pipe, &stdin));
            let stdout_task = scope.spawn(move || capture(stdout_pipe));
            let stderr_task = scope.spawn(move || capture(stderr_pipe));
            let (status, timed_out) = wait_for_exit(&mut child, request.timeout_ms)?;
            let stdout = join(stdout_task)?;
            let stderr = join(stderr_task)?;
            join(write)?;
            Ok((status, timed_out, stdout, stderr))
        })?;

    for (stream, bytes) in [(Stream::Stdout, &stdout), (Stream::Stderr, &stderr)] {
        for chunk in bytes.chunks(CHUNK_LIMIT) {
            helper_wire::write_stream_chunk(output, stream, chunk)?;
        }
    }
    Ok(Response::Exec(ExecResponse {
        exit_code: exit_code(status),
        duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        timed_out,
        stdout_truncated,
        stderr_truncated,
    }))
}

/// Spawn `executable` with the request's arguments and working directory. The
/// child keeps the helper's inherited environment -- the image and container
/// baseline -- and the request's entries overlay it, which is the design's
/// "request env over session env and the image baseline".
fn spawn(executable: &str, request: &ExecRequest) -> io::Result<Child> {
    let mut command = Command::new(executable);
    command
        .args(&request.argv[1..])
        .envs(request.env.iter().map(|(key, value)| (key, value)))
        .current_dir(&request.workdir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Its own process group, so the deadline kill also reaches descendants.
        command.process_group(0);
    }
    command.spawn()
}

/// Read the declared number of stdin bytes from the request's data chunks.
/// A peer that sends more or fewer bytes than it declared has desynchronized
/// the session, which is a protocol failure rather than a short write.
fn staged_stdin(input: &mut impl Read, declared: u32) -> io::Result<Vec<u8>> {
    let mut remaining = usize::try_from(declared).unwrap_or(usize::MAX);
    let mut staged = Vec::new();
    while remaining > 0 {
        let chunk = helper_wire::read_chunk(input)?;
        if chunk.len() > remaining {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "stdin data chunk exceeds the declared length",
            ));
        }
        remaining -= chunk.len();
        staged.extend_from_slice(&chunk);
    }
    Ok(staged)
}

fn write_stdin(mut pipe: impl Write, stdin: &[u8]) -> io::Result<()> {
    match pipe.write_all(stdin) {
        // A child that closed stdin before reading it has simply finished.
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(()),
        other => other,
    }
}

/// Capture one workload stream, then keep draining it so the child is never
/// blocked on a full pipe after the budget is spent.
fn capture(mut pipe: impl Read) -> io::Result<(Vec<u8>, bool)> {
    let mut buffer = vec![0; CHUNK_LIMIT];
    let mut captured = Vec::new();
    let mut truncated = false;
    loop {
        match pipe.read(&mut buffer) {
            Ok(0) => return Ok((captured, truncated)),
            Ok(read) => {
                let room = CAPTURE_LIMIT.saturating_sub(captured.len());
                let taken = read.min(room);
                captured.extend_from_slice(&buffer[..taken]);
                truncated |= taken < read;
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

/// Wait for the child, terminating it (and on Linux its process group) once
/// `timeout_ms` elapses. A zero timeout is no helper-side deadline; the
/// adapter always supplies its bounded default.
fn wait_for_exit(child: &mut Child, timeout_ms: u32) -> io::Result<(ExitStatus, bool)> {
    let budget = Duration::from_millis(u64::from(timeout_ms));
    let deadline = (!budget.is_zero()).then(|| Instant::now() + budget);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok((status, false));
        }
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            terminate(child);
            return Ok((child.wait()?, true));
        }
        thread::sleep(EXIT_POLL);
    }
}

#[cfg(target_os = "linux")]
fn terminate(child: &mut Child) {
    // A negative pid signals the group `process_group(0)` gave the child, so
    // descendants die with it. An error only means the group is already gone.
    // SAFETY: `kill` takes integer arguments and touches no memory of ours.
    unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
    // The direct kill covers a child that died before it joined that group; a
    // reported error just means it is already gone.
    let _ = child.kill();
}

#[cfg(not(target_os = "linux"))]
fn terminate(child: &mut Child) {
    let _ = child.kill();
}

/// The child's status in shell convention: a signal death is `128 + signal`,
/// which the contract treats as an ordinary nonzero workload exit.
fn exit_code(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return 128 + signal;
    }
    status.code().unwrap_or(1)
}

fn join<T>(handle: thread::ScopedJoinHandle<'_, io::Result<T>>) -> io::Result<T> {
    handle.join().map_err(|_| other("a workload pipe task panicked"))?
}

fn missing_pipe() -> io::Error {
    other("a workload stdio pipe is missing")
}

fn other(reason: &str) -> io::Error {
    io::Error::other(reason)
}
