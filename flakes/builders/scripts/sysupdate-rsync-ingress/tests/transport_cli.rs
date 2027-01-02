use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_sysupdate-rsync-ingress");
const SELF_ID: &str = "nSelf123";
const PEER_ID: &str = "nPeer456";

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "sysupdate-rsync-ingress-transport-cli-{label}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn status_bytes(self_ip: &str, peer_id: &str, peer_ip: &str, online: bool) -> String {
    format!(
        r#"{{
            "BackendState":"Running",
            "TUN":true,
            "TailscaleIPs":["{self_ip}","fd7a:115c:a1e0::1"],
            "Self":{{"ID":"{SELF_ID}","TailscaleIPs":["{self_ip}","fd7a:115c:a1e0::1"]}},
            "Peer":{{
                "nodekey:peer":{{"ID":"{peer_id}","TailscaleIPs":["{peer_ip}","fd7a:115c:a1e0::2"],"Online":{online}}}
            }}
        }}"#
    )
}

fn fake_tailscale(dir: &TestDir, status: &str, exit_code: i32) -> PathBuf {
    let status_path = dir.join("status.json");
    fs::write(&status_path, status).unwrap();
    let program = dir.join("tailscale");
    fs::write(
        &program,
        format!(
            "#!/bin/sh\nif [ \"$1 $2\" != \"status --json\" ]; then exit 64; fi\ncat \"{}\" || exit 65\nexit {exit_code}\n",
            status_path.display()
        ),
    )
    .unwrap();
    let mut permissions = fs::metadata(&program).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&program, permissions).unwrap();
    program
}

fn connect_args(program: &Path, peer_ip: &str, port: u16, purpose: &str) -> Vec<String> {
    vec![
        "connect".to_owned(),
        "--tailscale".to_owned(),
        program.to_str().unwrap().to_owned(),
        "--peer-id".to_owned(),
        PEER_ID.to_owned(),
        "--peer-ipv4".to_owned(),
        peer_ip.to_owned(),
        "--port".to_owned(),
        port.to_string(),
        "--purpose".to_owned(),
        purpose.to_owned(),
    ]
}

fn run_connect(args: &[String]) -> std::process::Output {
    Command::new(BIN)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run sysupdate-rsync-ingress connect")
}

fn assert_refused(output: &std::process::Output) {
    assert!(!output.status.success(), "connect unexpectedly succeeded");
    assert!(
        output.stdout.is_empty(),
        "refusal must not hand a stream to rsync: {:?}",
        output.stdout
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("refusing connection"),
        "refusal was not actionable: {stderr}"
    );
}

fn assert_no_connection(listener: &TcpListener) {
    std::thread::sleep(Duration::from_millis(50));
    match listener.accept() {
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
        other => panic!("connect opened an unexpected fallback connection: {other:?}"),
    }
}

#[test]
fn connect_reports_refusal_for_missing_or_untrusted_peer_without_a_stream() {
    let dir = TestDir::new("peer");
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();

    let missing = fake_tailscale(
        &dir,
        &status_bytes("127.0.0.1", "nOtherPeer", "127.0.0.1", true),
        0,
    );
    for purpose in ["upload", "receipt"] {
        let output = run_connect(&connect_args(&missing, "127.0.0.1", port, purpose));
        assert_refused(&output);
    }
    assert_no_connection(&listener);

    let untrusted = fake_tailscale(
        &dir,
        &status_bytes("127.0.0.1", PEER_ID, "127.0.0.2", true),
        0,
    );
    let output = run_connect(&connect_args(&untrusted, "127.0.0.1", port, "upload"));
    assert_refused(&output);
    assert_no_connection(&listener);
}

#[test]
fn connect_reports_refusal_for_missing_local_interface_with_competing_route() {
    let dir = TestDir::new("interface");
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let probe = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let (accepted, _) = listener.accept().unwrap();
    drop(accepted);
    drop(probe);
    listener.set_nonblocking(true).unwrap();

    let program = fake_tailscale(
        &dir,
        &status_bytes("192.0.2.254", PEER_ID, "127.0.0.1", true),
        0,
    );
    for purpose in ["upload", "receipt"] {
        let output = run_connect(&connect_args(&program, "127.0.0.1", port, purpose));
        assert_refused(&output);
    }
    assert_no_connection(&listener);
}

#[test]
fn connect_reports_refusal_when_tailscale_status_fails() {
    let dir = TestDir::new("status");
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();

    let failing = fake_tailscale(
        &dir,
        &status_bytes("127.0.0.1", PEER_ID, "127.0.0.1", true),
        7,
    );
    let output = run_connect(&connect_args(&failing, "127.0.0.1", port, "upload"));
    assert_refused(&output);
    assert_no_connection(&listener);

    let output = run_connect(&connect_args(
        Path::new("/nonexistent/tailscale"),
        "127.0.0.1",
        port,
        "receipt",
    ));
    assert_refused(&output);
    assert_no_connection(&listener);
}

#[test]
fn connect_bridges_the_pinned_peer_stream() {
    let dir = TestDir::new("bridge");
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let program = fake_tailscale(
        &dir,
        &status_bytes("127.0.0.1", PEER_ID, "127.0.0.1", true),
        0,
    );

    let mut child = Command::new(BIN)
        .args(connect_args(&program, "127.0.0.1", port, "upload"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"ping").unwrap();

    listener.set_nonblocking(true).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut server = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if let Some(status) = child.try_wait().unwrap() {
                    panic!("connect exited before opening the stream: {status}");
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "connect did not open the stream within the deadline"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("accept failed: {error}"),
        }
    };
    server.set_nonblocking(false).unwrap();
    let mut received = [0u8; 4];
    server.read_exact(&mut received).unwrap();
    assert_eq!(&received, b"ping");
    // Binary payload without a newline: stdout must not stay line-buffered
    // while stdin is still open, or a real rsync peer would deadlock.
    server.write_all(b"pong").unwrap();

    let mut child_stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut reply = [0u8; 4];
        if child_stdout.read_exact(&mut reply).is_ok() {
            let _ = tx.send(reply);
        }
    });
    let reply = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("connect did not forward the binary reply before stdin closed");
    assert_eq!(&reply, b"pong");

    drop(stdin);
    drop(server);
    let mut stderr_text = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        let _ = stderr.read_to_string(&mut stderr_text);
    }
    let status = child.wait().unwrap();
    assert!(status.success(), "connect failed: {stderr_text}");
}

#[test]
fn help_documents_the_connect_helper() {
    let output = Command::new(BIN).arg("--help").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    for needle in ["connect", "--peer-id", "--peer-ipv4", "--purpose"] {
        assert!(stdout.contains(needle), "help missing {needle}: {stdout}");
    }
}
