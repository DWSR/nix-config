use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_fabro-workflows");

fn temp_root(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "fabro-workflows-ki-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn run_bin(cwd: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut command = Command::new(BIN);
    command
        .args(args)
        .current_dir(cwd)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    for (key, value) in envs {
        command.env(key, value);
    }
    command.output().unwrap()
}

fn assert_success(output: &Output) -> String {
    assert!(
        output.status.success(),
        "command failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn last_json(stdout: &str) -> Value {
    serde_json::from_str(stdout.lines().last().unwrap_or("null")).unwrap()
}

fn initialize_origin(root: &Path) -> (PathBuf, PathBuf) {
    let origin = root.join("origin.git");
    let seed = root.join("seed");
    git(
        root,
        &[
            "init",
            "--bare",
            "--initial-branch=main",
            origin.to_str().unwrap(),
        ],
    );
    git(
        root,
        &["clone", origin.to_str().unwrap(), seed.to_str().unwrap()],
    );
    (origin, seed)
}

fn write_tasks(root: &Path, prefix: &str) {
    let spec = root.join(".kiro/specs/example");
    fs::create_dir_all(&spec).unwrap();
    fs::write(
        spec.join("tasks.md"),
        format!("{prefix} 1. First task\n{prefix} 2. Second task\n"),
    )
    .unwrap();
}

#[test]
fn prepare_rebases_stale_stack_onto_trunk_and_resolves_conflicts() {
    let root = temp_root("prepare");
    let (origin, seed) = initialize_origin(&root);
    fs::write(seed.join("shared.txt"), "base\n").unwrap();
    write_tasks(&seed, "- [ ]");
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "-m", "initial"]);
    git(&seed, &["push", "origin", "main"]);
    let old_main = git(&seed, &["rev-parse", "main"]);

    git(&seed, &["checkout", "-b", "stack/example/1-first"]);
    fs::write(seed.join("shared.txt"), "stack\n").unwrap();
    fs::write(seed.join("stack.txt"), "stack only\n").unwrap();
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "-m", "stack task"]);
    git(&seed, &["push", "origin", "stack/example/1-first"]);
    let old_stack = git(&seed, &["rev-parse", "stack/example/1-first"]);

    git(&seed, &["checkout", "main"]);
    fs::write(seed.join("shared.txt"), "main\n").unwrap();
    fs::write(seed.join("main.txt"), "main only\n").unwrap();
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "-m", "advance main"]);
    git(&seed, &["push", "origin", "main"]);
    let new_main = git(&seed, &["rev-parse", "main"]);

    let work = root.join("work");
    git(
        &root,
        &[
            "clone",
            "--depth",
            "1",
            &format!("file://{}", origin.display()),
            work.to_str().unwrap(),
        ],
    );
    let output = run_bin(&work, &["kiro-impl", "prepare", "example", "", ""], &[]);
    let stdout = assert_success(&output);

    let rebased = git(&origin, &["rev-parse", "refs/heads/stack/example/1-first"]);
    assert_ne!(rebased, old_stack);
    assert_eq!(
        git(&origin, &["rev-parse", &format!("{rebased}^")]),
        new_main
    );
    assert_ne!(
        git(&origin, &["rev-parse", &format!("{rebased}^")]),
        old_main
    );
    assert_eq!(
        fs::read_to_string(work.join("shared.txt")).unwrap(),
        "stack\n"
    );
    assert!(work.join("main.txt").exists());
    assert!(work.join("stack.txt").exists());
    let state: Value =
        serde_json::from_str(&fs::read_to_string(work.join(".git/kiro-impl-state.json")).unwrap())
            .unwrap();
    assert_eq!(state["layers"][0]["sha"], json!(rebased));
    assert_eq!(last_json(&stdout)["context_updates"]["has_pending"], "true");
}

#[test]
fn prepare_merges_an_unrelated_base_branch() {
    let root = temp_root("prepare-unrelated");
    let (origin, seed) = initialize_origin(&root);
    fs::write(seed.join("base.txt"), "base\n").unwrap();
    write_tasks(&seed, "- [ ]");
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "-m", "initial"]);
    git(&seed, &["push", "origin", "main"]);

    git(&seed, &["checkout", "--orphan", "detached-base"]);
    git(&seed, &["rm", "-rf", "."]);
    fs::write(seed.join("orphan.txt"), "orphan\n").unwrap();
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "-m", "orphan history"]);
    git(&seed, &["push", "origin", "detached-base"]);

    let work = root.join("work");
    git(
        &root,
        &[
            "clone",
            "--depth",
            "1",
            &format!("file://{}", origin.display()),
            work.to_str().unwrap(),
        ],
    );
    let output = run_bin(
        &work,
        &["kiro-impl", "prepare", "example", "detached-base", ""],
        &[],
    );
    assert_success(&output);
    assert!(work.join("orphan.txt").exists());
    assert!(work.join(".kiro/specs/example/tasks.md").exists());
    let parents = git(&work, &["rev-list", "--parents", "-n", "1", "HEAD"])
        .split_whitespace()
        .count();
    assert_eq!(parents, 3);
}

#[test]
fn integrate_merges_an_unrelated_child_branch() {
    let root = temp_root("integrate");
    let (origin, seed) = initialize_origin(&root);
    fs::write(seed.join("base.txt"), "base\n").unwrap();
    write_tasks(&seed, "- [ ]");
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "-m", "initial"]);
    git(&seed, &["push", "origin", "main"]);

    git(&seed, &["checkout", "--orphan", "fabro/run/child1"]);
    git(&seed, &["rm", "-rf", "."]);
    write_tasks(&seed, "- [ ]");
    fs::write(
        seed.join(".kiro/specs/example/tasks.md"),
        "- [x] 1. First task\n- [ ] 2. Second task\n",
    )
    .unwrap();
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "-m", "orphan task work"]);
    git(&seed, &["push", "origin", "fabro/run/child1"]);

    let work = root.join("work");
    git(
        &root,
        &["clone", origin.to_str().unwrap(), work.to_str().unwrap()],
    );
    let state = json!({
        "spec": "example",
        "trunk": "main",
        "layers": [],
        "pending": ["1", "2"],
        "current": {
            "task": "1",
            "text": "First task",
            "layer": 1,
            "branch": "stack/example/1-first",
            "child_run_id": "child1",
        },
    });
    fs::write(
        work.join(".git/kiro-impl-state.json"),
        serde_json::to_string(&state).unwrap(),
    )
    .unwrap();
    let output = run_bin(&work, &["kiro-impl", "integrate"], &[]);
    assert_success(&output);
    let saved: Value =
        serde_json::from_str(&fs::read_to_string(work.join(".git/kiro-impl-state.json")).unwrap())
            .unwrap();
    assert!(saved["current"].is_null());
    assert_eq!(saved["pending"], json!(["2"]));
    assert!(work.join("base.txt").exists());
    assert_eq!(
        git(&origin, &["rev-parse", "refs/heads/stack/example/1-first"]),
        saved["layers"][0]["sha"].as_str().unwrap()
    );
    assert_eq!(
        fs::read_to_string(work.join(".kiro/specs/example/tasks.md"))
            .unwrap()
            .lines()
            .next(),
        Some("- [x] 1. First task")
    );
}

struct BridgeServer {
    base: String,
    calls: Arc<Mutex<Vec<(String, Value)>>>,
    handle: Option<JoinHandle<()>>,
}

impl BridgeServer {
    fn start(expected: usize) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let calls: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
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
                let path = request_line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("")
                    .to_string();
                let call_number = {
                    let mut calls = calls_clone.lock().unwrap();
                    calls.push((path.clone(), body));
                    calls.len()
                };
                let status = if path == "/api/v1/runs" { 201 } else { 200 };
                let response_body = json!({"id": format!("child-{call_number}")}).to_string();
                let response = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    response_body.len(),
                    response_body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        Self {
            base: format!("http://{address}/api/v1"),
            calls,
            handle: Some(handle),
        }
    }

    fn calls(&self) -> Vec<(String, Value)> {
        self.calls.lock().unwrap().clone()
    }

    fn join(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.join().unwrap();
        }
    }
}

fn init_remote_repo(root: &Path) {
    git(root, &["init", "--initial-branch=main"]);
    git(
        root,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/acme/repo.git",
        ],
    );
}

fn write_feedback_state(root: &Path, overrides: Value) {
    let mut state = json!({
        "spec": "example",
        "trunk": "main",
        "feedback_needed": true,
        "pending": [],
        "current": null,
        "layers": [
            {
                "layer": 1,
                "task": "1",
                "branch": "stack/example/1-one",
                "sha": "a".repeat(40),
                "pr": 11,
            },
            {
                "layer": 2,
                "task": "2",
                "branch": "stack/example/2-two",
                "sha": "b".repeat(40),
                "pr": 12,
            },
        ],
    });
    if let Some(overrides) = overrides.as_object() {
        for (key, value) in overrides {
            state[key] = value.clone();
        }
    }
    fs::write(
        root.join(".git/kiro-impl-state.json"),
        serde_json::to_string(&state).unwrap(),
    )
    .unwrap();
}

#[test]
fn feedback_is_dispatched_bottom_up_and_advances() {
    let root = temp_root("feedback");
    init_remote_repo(&root);
    let mut bridge = BridgeServer::start(4);
    let base = bridge.base.clone();
    write_feedback_state(&root, json!({}));

    let output = run_bin(
        &root,
        &["kiro-impl", "feedback", "version-1"],
        &[("KIRO_IMPL_API_BASE", &base)],
    );
    let stdout = assert_success(&output);
    assert_eq!(
        last_json(&stdout)["context_updates"]["has_feedback"],
        "true"
    );
    let calls = bridge.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].0, "/api/v1/runs");
    assert_eq!(calls[0].1["workflow_version_id"], "version-1");
    assert_eq!(calls[0].1["target"]["branch"], "stack/example/1-one");
    assert_eq!(
        calls[0].1["args"]["inputs"],
        json!({
            "spec": "example",
            "pr": "11",
            "branch": "stack/example/1-one",
            "base": "main",
        })
    );
    let state: Value =
        serde_json::from_str(&fs::read_to_string(root.join(".git/kiro-impl-state.json")).unwrap())
            .unwrap();
    assert_eq!(state["feedback"]["current"]["child_run_id"], "child-1");

    let output = run_bin(&root, &["kiro-impl", "feedback-advance"], &[]);
    let stdout = assert_success(&output);
    assert_eq!(last_json(&stdout)["context_updates"]["has_next"], "true");
    let state: Value =
        serde_json::from_str(&fs::read_to_string(root.join(".git/kiro-impl-state.json")).unwrap())
            .unwrap();
    assert!(state["feedback"]["current"].is_null());
    assert_eq!(state["feedback"]["index"], 1);

    let output = run_bin(
        &root,
        &["kiro-impl", "feedback", "version-1"],
        &[("KIRO_IMPL_API_BASE", &base)],
    );
    assert_success(&output);
    let calls = bridge.calls();
    assert_eq!(calls.len(), 4);
    assert_eq!(calls[2].0, "/api/v1/runs");
    assert_eq!(calls[2].1["args"]["inputs"]["pr"], "12");
    assert_eq!(calls[2].1["args"]["inputs"]["base"], "stack/example/1-one");
    bridge.join();
}

#[test]
fn no_stack_or_unpinned_version_does_not_dispatch() {
    let root = temp_root("feedback-noop");
    init_remote_repo(&root);
    write_feedback_state(&root, json!({"feedback_needed": false}));
    let output = run_bin(
        &root,
        &["kiro-impl", "feedback", "version-1"],
        &[("KIRO_IMPL_API_BASE", "http://127.0.0.1:1/api/v1")],
    );
    let stdout = assert_success(&output);
    assert_eq!(
        last_json(&stdout)["context_updates"]["has_feedback"],
        "false"
    );

    write_feedback_state(&root, json!({}));
    let output = run_bin(
        &root,
        &["kiro-impl", "feedback", ""],
        &[("KIRO_IMPL_API_BASE", "http://127.0.0.1:1/api/v1")],
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("kiro_feedback_workflow_version is not pinned"));
}
