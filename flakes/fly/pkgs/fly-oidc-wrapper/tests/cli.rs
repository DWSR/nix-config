use std::env;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

static NEXT_SOCKET: AtomicU64 = AtomicU64::new(0);

struct TestSocket {
    dir: PathBuf,
    path: PathBuf,
}

impl TestSocket {
    fn new() -> Self {
        let id = NEXT_SOCKET.fetch_add(1, Ordering::Relaxed);
        let dir =
            env::temp_dir().join(format!("fly-oidc-wrapper-test-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create test socket directory");
        let path = dir.join("api.sock");
        Self { dir, path }
    }

    fn listener(&self) -> UnixListener {
        let listener = UnixListener::bind(&self.path).expect("bind test UDS");
        listener
            .set_nonblocking(true)
            .expect("set test listener nonblocking");
        listener
    }
}

impl Drop for TestSocket {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn http_response(status: &str, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn spawn_server(listener: UnixListener, response: String) -> JoinHandle<String> {
    thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        let (mut stream, _) = loop {
            match listener.accept() {
                Ok(connection) => break connection,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(
                        Instant::now() < deadline,
                        "timed out waiting for wrapper connection"
                    );
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("failed to accept test connection: {error}"),
            }
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("set test read timeout");
        let request = read_request(&mut stream);
        stream
            .write_all(response.as_bytes())
            .expect("write test response");
        request
    })
}

fn read_request(stream: &mut UnixStream) -> String {
    let mut data = Vec::new();
    let mut buffer = [0u8; 4096];
    let mut header_end = None;
    let mut content_length = 0usize;
    loop {
        let read = stream.read(&mut buffer).expect("read test request");
        if read == 0 {
            break;
        }
        data.extend_from_slice(&buffer[..read]);
        if header_end.is_none() {
            if let Some(index) = data.windows(4).position(|window| window == b"\r\n\r\n") {
                header_end = Some(index + 4);
                let head = String::from_utf8_lossy(&data[..index]);
                for line in head.split("\r\n") {
                    if let Some((name, value)) = line.split_once(':') {
                        if name.eq_ignore_ascii_case("content-length") {
                            content_length = value.trim().parse().expect("parse content length");
                        }
                    }
                }
            }
        }
        if let Some(end) = header_end {
            if data.len() >= end + content_length {
                break;
            }
        }
    }
    String::from_utf8_lossy(&data).into_owned()
}

fn run_wrapper(socket: &Path, audience: Option<&str>, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fly-oidc-wrapper"));
    command.env("FLY_OIDC_SOCKET", socket);
    match audience {
        Some(value) => {
            command.env("FLY_OIDC_AUDIENCE", value);
        }
        None => {
            command.env_remove("FLY_OIDC_AUDIENCE");
        }
    }
    command.env_remove("FLY_OIDC_TEST_TOKEN");
    command.args(args);
    command.output().expect("run fly-oidc-wrapper")
}

#[test]
fn injects_token_and_passes_command_arguments() {
    let socket = TestSocket::new();
    let server = spawn_server(
        socket.listener(),
        http_response("200 OK", "Content-Type: text/plain\r\n", "fake.jwt.token\n"),
    );
    let output = run_wrapper(
        &socket.path,
        Some("https://tailscale.example/aud"),
        &["FLY_OIDC_TEST_TOKEN", "env", "ARG_PROBE=forwarded"],
    );
    let request = server.join().expect("server thread");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout
            .lines()
            .any(|line| line == "FLY_OIDC_TEST_TOKEN=fake.jwt.token"),
        "{stdout}"
    );
    assert!(
        stdout.lines().any(|line| line == "ARG_PROBE=forwarded"),
        "{stdout}"
    );
    assert!(
        request.starts_with("POST /v1/tokens/oidc HTTP/1.1\r\n"),
        "{request:?}"
    );
    assert!(
        request.ends_with("\r\n\r\n{\"aud\":\"https://tailscale.example/aud\"}"),
        "{request:?}"
    );
}

#[test]
fn uses_default_audience_and_decodes_chunked_response() {
    let socket = TestSocket::new();
    let response =
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\nd\r\nchunked.token\r\n0\r\n\r\n"
            .to_string();
    let server = spawn_server(socket.listener(), response);
    let output = run_wrapper(&socket.path, None, &["FLY_OIDC_TEST_TOKEN", "env"]);
    let request = server.join().expect("server thread");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout
            .lines()
            .any(|line| line == "FLY_OIDC_TEST_TOKEN=chunked.token"),
        "{stdout}"
    );
    assert!(request.ends_with("\r\n\r\n{}"), "{request:?}");
}

#[test]
fn fails_when_uds_connect_fails() {
    let socket = TestSocket::new();
    let output = run_wrapper(&socket.path, None, &["FLY_OIDC_TEST_TOKEN", "env"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("failed to connect to Fly UDS"), "{stderr}");
    assert!(stderr.contains("api.sock"), "{stderr}");
}

#[test]
fn reports_http_error_status_and_body() {
    let socket = TestSocket::new();
    let server = spawn_server(
        socket.listener(),
        http_response(
            "500 Internal Server Error",
            "Content-Type: text/plain\r\n",
            "denied\n",
        ),
    );
    let output = run_wrapper(&socket.path, None, &["FLY_OIDC_TEST_TOKEN", "env"]);
    let _ = server.join().expect("server thread");

    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("HTTP status 500"), "{stderr}");
    assert!(stderr.contains("denied"), "{stderr}");
}

#[test]
fn exits_usage_error_without_two_arguments() {
    let output = Command::new(env!("CARGO_BIN_EXE_fly-oidc-wrapper"))
        .output()
        .expect("run fly-oidc-wrapper");
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("usage: fly-oidc-wrapper"));
}
