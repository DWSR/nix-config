use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_fabro-workflows");

fn temp_dir(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "fabro-workflows-oneshot-{name}-{}-{}",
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

fn run(
    cwd: &Path,
    args: &[&str],
    stdin: Option<&str>,
    envs: &[(&str, &str)],
) -> std::process::Output {
    let mut command = Command::new(BIN);
    command
        .args(args)
        .current_dir(cwd)
        .env("GITHUB_TOKEN", "test-token")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in envs {
        command.env(key, value);
    }
    let mut child = command.spawn().unwrap();
    if let Some(text) = stdin {
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }
    child.wait_with_output().unwrap()
}

fn context(output: &std::process::Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value =
        serde_json::from_str(String::from_utf8_lossy(&output.stdout).trim()).unwrap();
    value["context_updates"].clone()
}

#[test]
fn normalize_typed_result_sets_routing_updates_and_rejects_bad_payloads() {
    let root = temp_dir("normalize");
    let payload = json!({
        "verdict": "APPROVED",
        "failure_class": "none",
        "check_results": {
            "unit": {"command": "cargo test", "status": "passed", "baseline_status": "passed", "reason": "exit 0"}
        },
        "impl_summary": "did it",
        "impl_files_changed": "src/lib.rs",
        "impl_tests_run": "cargo test",
        "impl_concerns": ""
    });
    let output = run(
        &root,
        &["oneshot", "normalize", "implement"],
        Some(&payload.to_string()),
        &[],
    );
    let updates = context(&output);
    assert_eq!(updates["verdict"], "APPROVED");
    assert_eq!(updates["failure_class_ok"], "true");
    assert_eq!(updates["impl_status"], "READY");
    assert_eq!(updates["failure_reason"], "");

    let bad = run(
        &root,
        &["oneshot", "normalize", "implement"],
        Some(r#"{"verdict":"NOPE","failure_class":"none","check_results":{}}"#),
        &[],
    );
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("result rejected"));
}

#[test]
fn normalize_triage_blocked_result_keeps_impl_concerns() {
    let root = temp_dir("triage");
    fs::write(
        root.join(".git/oneshot-state.json"),
        r#"{"issue": 42, "issue_mode": "triage"}"#,
    )
    .unwrap();
    let payload = json!({
        "verdict": "BLOCKED",
        "failure_class": "code",
        "check_results": {},
        "impl_summary": "",
        "impl_files_changed": "",
        "impl_tests_run": "",
        "impl_concerns": "triage evidence"
    });
    let output = run(
        &root,
        &["oneshot", "normalize", "implement"],
        Some(&payload.to_string()),
        &[],
    );
    let updates = context(&output);
    assert_eq!(updates["impl_status"], "BLOCKED");
    assert!(updates["stage_failure"]
        .as_str()
        .unwrap()
        .contains("triage evidence"));
}

#[test]
fn wait_rate_limit_reports_cap_failure_without_sleeping() {
    let root = temp_dir("wait");
    let future = 9_999_999_999.0;
    fs::write(
        root.join(".git/oneshot-rate-limit-wait.json"),
        json!({"implement": {"deadline": future, "waited": 3500}}).to_string(),
    )
    .unwrap();
    let output = run(
        &root,
        &["oneshot", "wait", "implement"],
        Some("rate limited"),
        &[],
    );
    assert!(output.status.success());
    let value: Value =
        serde_json::from_str(String::from_utf8_lossy(&output.stdout).trim()).unwrap();
    assert_eq!(value["outcome"], "failed");
    assert!(value["failure_reason"]
        .as_str()
        .unwrap()
        .contains("provider limit exceeds wait cap"));
    assert_eq!(value["context_updates"]["rate_limit_wait_seconds"], "3500");
}

#[test]
fn check_enforces_diff_limit_and_bounded_simplify_rounds() {
    let root = temp_dir("check");
    let work = root.join("work");
    fs::create_dir_all(&work).unwrap();
    git(&work, &["init", "-b", "main"]);
    git(&work, &["config", "user.email", "test@example.com"]);
    git(&work, &["config", "user.name", "Test"]);
    fs::write(work.join("base.txt"), "base\n").unwrap();
    git(&work, &["add", "-A"]);
    git(&work, &["commit", "-m", "init"]);
    let baseline = git(&work, &["rev-parse", "HEAD"]);
    let state = json!({"issue": 42, "baseline_sha": baseline, "simplify_round": 0});
    fs::write(work.join(".git/oneshot-state.json"), state.to_string()).unwrap();
    let big = (0..1100)
        .map(|index| format!("line {index}\n"))
        .collect::<String>();
    fs::write(work.join("base.txt"), big).unwrap();
    let first = run(&work, &["oneshot", "check"], None, &[]);
    let updates = context(&first);
    assert_eq!(updates["over_limit"], "true");
    assert_eq!(updates["can_simplify"], "true");
    assert_eq!(updates["simplify_round"], "1");
    let _ = run(&work, &["oneshot", "check"], None, &[]);
    let third = run(&work, &["oneshot", "check"], None, &[]);
    let updates = context(&third);
    assert_eq!(updates["can_simplify"], "false");
    assert_eq!(updates["simplify_round"], "3");
    assert!(updates["stage_failure"]
        .as_str()
        .unwrap()
        .contains("split it"));
}

fn start_server(responses: Vec<Value>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for response in responses {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buffer = [0u8; 8192];
                let _ = stream.read(&mut buffer);
                let (status, body) = response
                    .as_array()
                    .map(|items| (items[0].as_u64().unwrap_or(200), items[1].clone()))
                    .unwrap_or((200, response));
                let body = body.to_string();
                let reply = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(reply.as_bytes());
            }
        }
    });
    format!("http://{address}")
}

#[test]
fn publish_draft_salvage_pushes_branch_and_marks_pr_draft() {
    let root = temp_dir("publish");
    let origin = root.join("origin.git");
    git(
        &root,
        &[
            "init",
            "--bare",
            "--initial-branch=main",
            origin.to_str().unwrap(),
        ],
    );
    let work = root.join("work");
    git(
        &root,
        &["clone", origin.to_str().unwrap(), work.to_str().unwrap()],
    );
    git(&work, &["config", "user.email", "test@example.com"]);
    git(&work, &["config", "user.name", "Test"]);
    fs::write(work.join("base.txt"), "base\n").unwrap();
    git(&work, &["add", "-A"]);
    git(&work, &["commit", "-m", "init"]);
    git(&work, &["push", "origin", "main"]);
    let baseline = git(&work, &["rev-parse", "HEAD"]);
    git(
        &work,
        &[
            "remote",
            "set-url",
            "origin",
            "https://github.com/acme/repo.git",
        ],
    );
    git(
        &work,
        &[
            "config",
            &format!("url.file://{}.insteadOf", origin.display()),
            "https://github.com/acme/repo.git",
        ],
    );
    fs::write(work.join("base.txt"), "changed\n").unwrap();
    let state = json!({
        "issue": 42,
        "issue_title": "Fix the widget",
        "issue_url": "https://github.com/acme/repo/issues/42",
        "repo": "acme/repo",
        "trunk": "main",
        "baseline_sha": baseline,
        "issue_mode": "standard",
        "simplify_round": 0,
        "created_at": "2026-10-30T00:00:00Z",
    });
    fs::write(work.join(".git/oneshot-state.json"), state.to_string()).unwrap();
    let base = start_server(vec![
        json!([200, []]),
        json!([201, {"number": 34, "html_url": "https://github.com/acme/repo/pull/34", "draft": true, "base": {"ref": "main"}}]),
        json!([200, {}]),
        json!([200, {}]),
    ]);
    let output = run(
        &work,
        &[
            "oneshot",
            "publish",
            "--draft",
            "--failure-reason",
            "review blocked",
        ],
        None,
        &[("ONESHOT_API_BASE", &base)],
    );
    let updates = context(&output);
    assert_eq!(updates["pr_number"], "34");
    let remote = git(&origin, &["rev-parse", "refs/heads/oneshot/issue-42"]);
    assert_ne!(remote, baseline);
    let failure = fs::read_to_string(work.join(".git/oneshot-failure.md")).unwrap();
    assert!(failure.contains("review blocked"));
    assert!(failure.contains("No review findings were recorded for this run."));
}
