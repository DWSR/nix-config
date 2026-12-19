use fabro_workflows::kiro_feedback::ci_state;
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_fabro-workflows");

fn temp_root(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "fabro-workflows-kf-{name}-{}-{}",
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

#[test]
fn ci_state_classifies_all_contexts() {
    let states = |values: &[&str]| -> Vec<Value> {
        values.iter().map(|state| json!({"state": state})).collect()
    };
    assert_eq!(ci_state(&[]), "none");
    assert_eq!(ci_state(&states(&["SUCCESS", "SKIPPED"])), "success");
    assert_eq!(ci_state(&states(&["SUCCESS", "IN_PROGRESS"])), "pending");
    assert_eq!(ci_state(&states(&["SUCCESS", "FAILURE"])), "failed");
}

#[test]
fn rework_bounds_fix_rounds_and_reports_stage_failure() {
    let root = temp_root("rework");
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::write(
        root.join(".git/kiro-feedback-state.json"),
        r#"{"fix_round": 2}"#,
    )
    .unwrap();
    let mut child = Command::new(BIN)
        .args(["kiro-feedback", "rework"])
        .current_dir(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.as_mut().unwrap().write_all(b"2").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value =
        serde_json::from_str(String::from_utf8_lossy(&output.stdout).trim()).unwrap();
    assert_eq!(result["context_updates"]["fix_round"], "3");
    assert!(result["context_updates"]["stage_failure"]
        .as_str()
        .unwrap()
        .contains("after 2 fix rounds"));
}

fn start_pr_server(pr: Value) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let body = pr.to_string();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    format!("http://{address}")
}

#[test]
fn prepare_rebases_layer_and_amend_pushes_it() {
    let root = temp_root("git");
    let origin = root.join("origin.git");
    let seed = root.join("seed");
    git(
        &root,
        &[
            "init",
            "--bare",
            "--initial-branch=main",
            origin.to_str().unwrap(),
        ],
    );
    git(
        &root,
        &["clone", origin.to_str().unwrap(), seed.to_str().unwrap()],
    );
    fs::write(seed.join("base.txt"), "base\n").unwrap();
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "-m", "initial"]);
    git(&seed, &["push", "origin", "main"]);
    git(&seed, &["checkout", "-b", "stack/example/1-one"]);
    fs::write(seed.join("layer.txt"), "layer\n").unwrap();
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "-m", "layer"]);
    git(&seed, &["push", "origin", "stack/example/1-one"]);
    git(&seed, &["checkout", "main"]);
    fs::write(seed.join("main.txt"), "main\n").unwrap();
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "-m", "advance main"]);
    git(&seed, &["push", "origin", "main"]);
    let new_main = git(&seed, &["rev-parse", "main"]);

    let work = root.join("work");
    git(
        &root,
        &["clone", origin.to_str().unwrap(), work.to_str().unwrap()],
    );
    git(&work, &["config", "user.email", "test@example.com"]);
    git(&work, &["config", "user.name", "Test"]);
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
    let base = start_pr_server(json!({
        "number": 11,
        "state": "open",
        "merged": false,
        "head": {"ref": "stack/example/1-one", "repo": {"full_name": "acme/repo"}},
        "base": {"ref": "main"},
    }));

    let run = |args: &[&str]| {
        Command::new(BIN)
            .args(args)
            .current_dir(&work)
            .env("GITHUB_TOKEN", "test-token")
            .env("KIRO_FEEDBACK_GITHUB_API_BASE", &base)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap()
    };
    let prepare = run(&[
        "kiro-feedback",
        "prepare",
        "11",
        "stack/example/1-one",
        "main",
    ]);
    assert!(
        prepare.status.success(),
        "{}",
        String::from_utf8_lossy(&prepare.stderr)
    );
    let state: Value = serde_json::from_str(
        &fs::read_to_string(work.join(".git/kiro-feedback-state.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(state["rebased"], true);
    let amend = run(&["kiro-feedback", "amend"]);
    assert!(
        amend.status.success(),
        "{}",
        String::from_utf8_lossy(&amend.stderr)
    );
    let pushed = git(&origin, &["rev-parse", "refs/heads/stack/example/1-one"]);
    assert_eq!(
        git(&origin, &["rev-parse", &format!("{pushed}^")]),
        new_main
    );
    assert_eq!(
        git(&origin, &["show", &format!("{pushed}:layer.txt")]),
        "layer"
    );
}
