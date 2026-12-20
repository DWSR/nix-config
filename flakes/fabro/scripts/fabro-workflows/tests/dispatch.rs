use fabro_workflows::dispatch::failure_message;
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_fabro-workflows");

fn temp_dir() -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "fabro-workflows-dispatch-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(path.join(".git")).unwrap();
    path
}

#[test]
fn failure_message_formats_stage_and_detail_cases() {
    assert_eq!(
        failure_message("scan (scan)", "boom"),
        "scan (scan) failed: boom"
    );
    let message = failure_message("scan (scan)", "");
    assert!(message.contains("scan (scan) failed; inspect"));
    assert!(message.contains(".git/dispatch-queue.json"));
    let message = failure_message("", "");
    assert!(message.contains("did not report itself"));
}

#[test]
fn stage_fail_uses_marker_and_recorded_error() {
    let root = temp_dir();
    fs::write(
        root.join(".git/dispatch-failed-stage"),
        "match (match dispatch rules)",
    )
    .unwrap();
    fs::write(
        root.join(".git/dispatch-failure.json"),
        json!({"stage": "match (match dispatch rules)", "error": "ambiguous labels"}).to_string(),
    )
    .unwrap();
    let mut child = Command::new(BIN)
        .args(["dispatch-stage", "fail"])
        .current_dir(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.as_mut().unwrap().write_all(b"").unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("dispatch: match (match dispatch rules) failed: ambiguous labels"));
}

struct TestServer {
    base: String,
    calls: Arc<Mutex<Vec<(String, String, Value)>>>,
    handle: Option<JoinHandle<()>>,
}

impl TestServer {
    fn start<F>(expected: usize, responder: F) -> Self
    where
        F: Fn(&str, &str, &Value) -> (u16, Value) + Send + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let calls: Arc<Mutex<Vec<(String, String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
        let calls_clone = calls.clone();
        let handle = std::thread::spawn(move || {
            for _ in 0..expected {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 4096];
                let header_end;
                loop {
                    let read = stream.read(&mut chunk).unwrap();
                    if read == 0 {
                        return;
                    }
                    buffer.extend_from_slice(&chunk[..read]);
                    if let Some(index) = buffer.windows(4).position(|window| window == b"\r\n\r\n")
                    {
                        header_end = index + 4;
                        break;
                    }
                }
                let header_text = String::from_utf8_lossy(&buffer[..header_end]).to_string();
                let content_length = header_text
                    .lines()
                    .find_map(|line| {
                        let lower = line.to_lowercase();
                        lower
                            .strip_prefix("content-length:")
                            .and_then(|value| value.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                while buffer.len() < header_end + content_length {
                    let read = stream.read(&mut chunk).unwrap();
                    if read == 0 {
                        break;
                    }
                    buffer.extend_from_slice(&chunk[..read]);
                }
                let body_bytes = &buffer[header_end..buffer.len().min(header_end + content_length)];
                let body: Value = if body_bytes.is_empty() {
                    Value::Null
                } else {
                    serde_json::from_slice(body_bytes).unwrap_or(Value::Null)
                };
                let request_line = header_text.lines().next().unwrap_or("");
                let mut parts = request_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("").to_string();
                calls_clone
                    .lock()
                    .unwrap()
                    .push((method.clone(), path.clone(), body.clone()));
                let (status, response_body) = responder(&method, &path, &body);
                let response_text = response_body.to_string();
                let response = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    response_text.len(),
                    response_text
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        Self {
            base: format!("http://{address}"),
            calls,
            handle: Some(handle),
        }
    }

    fn calls(&self) -> Vec<(String, String, Value)> {
        self.calls.lock().unwrap().clone()
    }

    fn join(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.join().unwrap();
        }
    }
}

fn run_bin(cwd: &std::path::Path, args: &[&str], envs: &[(&str, &str)]) -> std::process::Output {
    let mut command = Command::new(BIN);
    command.args(args).current_dir(cwd);
    for (key, value) in envs {
        command.env(key, value);
    }
    command.output().unwrap()
}

#[test]
fn dispatch_marks_the_pull_request_running_without_touching_ready() {
    let root = temp_dir();
    let plan = json!({
        "repo": "DWSR/nix-config",
        "default_branch": "main",
        "entries": [{
            "kind": "pr",
            "number": 99,
            "workflow": "dependabot",
            "workflow_version_id": "version",
            "input_key": "pr",
            "label_swap": "dispatcher",
            "ci_failures": "[]",
            "reason": "ci_failure",
        }],
        "skipped": [],
    });
    fs::write(
        root.join(".git/dispatch-plan.json"),
        serde_json::to_string(&plan).unwrap(),
    )
    .unwrap();

    let mut fabro = TestServer::start(3, |method, path, _body| {
        if method == "GET" && path.starts_with("/api/v1/runs?") {
            (200, json!({"data": []}))
        } else if method == "POST" && path == "/api/v1/runs" {
            (201, json!({"id": "01CHILD"}))
        } else if method == "POST" && path == "/api/v1/runs/01CHILD/start" {
            (200, json!({}))
        } else {
            (500, json!({"error": "unexpected"}))
        }
    });
    let mut github = TestServer::start(1, |method, path, _body| {
        if method == "POST" && path == "/repos/DWSR/nix-config/issues/99/labels" {
            (200, json!({"labels": []}))
        } else {
            (500, json!({"error": "unexpected"}))
        }
    });
    let output = run_bin(
        &root,
        &["dispatch-dispatch", "fabro-ready", "fabro-running"],
        &[
            ("DISPATCH_API_BASE", &format!("{}/api/v1", fabro.base)),
            ("DISPATCH_GITHUB_API_BASE", &github.base),
            ("GITHUB_TOKEN", "token"),
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let context: Value = serde_json::from_str(stdout.lines().last().unwrap_or("null")).unwrap();
    assert_eq!(context["context_updates"]["dispatch_result"], "success");
    assert_eq!(context["context_updates"]["dispatched_count"], "1");
    let github_calls = github.calls();
    assert_eq!(github_calls.len(), 1);
    assert_eq!(github_calls[0].0, "POST");
    assert_eq!(github_calls[0].1, "/repos/DWSR/nix-config/issues/99/labels");
    assert_eq!(github_calls[0].2, json!({"labels": ["fabro-running"]}));
    let fabro_calls = fabro.calls();
    assert_eq!(fabro_calls.len(), 3);
    assert_eq!(fabro_calls[1].0, "POST");
    assert_eq!(fabro_calls[1].1, "/api/v1/runs");
    assert_eq!(fabro_calls[1].2["workflow_version_id"], "version");
    fabro.join();
    github.join();
}

#[test]
fn dispatch_match_writes_plan_and_rejects_ambiguous_labels() {
    let root = temp_dir();
    let queue = json!({
        "repo": "DWSR/nix-config",
        "default_branch": "main",
        "issues": [{
            "number": 7,
            "title": "Add spec",
            "url": "https://github.com/DWSR/nix-config/issues/7",
            "labels": ["type/kiro-spec"],
        }],
        "pull_requests": [],
        "remediation": {"selected": null, "active_run": null},
    });
    fs::write(
        root.join(".git/dispatch-queue.json"),
        serde_json::to_string(&queue).unwrap(),
    )
    .unwrap();
    let output = run_bin(
        &root,
        &["dispatch-match", "ks-v", "os-v", "db-v", "sr-v"],
        &[],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let plan: Value =
        serde_json::from_str(&fs::read_to_string(root.join(".git/dispatch-plan.json")).unwrap())
            .unwrap();
    assert_eq!(plan["entries"][0]["workflow"], "kiro-spec");
    assert_eq!(plan["entries"][0]["workflow_version_id"], "ks-v");
    let context: Value = serde_json::from_str(
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .last()
            .unwrap_or("null"),
    )
    .unwrap();
    assert_eq!(context["context_updates"]["has_plan"], "true");

    let mut ambiguous = queue;
    ambiguous["issues"] = json!([{
        "number": 8,
        "title": "Both labels",
        "url": "https://github.com/DWSR/nix-config/issues/8",
        "labels": ["type/kiro-spec", "type/oneshot"],
    }]);
    fs::write(
        root.join(".git/dispatch-queue.json"),
        serde_json::to_string(&ambiguous).unwrap(),
    )
    .unwrap();
    let output = run_bin(
        &root,
        &["dispatch-match", "ks-v", "os-v", "db-v", "sr-v"],
        &[],
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("ambiguous type labels"));
    let failure: Value =
        serde_json::from_str(&fs::read_to_string(root.join(".git/dispatch-failure.json")).unwrap())
            .unwrap();
    assert_eq!(failure["stage"], "match (match dispatch rules)");
    assert!(failure["error"]
        .as_str()
        .unwrap()
        .contains("ambiguous type labels"));
}
