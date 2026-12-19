use crate::common::{
    collapse_ws, detect_trunk, gh, http_send, now_iso, origin_repo, print_context, run as run_cmd,
    run_allow, run_env, run_output, sha256_hex, stderr_trim, stdout_trim, urlencode_pairs,
    urlencode_plus,
};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const READY_LABEL: &str = "fabro-ready";
const RUNNING_LABEL: &str = "fabro-running";
const FAILED_LABEL: &str = "fabro-failed";
const TYPE_LABEL: &str = "type/oneshot";
const TRIAGE_LABEL: &str = "fabro-failure-triage";
const TRIAGE_TITLE_PREFIX: &str = "[fabro-failure-triage]";
const TRIAGE_BODY_MARKER: &str = "<!-- fabro-failure-triage:";
const FABRO_API_DEFAULT: &str = "http://host.docker.internal:32276/api/v1";
const ACTIVE_RUN_STATUSES: &[&str] = &["pending", "runnable", "initializing", "running", "blocked"];
const DIFF_LIMIT: i64 = 1000;
const MAX_SIMPLIFY_ROUNDS: i64 = 2;
const BASELINE_BUDGET: f64 = 480.0;
const BASELINE_TEST_TIMEOUT: f64 = 45.0;
const BASELINE_VALIDATE_TIMEOUT: f64 = 25.0;
const BASELINE_NIX_TIMEOUT: f64 = 180.0;
const BASELINE_NIX_SYSTEMS: &[&str] = &["x86_64-linux", "aarch64-linux"];
const STATE_PATH: &str = ".git/oneshot-state.json";
const ISSUE_PATH: &str = ".git/oneshot-issue.md";
const META_STATE_NAME: &str = "oneshot-state.json";
const META_ISSUE_NAME: &str = "oneshot-issue.md";
const PUBLISH_PATH: &str = ".git/oneshot-publish.json";
const FAILURE_PATH: &str = ".git/oneshot-failure.md";
const FAILURE_REASON_PATH: &str = ".git/oneshot-failure-reason";
const STAGE_FAILURE_PATH: &str = ".git/oneshot-stage-failure.json";
const REVIEW_PATH: &str = ".git/oneshot-review.json";
const RATE_LIMIT_WAIT_PATH: &str = ".git/oneshot-rate-limit-wait.json";
const RATE_LIMIT_WAIT_CAP: i64 = 3600;
const RATE_LIMIT_WAIT_CHUNK: i64 = 900;
const RATE_LIMIT_WAIT_BACKOFF: i64 = 300;
const REPORT_LIMIT: usize = 60000;
const DETAIL_LIMIT: usize = 1500;
const FAILURE_STAGES: &[&str] = &[
    "prepare",
    "diagnose",
    "baseline",
    "implement",
    "check",
    "simplify",
    "review",
    "rework",
    "publish",
];
const STAGE_RESULT_STAGES: &[&str] = &["implement", "simplify", "review"];
const VERDICTS: &[&str] = &["APPROVED", "REJECTED", "BLOCKED"];
const FAILURE_CLASSES: &[&str] = &[
    "none",
    "network",
    "rate_limit",
    "baseline",
    "code",
    "environment",
];
const CHECK_STATUSES: &[&str] = &["passed", "failed", "unknown", "skipped"];
const BASELINE_STATUSES: &[&str] = &["passed", "failed", "unknown", "not_recorded"];
const USER_AGENT: &str = "fabro-oneshot-workflow";

fn api_base() -> String {
    std::env::var("ONESHOT_API_BASE")
        .unwrap_or_else(|_| "https://api.github.com".to_string())
        .trim_end_matches('/')
        .to_string()
}

fn gh_os(
    method: &str,
    path: &str,
    body: Option<&Value>,
    expect: &[u16],
) -> Result<(u16, Option<Value>), String> {
    gh(
        method,
        &api_base(),
        path,
        body,
        expect,
        "GITHUB_TOKEN",
        USER_AGENT,
    )
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn truthy_text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::Bool(false)) => String::new(),
        Some(Value::Number(number)) if number.as_i64() == Some(0) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

fn parse_issue_number(value: &str) -> Result<i64, String> {
    let re = Regex::new(r"/issues/(\d+)").expect("issue url regex");
    if let Some(captures) = re.captures(value) {
        return captures[1]
            .parse::<i64>()
            .map_err(|error| error.to_string());
    }
    let trimmed = value.trim();
    let digits = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
        return digits.parse::<i64>().map_err(|error| error.to_string());
    }
    Err(format!(
        "input 'issue' must be a GitHub issue number (123), #123, or an issue URL; got {value:?}"
    ))
}

fn load_state() -> Result<Value, String> {
    if !std::path::Path::new(STATE_PATH).exists() {
        return Err(format!(
            "state file {STATE_PATH} is missing; the prepare stage must run first"
        ));
    }
    crate::common::read_json(STATE_PATH)
}

fn save_state(state: &Value) -> Result<(), String> {
    crate::common::write_json(STATE_PATH, state)
}

fn load_json_file(path: &str) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

fn read_stdin_text() -> String {
    use std::io::IsTerminal;
    if std::io::stdin().is_terminal() {
        return String::new();
    }
    let mut raw = String::new();
    let _ = std::io::stdin().read_to_string(&mut raw);
    raw.trim().to_string()
}

struct ProbeResult {
    status: std::process::ExitStatus,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    timed_out: bool,
    error: Option<String>,
}

fn run_with_timeout(
    args: &[String],
    timeout: f64,
    envs: Option<&[(String, Option<String>)]>,
) -> ProbeResult {
    let mut command = Command::new(&args[0]);
    command
        .args(&args[1..])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(envs) = envs {
        for (key, value) in envs {
            match value {
                Some(value) => {
                    command.env(key, value);
                }
                None => {
                    command.env_remove(key);
                }
            }
        }
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return ProbeResult {
                status: exit_status_failure(),
                stdout: Vec::new(),
                stderr: Vec::new(),
                timed_out: false,
                error: Some(error.to_string()),
            };
        }
    };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                let output = child
                    .wait_with_output()
                    .unwrap_or_else(|_| std::process::Output {
                        status: exit_status_failure(),
                        stdout: Vec::new(),
                        stderr: Vec::new(),
                    });
                return ProbeResult {
                    status: output.status,
                    stdout: output.stdout,
                    stderr: output.stderr,
                    timed_out: false,
                    error: None,
                };
            }
            Ok(None) => {
                if start.elapsed().as_secs_f64() >= timeout {
                    let _ = child.kill();
                    let output =
                        child
                            .wait_with_output()
                            .unwrap_or_else(|_| std::process::Output {
                                status: exit_status_failure(),
                                stdout: Vec::new(),
                                stderr: Vec::new(),
                            });
                    return ProbeResult {
                        status: output.status,
                        stdout: output.stdout,
                        stderr: output.stderr,
                        timed_out: true,
                        error: None,
                    };
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => {
                return ProbeResult {
                    status: exit_status_failure(),
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                    timed_out: false,
                    error: Some(error.to_string()),
                };
            }
        }
    }
}

fn exit_status_failure() -> std::process::ExitStatus {
    Command::new("false").status().unwrap_or_else(|_| {
        Command::new("/bin/false")
            .status()
            .unwrap_or_else(|_| std::process::ExitStatus::default())
    })
}

fn run_probe(label: &str, cmd: &[&str], timeout: f64) -> String {
    let args: Vec<String> = cmd.iter().map(|value| value.to_string()).collect();
    let result = run_with_timeout(&args, timeout, None);
    if result.timed_out {
        return format!("{label} probe timed out after {} seconds", timeout as i64);
    }
    if let Some(error) = result.error {
        return format!("{label} probe could not run: {error}");
    }
    if result.status.success() {
        return String::new();
    }
    let mut detail = if !result.stderr.is_empty() {
        String::from_utf8_lossy(&result.stderr).trim().to_string()
    } else {
        String::from_utf8_lossy(&result.stdout).trim().to_string()
    };
    let url_re = Regex::new(r"(https?://)[^/@\s]+@").expect("url cred regex");
    detail = url_re.replace_all(&detail, "$1[redacted]@").to_string();
    let token = std::env::var("GITHUB_TOKEN").unwrap_or_default();
    if !token.is_empty() {
        detail = detail.replace(&token, "[redacted]");
    }
    let short: String = detail.chars().take(600).collect();
    format!(
        "{label} probe failed: {}",
        if short.is_empty() {
            format!("exit status {}", result.status.code().unwrap_or(1))
        } else {
            short
        }
    )
}

fn github_rate_limit_blocker() -> String {
    let token = std::env::var("GITHUB_TOKEN").unwrap_or_default();
    if token.is_empty() {
        return String::new();
    }
    let base = std::env::var("ONESHOT_API_BASE")
        .unwrap_or_else(|_| "https://api.github.com".to_string())
        .trim_end_matches('/')
        .to_string();
    let headers = vec![
        ("Authorization", format!("Bearer {token}")),
        ("Accept", "application/vnd.github+json".to_string()),
        ("User-Agent", USER_AGENT.to_string()),
    ];
    let response = match http_send("GET", &format!("{base}/rate_limit"), &headers, None) {
        Ok(response) => response,
        Err(_) => return "GitHub rate-limit probe failed: ConnectionError".to_string(),
    };
    if response.status >= 400 {
        return format!("GitHub rate-limit probe failed: HTTP {}", response.status);
    }
    let Some(payload) = response.json else {
        return "GitHub rate-limit probe failed: ValueError".to_string();
    };
    let core = payload
        .pointer("/resources/core")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if core.get("remaining").and_then(Value::as_i64) == Some(0) {
        return format!(
            "GitHub API core rate limit exhausted (reset at {})",
            core.get("reset")
                .map(value_text)
                .unwrap_or_else(|| "unknown".to_string())
        );
    }
    String::new()
}

fn github_reachability_blocker() -> String {
    run_probe(
        "GitHub reachability",
        &["git", "ls-remote", "origin", "HEAD"],
        15.0,
    )
}

fn diagnose_environment_blocker(issue_text: &str) -> String {
    let mut blocker = github_reachability_blocker();
    if blocker.is_empty() {
        blocker = run_probe(
            "Nix flake input reachability",
            &[
                "nix",
                "flake",
                "metadata",
                "--json",
                "--no-write-lock-file",
                ".",
            ],
            45.0,
        );
    }
    if blocker.is_empty() {
        blocker = github_rate_limit_blocker();
    }
    if blocker.is_empty()
        && Regex::new(r"(?i)\bworkflow\b|\.fabro(?:/|\b)|\bfabro\b")
            .expect("workflow regex")
            .is_match(issue_text)
    {
        blocker = run_probe(
            "Fabro workflow validation",
            &[
                "fabro",
                "validate",
                ".fabro/workflows/oneshot/workflow.fabro",
            ],
            35.0,
        );
    }
    blocker
}

fn save_environment_blocker(
    issue_number: i64,
    blocker: &str,
    preflight_only: bool,
) -> Result<String, String> {
    let mut state = if std::path::Path::new(STATE_PATH).exists() {
        let state = load_state()?;
        if state.get("issue").and_then(Value::as_i64) != Some(issue_number) {
            return Ok(format!(
                "run state describes issue {}, not #{issue_number}",
                state.get("issue").map(value_text).unwrap_or_default()
            ));
        }
        state
    } else {
        json!({"issue": issue_number})
    };
    if !blocker.is_empty() {
        if preflight_only
            && state
                .get("baseline_sha")
                .map(Value::is_null)
                .unwrap_or(true)
        {
            state["preflight_only"] = json!(true);
        }
        state["environment_blocker"] = json!(blocker);
    } else if let Some(object) = state.as_object_mut() {
        object.remove("environment_blocker");
        object.remove("preflight_only");
    }
    save_state(&state)?;
    Ok(blocker.to_string())
}

fn diagnose(args: &[String]) -> Result<(), String> {
    let issue_number = parse_issue_number(args.first().map(String::as_str).unwrap_or(""))?;
    let issue_text = std::fs::read_to_string(ISSUE_PATH)
        .map_err(|error| format!("failed to read {ISSUE_PATH}: {error}"))?;
    let blocker = diagnose_environment_blocker(&issue_text);
    let updates = if !blocker.is_empty() {
        let resolved = save_environment_blocker(issue_number, &blocker, true)?;
        let blocker = if resolved.is_empty() {
            blocker
        } else {
            resolved
        };
        eprintln!("oneshot diagnose: blocked: {blocker}");
        json!({
            "environment_blocker": blocker,
            "stage_failure": format!("diagnose: environment preflight: {blocker}"),
            "preflight_status": "BLOCKED",
        })
    } else {
        eprintln!("oneshot diagnose: network, Nix inputs, and provider preflight are healthy");
        json!({"preflight_status": "READY"})
    };
    println!(
        "{}",
        serde_json::to_string(&json!({"outcome": "succeeded", "context_updates": updates}))
            .expect("JSON serialization")
    );
    Ok(())
}

fn write_issue_file(
    issue: &Value,
    owner: &str,
    repo: &str,
    labels: &[String],
) -> Result<(), String> {
    let number = issue.get("number").and_then(Value::as_i64).unwrap_or(0);
    let title = issue
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let mut sorted = labels.to_vec();
    sorted.sort();
    let label_text = if sorted.is_empty() {
        "(none)".to_string()
    } else {
        sorted.join(", ")
    };
    let text = format!(
        "# GitHub issue #{number}: {title}\n\n- URL: {}\n- State: {}\n- Labels: {label_text}\n- Repository: {owner}/{repo}\n\n## Body\n\n{}\n",
        issue.get("html_url").and_then(Value::as_str).unwrap_or(""),
        issue.get("state").and_then(Value::as_str).unwrap_or(""),
        issue.get("body").and_then(Value::as_str).unwrap_or("(empty)"),
    );
    std::fs::write(ISSUE_PATH, text)
        .map_err(|error| format!("failed to write {ISSUE_PATH}: {error}"))
}

fn issue_mode(title: &str, body: Option<&str>, labels: &[String]) -> String {
    if labels.iter().any(|label| label == TRIAGE_LABEL) {
        return "triage".to_string();
    }
    if let Ok(re) = Regex::new(&format!("(?i)^\\s*{}", regex::escape(TRIAGE_TITLE_PREFIX))) {
        if re.is_match(title) {
            return "triage".to_string();
        }
    }
    if body.unwrap_or("").contains(TRIAGE_BODY_MARKER) {
        return "triage".to_string();
    }
    "standard".to_string()
}

fn issue_fingerprint(title: &str, body: Option<&str>) -> String {
    let canonical = serde_json::to_string(&json!({"title": title, "body": body.unwrap_or("")}))
        .expect("JSON serialization");
    sha256_hex(canonical.as_bytes())
}

fn meta_branch(issue_number: i64) -> String {
    format!("oneshot-meta/issue-{issue_number}")
}

fn load_meta(issue_number: i64) -> Result<(Option<Value>, Option<String>), String> {
    let refname = format!("refs/heads/{}", meta_branch(issue_number));
    let out = run_allow(&["git", "ls-remote", "--heads", "origin", refname.as_str()]);
    let mut sha = None;
    for line in out.lines() {
        let mut parts = line.splitn(2, '\t');
        let candidate = parts.next().unwrap_or("");
        let name = parts.next().unwrap_or("");
        if name == refname {
            sha = Some(candidate.to_string());
        }
    }
    let Some(sha) = sha else {
        return Ok((None, None));
    };
    run_cmd(&["git", "fetch", "--quiet", "origin", refname.as_str()])?;
    let raw = run_allow(&["git", "show", "FETCH_HEAD:fingerprint.json"]);
    let meta = serde_json::from_str::<Value>(&raw).ok();
    let valid = meta
        .as_ref()
        .and_then(|value| value.get("fingerprint"))
        .and_then(Value::as_str)
        .map(|value| !value.is_empty())
        .unwrap_or(false);
    if !valid {
        return Err(format!(
            "fingerprint branch {} is unreadable; delete it (and branch oneshot/issue-{issue_number} if it exists) and re-dispatch",
            meta_branch(issue_number)
        ));
    }
    Ok((meta, Some(sha)))
}

fn meta_files(
    issue_number: i64,
    fingerprint: &str,
    state: &Value,
    issue_text: Option<&str>,
) -> Map<String, Value> {
    let mut files = Map::new();
    files.insert(
        "fingerprint.json".to_string(),
        Value::String(
            serde_json::to_string_pretty(&json!({
                "fingerprint": fingerprint,
                "issue": issue_number,
                "recorded_at": state.get("created_at").and_then(Value::as_str).unwrap_or(&now_iso()),
            }))
            .unwrap_or_default()
                + "\n",
        ),
    );
    files.insert(
        META_STATE_NAME.to_string(),
        Value::String(serde_json::to_string_pretty(state).unwrap_or_default() + "\n"),
    );
    if let Some(issue_text) = issue_text {
        files.insert(
            META_ISSUE_NAME.to_string(),
            Value::String(issue_text.to_string()),
        );
    }
    files
}

fn write_meta_commit(
    issue_number: i64,
    files: &Map<String, Value>,
    meta_sha: Option<&str>,
    message: &str,
) -> Result<String, String> {
    let index = ".git/oneshot-meta-index";
    let blob_path = ".git/oneshot-meta-blob";
    let _ = std::fs::remove_file(index);
    let envs = vec![("GIT_INDEX_FILE", index.to_string())];
    let result = (|| -> Result<String, String> {
        for (name, value) in files {
            std::fs::write(blob_path, value.as_str().unwrap_or(""))
                .map_err(|error| format!("failed to write {blob_path}: {error}"))?;
            let blob = run_cmd(&["git", "hash-object", "-w", blob_path])?;
            let mut add = vec![
                "git".to_string(),
                "update-index".to_string(),
                "--add".to_string(),
                "--cacheinfo".to_string(),
                "100644".to_string(),
                blob,
                name.clone(),
            ];
            run_env(&add, &envs)?;
            let _ = add.remove(0);
        }
        let tree = run_env(&["git", "write-tree"], &envs)?;
        Ok(tree)
    })();
    let _ = std::fs::remove_file(index);
    let _ = std::fs::remove_file(blob_path);
    let tree = result?;
    let mut cmd = vec!["git".to_string()];
    cmd.extend(crate::common::commit_ident_args());
    cmd.extend([
        "commit-tree".to_string(),
        tree,
        "-m".to_string(),
        message.to_string(),
    ]);
    let tip = run_cmd(&cmd)?;
    let refname = format!("refs/heads/{}", meta_branch(issue_number));
    let lease = format!("--force-with-lease={refname}:{}", meta_sha.unwrap_or(""));
    let push_ref = format!("{tip}:{refname}");
    run_cmd(&[
        "git",
        "push",
        "--quiet",
        lease.as_str(),
        "origin",
        push_ref.as_str(),
    ])?;
    Ok(tip)
}

fn record_fingerprint(
    issue_number: i64,
    fingerprint: &str,
    state: &Value,
    issue_text: Option<&str>,
    meta_sha: Option<&str>,
) -> Result<(), String> {
    let files = meta_files(issue_number, fingerprint, state, issue_text);
    let tip = write_meta_commit(
        issue_number,
        &files,
        meta_sha,
        &format!("oneshot(#{issue_number}): record issue fingerprint"),
    )?;
    eprintln!(
        "oneshot prepare: recorded issue fingerprint {} and run state at {} ({})",
        &fingerprint[..fingerprint.len().min(12)],
        meta_branch(issue_number),
        &tip[..tip.len().min(12)]
    );
    Ok(())
}

fn persist_meta_state(state: &Value, issue_text: Option<&str>) -> String {
    let Some(issue_number) = state.get("issue").and_then(Value::as_i64) else {
        return String::new();
    };
    let Some(fingerprint) = state.get("fingerprint").and_then(Value::as_str) else {
        return String::new();
    };
    let refname = format!("refs/heads/{}", meta_branch(issue_number));
    let out = run_allow(&["git", "ls-remote", "--heads", "origin", refname.as_str()]);
    let mut meta_sha = String::new();
    for line in out.lines() {
        let mut parts = line.splitn(2, '\t');
        let candidate = parts.next().unwrap_or("");
        let name = parts.next().unwrap_or("");
        if name == refname {
            meta_sha = candidate.to_string();
        }
    }
    if meta_sha.is_empty() {
        return String::new();
    }
    let issue_text = issue_text
        .map(str::to_string)
        .or_else(|| std::fs::read_to_string(ISSUE_PATH).ok());
    let files = meta_files(issue_number, fingerprint, state, issue_text.as_deref());
    match write_meta_commit(
        issue_number,
        &files,
        Some(&meta_sha),
        &format!("oneshot(#{issue_number}): persist run state"),
    ) {
        Ok(tip) => tip,
        Err(error) => {
            eprintln!(
                "oneshot: could not persist run state to {}: {error}",
                meta_branch(issue_number)
            );
            String::new()
        }
    }
}

fn restore_run_files(issue_number: i64) -> Result<Vec<String>, String> {
    if std::path::Path::new(STATE_PATH).exists() && std::path::Path::new(ISSUE_PATH).exists() {
        return Ok(Vec::new());
    }
    let refname = format!("refs/heads/{}", meta_branch(issue_number));
    let out = run_allow(&["git", "ls-remote", "--heads", "origin", refname.as_str()]);
    let exists = out.lines().any(|line| {
        let mut parts = line.splitn(2, '\t');
        let _ = parts.next();
        parts.next().map(|name| name == refname).unwrap_or(false)
    });
    if !exists {
        return Ok(Vec::new());
    }
    run_cmd(&["git", "fetch", "--quiet", "origin", refname.as_str()])?;
    let mut restored = Vec::new();
    if !std::path::Path::new(STATE_PATH).exists() {
        let raw = run_allow(&["git", "show", &format!("FETCH_HEAD:{META_STATE_NAME}")]);
        if !raw.is_empty() {
            let state = serde_json::from_str::<Value>(&raw).ok();
            let valid = state
                .as_ref()
                .map(|value| {
                    value.is_object()
                        && value.get("issue").and_then(Value::as_i64) == Some(issue_number)
                })
                .unwrap_or(false);
            if !valid {
                return Err(format!(
                    "run state at {} is unreadable; start a new run instead of resuming this one",
                    meta_branch(issue_number)
                ));
            }
            crate::common::write_json(STATE_PATH, state.as_ref().unwrap())?;
            restored.push(STATE_PATH.to_string());
        }
    }
    if !std::path::Path::new(ISSUE_PATH).exists() {
        let raw = run_allow(&["git", "show", &format!("FETCH_HEAD:{META_ISSUE_NAME}")]);
        if !raw.is_empty() {
            std::fs::write(ISSUE_PATH, format!("{raw}\n"))
                .map_err(|error| format!("failed to write {ISSUE_PATH}: {error}"))?;
            restored.push(ISSUE_PATH.to_string());
        }
    }
    if !restored.is_empty() {
        eprintln!(
            "oneshot prepare: restored {} from {}",
            restored.join(", "),
            meta_branch(issue_number)
        );
    }
    Ok(restored)
}

fn label_request(method: &str, path: &str, body: Option<&Value>) -> bool {
    match gh_os(method, path, body, &[200, 201, 204, 404]) {
        Ok(_) => true,
        Err(error) => {
            eprintln!("oneshot: label update {method} {path} failed: {error}");
            false
        }
    }
}

fn remove_labels(owner: &str, repo: &str, issue_number: i64, labels: &[&str]) {
    for label in labels {
        label_request(
            "DELETE",
            &format!(
                "/repos/{owner}/{repo}/issues/{issue_number}/labels/{}",
                urlencode_plus(label)
            ),
            None,
        );
    }
}

fn pull_request_closes_issue(body: &str, issue_number: i64) -> bool {
    let keyword = r"(?:close[sd]?|fix(?:e[sd])?|resolve[sd]?)";
    let pattern = format!(
        r"(?i)\b{keyword}\b[ \t]*:?[ \t]+(?:https://github\.com/[^\s/]+/[^\s/]+/issues/{issue_number}\b|(?:[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+)?#{issue_number}\b)"
    );
    Regex::new(&pattern)
        .map(|re| re.is_match(body))
        .unwrap_or(false)
}

fn find_open_pull_request(
    owner: &str,
    repo: &str,
    issue_number: i64,
) -> Result<(Option<Value>, String), String> {
    let slug = format!("{owner}/{repo}");
    let branch = format!("oneshot/issue-{issue_number}");
    for page in 1..=5 {
        let query = urlencode_pairs(&[
            ("state", "open"),
            ("per_page", "100"),
            ("page", &page.to_string()),
        ]);
        let (_, pulls) = gh_os(
            "GET",
            &format!("/repos/{slug}/pulls?{query}"),
            None,
            &[200, 201, 204],
        )?;
        let pulls = pulls
            .and_then(|value| value.as_array().cloned())
            .unwrap_or_default();
        for pr in &pulls {
            let head = pr.get("head").cloned().unwrap_or_else(|| json!({}));
            let head_repo = head
                .pointer("/repo/full_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            if head.get("ref").and_then(Value::as_str).unwrap_or("") == branch
                && (head_repo.is_empty() || head_repo == slug.to_lowercase())
            {
                return Ok((Some(pr.clone()), "branch".to_string()));
            }
            if pull_request_closes_issue(
                pr.get("body").and_then(Value::as_str).unwrap_or(""),
                issue_number,
            ) {
                return Ok((Some(pr.clone()), "closes".to_string()));
            }
        }
        if pulls.len() < 100 {
            break;
        }
    }
    Ok((None, String::new()))
}

fn live_oneshot_runs(owner: &str, repo: &str, issue_number: i64) -> Option<Vec<Value>> {
    let base = std::env::var("ONESHOT_FABRO_API_BASE")
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| {
            std::env::var("FABRO_API_BASE")
                .ok()
                .filter(|value| !value.is_empty())
        })
        .unwrap_or_else(|| FABRO_API_DEFAULT.to_string())
        .trim_end_matches('/')
        .to_string();
    let mut pairs = vec![("page[limit]", "100")];
    for status in ACTIVE_RUN_STATUSES {
        pairs.push(("status", *status));
    }
    let query = urlencode_pairs(&pairs);
    let headers = vec![
        ("Accept", "application/json".to_string()),
        ("User-Agent", USER_AGENT.to_string()),
    ];
    let response = match http_send("GET", &format!("{base}/runs?{query}"), &headers, None) {
        Ok(response) => response,
        Err(error) => {
            eprintln!(
                "oneshot prepare: could not check the Fabro API for duplicate runs ({error}); continuing"
            );
            return None;
        }
    };
    if response.status >= 400 {
        eprintln!(
            "oneshot prepare: could not check the Fabro API for duplicate runs (HTTP {}); continuing",
            response.status
        );
        return None;
    }
    let payload = response.json.unwrap_or_else(|| json!({}));
    let slug = format!("{owner}/{repo}").to_lowercase();
    let pattern = Regex::new(&format!(r"(?i)issue\s*#?{issue_number}\b")).expect("goal regex");
    let mut matches = Vec::new();
    for run in payload
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
    {
        if run.pointer("/workflow/slug").and_then(Value::as_str) != Some("oneshot") {
            continue;
        }
        if run
            .pointer("/repository/name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase()
            != slug
        {
            continue;
        }
        let labels = run.get("labels").cloned().unwrap_or_else(|| json!({}));
        let labeled = if labels.is_object() {
            labels
                .get("issue")
                .or_else(|| labels.get("issue_number"))
                .map(value_text)
                .unwrap_or_default()
                .trim()
                .to_string()
        } else {
            String::new()
        };
        if labeled == issue_number.to_string()
            || pattern.is_match(run.get("goal").and_then(Value::as_str).unwrap_or(""))
        {
            matches.push(run);
        }
    }
    Some(matches)
}

fn skip_prepare(issue_number: i64, reason: &str, detail: &str) {
    let message = if detail.is_empty() {
        format!("oneshot prepare: skipping issue #{issue_number} ({reason})")
    } else {
        format!("oneshot prepare: skipping issue #{issue_number} ({reason}): {detail}")
    };
    eprintln!("{message}");
    print_context(json!({
        "outcome": "succeeded",
        "context_updates": {
            "issue_number": issue_number.to_string(),
            "skipped": "true",
            "skip_reason": reason,
        }
    }));
}

fn mark_failed(issue_number: i64, owner: &str, repo: &str) {
    remove_labels(owner, repo, issue_number, &[RUNNING_LABEL, READY_LABEL]);
    label_request(
        "POST",
        &format!("/repos/{owner}/{repo}/issues/{issue_number}/labels"),
        Some(&json!({"labels": [FAILED_LABEL]})),
    );
}

fn parse_rate_limit_hint(reason: &str) -> Option<i64> {
    let patterns = [
        r#"(?i)resets?_in_seconds['"]?\s*[:=]\s*['"]?(-?\d+)"#,
        r#"(?i)retry[-_ ]?after['"]?\s*[:=]\s*['"]?(-?\d+)"#,
    ];
    let mut hints = Vec::new();
    for pattern in patterns {
        let Ok(re) = Regex::new(pattern) else {
            continue;
        };
        for captures in re.captures_iter(reason) {
            if let Ok(value) = captures[1].parse::<i64>() {
                if value > 0 {
                    hints.push(value);
                }
            }
        }
    }
    hints.into_iter().max()
}

fn save_rate_limit_wait(state: &Value) -> Value {
    if let Err(error) = crate::common::write_json(RATE_LIMIT_WAIT_PATH, state) {
        eprintln!("oneshot wait: could not save {RATE_LIMIT_WAIT_PATH}: {error}");
    }
    state.clone()
}

fn clear_rate_limit_wait(stage: &str) {
    let mut state = load_json_file(RATE_LIMIT_WAIT_PATH);
    if let Some(object) = state.as_object_mut() {
        if object.remove(stage).is_some() {
            save_rate_limit_wait(&state);
        }
    }
}

struct WaitPlan {
    failure: String,
    sleep: f64,
    state: Value,
    waited: i64,
}

fn plan_rate_limit_wait(reason: &str, stage: &str, mut state: Value, now: f64) -> WaitPlan {
    let entry = state
        .get(stage)
        .filter(|value| value.is_object())
        .cloned()
        .unwrap_or_else(|| json!({}));
    let mut waited = entry.get("waited").and_then(Value::as_i64).unwrap_or(0);
    let mut deadline = entry.get("deadline").and_then(Value::as_f64);
    if let Some(hint) = parse_rate_limit_hint(reason) {
        let candidate = now + hint as f64;
        if deadline
            .map(|value| value <= now || candidate < value)
            .unwrap_or(true)
        {
            deadline = Some(candidate);
        }
    }
    let deadline = match deadline {
        Some(value) if value > now => value,
        _ => now + RATE_LIMIT_WAIT_BACKOFF as f64,
    };
    let remaining = (deadline - now).max(0.0);
    let budget = (RATE_LIMIT_WAIT_CAP - waited).max(0);
    if remaining > budget as f64 {
        let failure = format!(
            "provider limit exceeds wait cap: {} seconds remain but only {budget} of the {RATE_LIMIT_WAIT_CAP} second oneshot wait budget is left",
            remaining as i64
        );
        return WaitPlan {
            failure,
            sleep: 0.0,
            state,
            waited,
        };
    }
    let sleep_for = remaining.min(RATE_LIMIT_WAIT_CHUNK as f64);
    waited += sleep_for.round() as i64;
    state[stage] = json!({"deadline": deadline, "waited": waited});
    WaitPlan {
        failure: String::new(),
        sleep: sleep_for,
        state,
        waited,
    }
}

fn wait_rate_limit(args: &[String]) -> Result<(), String> {
    let stage = args.first().map(String::as_str).unwrap_or("");
    if !STAGE_RESULT_STAGES.contains(&stage) {
        return Err("usage: tools.py wait <implement|simplify|review>".to_string());
    }
    let reason = read_stdin_text();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0);
    let plan = plan_rate_limit_wait(&reason, stage, load_json_file(RATE_LIMIT_WAIT_PATH), now);
    if !plan.failure.is_empty() {
        eprintln!("oneshot wait: {}", plan.failure);
        print_context(json!({
            "outcome": "failed",
            "failure_reason": plan.failure,
            "context_updates": {
                "stage_failure": plan.failure,
                "rate_limit_wait_seconds": plan.waited.to_string(),
            }
        }));
        return Ok(());
    }
    if plan.sleep > 0.0 {
        std::thread::sleep(Duration::from_secs_f64(plan.sleep));
    }
    save_rate_limit_wait(&plan.state);
    eprintln!(
        "oneshot wait: {stage} waited {} seconds in total",
        plan.waited
    );
    print_context(json!({
        "outcome": "succeeded",
        "context_updates": {"rate_limit_wait_seconds": plan.waited.to_string()}
    }));
    Ok(())
}

fn stage_result_fields(stage: &str) -> &'static [&'static str] {
    match stage {
        "implement" | "simplify" => &[
            "impl_summary",
            "impl_files_changed",
            "impl_tests_run",
            "impl_concerns",
        ],
        "review" => &[
            "review_summary",
            "review_mechanical",
            "review_findings",
            "review_remediation",
        ],
        _ => &[],
    }
}

fn py_repr_value(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => format!("'{text}'"),
        Some(other) => other.to_string(),
        None => "None".to_string(),
    }
}

fn stage_result_error(stage: &str, result: &Value) -> String {
    if !result.is_object() {
        return "expected a JSON object".to_string();
    }
    let verdict = result.get("verdict").map(value_text).unwrap_or_default();
    if !VERDICTS.contains(&verdict.as_str()) {
        return format!(
            "invalid verdict {}; expected one of {}",
            py_repr_value(result.get("verdict")),
            VERDICTS.join(", ")
        );
    }
    let failure_class = result
        .get("failure_class")
        .map(value_text)
        .unwrap_or_default();
    if !FAILURE_CLASSES.contains(&failure_class.as_str()) {
        return format!(
            "invalid failure_class {}; expected one of {}",
            py_repr_value(result.get("failure_class")),
            FAILURE_CLASSES.join(", ")
        );
    }
    let Some(checks) = result.get("check_results").and_then(Value::as_object) else {
        return "check_results must be an object".to_string();
    };
    for (name, check) in checks {
        if !check.is_object() {
            return format!("check_results['{name}'] must be an object");
        }
        let missing: Vec<&str> = ["command", "status", "baseline_status", "reason"]
            .into_iter()
            .filter(|key| check.get(*key).is_none())
            .collect();
        if !missing.is_empty() {
            return format!("check_results['{name}'] is missing {}", missing.join(", "));
        }
        let status = check.get("status").map(value_text).unwrap_or_default();
        if !CHECK_STATUSES.contains(&status.as_str()) {
            return format!(
                "check_results['{name}'] has invalid status {}",
                py_repr_value(check.get("status"))
            );
        }
        let baseline = check
            .get("baseline_status")
            .map(value_text)
            .unwrap_or_default();
        if !BASELINE_STATUSES.contains(&baseline.as_str()) {
            return format!(
                "check_results['{name}'] has invalid baseline_status {}",
                py_repr_value(check.get("baseline_status"))
            );
        }
        for key in ["command", "reason"] {
            if !check.get(key).map(Value::is_string).unwrap_or(false) {
                return format!("check_results['{name}'].{key} must be a string");
            }
        }
    }
    for field in stage_result_fields(stage)
        .iter()
        .chain(["stage_failure"].iter())
    {
        if let Some(value) = result.get(*field) {
            if !value.is_string() {
                return format!("{field} must be a string");
            }
        }
    }
    String::new()
}

fn with_triage_findings(result: &Value, detail: &str) -> String {
    let findings = result
        .get("impl_concerns")
        .map(value_text)
        .unwrap_or_default();
    let findings = findings.trim();
    if findings.is_empty() || detail.contains(findings) {
        return detail.to_string();
    }
    if detail.is_empty() {
        findings.to_string()
    } else {
        format!("{detail}\n\n{findings}")
    }
}

fn normalize_stage_result(stage: &str, result: &Value) -> Value {
    let verdict = result.get("verdict").map(value_text).unwrap_or_default();
    let failure_class = result
        .get("failure_class")
        .map(value_text)
        .unwrap_or_default();
    let mut updates = Map::new();
    updates.insert("verdict".to_string(), json!(verdict));
    updates.insert("failure_class".to_string(), json!(failure_class));
    updates.insert(
        "failure_class_ok".to_string(),
        json!(if failure_class == "none" {
            "true"
        } else {
            "false"
        }),
    );
    for field in stage_result_fields(stage) {
        updates.insert((*field).to_string(), json!(truthy_text(result.get(*field))));
    }
    if stage == "implement" || stage == "simplify" {
        updates.insert(
            "impl_status".to_string(),
            json!(if verdict == "APPROVED" {
                "READY"
            } else {
                "BLOCKED"
            }),
        );
    }
    let mut detail = truthy_text(result.get("stage_failure")).trim().to_string();
    if detail.is_empty() && (verdict != "APPROVED" || failure_class != "none") {
        detail = format!("{stage}: verdict {verdict} with failure_class {failure_class}");
    }
    updates.insert("stage_failure".to_string(), json!(detail));
    if stage == "implement" && updates["impl_status"] == "BLOCKED" {
        if load_json_file(STATE_PATH)
            .get("issue_mode")
            .and_then(Value::as_str)
            == Some("triage")
        {
            updates.insert(
                "stage_failure".to_string(),
                json!(with_triage_findings(result, &detail)),
            );
        }
    }
    if failure_class == "rate_limit" {
        updates.insert(
            "failure_reason".to_string(),
            updates
                .get("stage_failure")
                .cloned()
                .unwrap_or_else(|| json!("")),
        );
    } else {
        updates.insert("failure_reason".to_string(), json!(""));
        clear_rate_limit_wait(stage);
    }
    Value::Object(updates)
}

fn write_review_record(updates: &Value) {
    let record = json!({
        "stage": "review",
        "verdict": updates.get("verdict").cloned().unwrap_or(Value::Null),
        "stage_failure": updates.get("stage_failure").cloned().unwrap_or(Value::Null),
        "review_findings": updates.get("review_findings").cloned().unwrap_or(Value::Null),
        "review_remediation": updates.get("review_remediation").cloned().unwrap_or(Value::Null),
    });
    if let Err(error) = crate::common::write_json_newline(REVIEW_PATH, &record) {
        eprintln!("normalize: could not write {REVIEW_PATH}: {error}");
    }
}

fn normalize(args: &[String]) -> Result<(), String> {
    let stage = args.first().map(String::as_str).unwrap_or("");
    if !STAGE_RESULT_STAGES.contains(&stage) {
        return Err("usage: tools.py normalize <implement|simplify|review>".to_string());
    }
    let raw = read_stdin_text();
    if raw.is_empty() {
        return Err(format!(
            "normalize: {stage} result was empty; the agent did not emit the typed result"
        ));
    }
    let result = match serde_json::from_str::<Value>(&raw) {
        Ok(value) => match value {
            Value::String(text) => serde_json::from_str::<Value>(&text)
                .map_err(|error| format!("normalize: {stage} result is not valid JSON: {error}"))?,
            other => other,
        },
        Err(error) => {
            return Err(format!(
                "normalize: {stage} result is not valid JSON: {error}"
            ))
        }
    };
    let error = stage_result_error(stage, &result);
    if !error.is_empty() {
        return Err(format!("normalize: {stage} result rejected: {error}"));
    }
    let updates = normalize_stage_result(stage, &result);
    if stage == "review" {
        write_review_record(&updates);
    }
    print_context(json!({"outcome": "succeeded", "context_updates": updates}));
    Ok(())
}

fn record_stage_failure(stage: &str, detail: &str) {
    let detail = if detail.trim().is_empty() {
        "the stage exited with a failure status".to_string()
    } else {
        detail.trim().to_string()
    };
    let record = json!({"stage": stage, "detail": detail, "recorded_at": now_iso()});
    if let Err(error) = crate::common::write_json_newline(STAGE_FAILURE_PATH, &record) {
        eprintln!("oneshot: could not record the failing stage: {error}");
    }
}

fn load_state_for_issue(issue_number: i64) -> Value {
    if !std::path::Path::new(STATE_PATH).exists() {
        return json!({});
    }
    match crate::common::read_json(STATE_PATH) {
        Ok(state) if state.get("issue").and_then(Value::as_i64) == Some(issue_number) => state,
        _ => json!({}),
    }
}

fn failure_stage(message: &str, marker: &Value, review: &Value) -> String {
    if let Some(stage) = marker.get("stage").and_then(Value::as_str) {
        if FAILURE_STAGES.contains(&stage) {
            return stage.to_string();
        }
    }
    if let Ok(re) = Regex::new(r"^\s*([A-Za-z_]+)\s*:") {
        if let Some(captures) = re.captures(message) {
            let candidate = captures[1].to_lowercase();
            if FAILURE_STAGES.contains(&candidate.as_str()) {
                return candidate;
            }
        }
    }
    if let Some(stage) = review.get("stage").and_then(Value::as_str) {
        if FAILURE_STAGES.contains(&stage) {
            return stage.to_string();
        }
    }
    "unknown".to_string()
}

fn baseline_report(state: &Value) -> String {
    let results = state.get("baseline_results").and_then(Value::as_array);
    let Some(results) = results else {
        return "No baseline checks were recorded for this run.".to_string();
    };
    if results.is_empty() {
        return "No baseline checks were recorded for this run.".to_string();
    }
    let count = |status: &str| {
        results
            .iter()
            .filter(|item| item.get("status").and_then(Value::as_str) == Some(status))
            .count()
    };
    let mut lines = vec![format!(
        "{} passed, {} failed, {} unknown.",
        count("passed"),
        count("failed"),
        count("unknown")
    )];
    for item in results {
        if item.get("status").and_then(Value::as_str) == Some("passed") {
            continue;
        }
        let mut reason = item
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if reason.len() > DETAIL_LIMIT {
            reason = format!("{}...", &reason[..DETAIL_LIMIT]);
        }
        lines.push(format!(
            "- `{}` — {}{}",
            item.get("command")
                .and_then(Value::as_str)
                .unwrap_or("unknown check"),
            item.get("status")
                .and_then(Value::as_str)
                .unwrap_or("unknown"),
            if reason.is_empty() {
                String::new()
            } else {
                format!(": {reason}")
            }
        ));
    }
    lines.join("\n")
}

fn environment_report(state: &Value) -> String {
    let blocker = state
        .get("environment_blocker")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if !blocker.is_empty() {
        format!("Blocked: {blocker}")
    } else if state
        .get("baseline_sha")
        .and_then(Value::as_str)
        .map(|value| !value.is_empty())
        .unwrap_or(false)
    {
        "Healthy: network, Nix inputs, and provider preflight passed.".to_string()
    } else {
        "Unknown: the preflight did not complete.".to_string()
    }
}

fn pull_request_report(pr: &Value) -> String {
    let number = pr.get("number").and_then(Value::as_i64);
    let Some(number) = number else {
        return "No open pull request.".to_string();
    };
    let state = if pr.get("draft").and_then(Value::as_bool).unwrap_or(false) {
        "draft"
    } else {
        "ready for review"
    };
    format!("#{number} ({state})")
}

fn build_failure_report(
    issue_number: i64,
    state: &Value,
    stage_failure: &str,
    marker: &Value,
    review: &Value,
    pr: &Value,
) -> (String, String, String) {
    let marker_detail = marker
        .get("detail")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let mut detail = if !marker_detail.is_empty() {
        marker_detail
    } else {
        stage_failure.trim().to_string()
    };
    if detail.is_empty() {
        detail = "The failing stage did not report a reason; the run events and .git/oneshot-state.json hold the remaining evidence.".to_string();
    }
    let stage = failure_stage(&detail, marker, review);
    let findings = review
        .get("review_findings")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let remediation = review
        .get("review_remediation")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let review_text = if stage != "review" {
        "No review findings were recorded for this run.".to_string()
    } else if !findings.is_empty() || !remediation.is_empty() {
        let mut parts = Vec::new();
        if !findings.is_empty() {
            parts.push(format!("Findings:\n{findings}"));
        }
        if !remediation.is_empty() {
            parts.push(format!("Remediation:\n{remediation}"));
        }
        parts.join("\n\n")
    } else {
        "The reviewer did not write a structured record; the concrete failure above contains its findings.".to_string()
    };
    let issue_url = state
        .get("issue_url")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("#{issue_number}"));
    let baseline = state
        .get("baseline_sha")
        .and_then(Value::as_str)
        .unwrap_or("");
    let baseline_short = if baseline.is_empty() {
        "unknown".to_string()
    } else {
        baseline[..baseline.len().min(12)].to_string()
    };
    let lines = vec![
        format!("# Oneshot failure: issue #{issue_number}"),
        String::new(),
        format!("- **Stage:** {stage}"),
        format!("- **Issue:** {issue_url}"),
        format!("- **Baseline commit:** {baseline_short}"),
        format!("- **Pull request:** {}", pull_request_report(pr)),
        String::new(),
        "## Concrete failure".to_string(),
        String::new(),
        detail.clone(),
        String::new(),
        "## Review findings and remediation".to_string(),
        String::new(),
        review_text,
        String::new(),
        "## Baseline status".to_string(),
        String::new(),
        baseline_report(state),
        String::new(),
        "## Environment status".to_string(),
        String::new(),
        environment_report(state),
        String::new(),
    ];
    let mut report = lines.join("\n");
    if report.len() > REPORT_LIMIT {
        report = format!(
            "{}\n\n... (truncated; see the run events)\n",
            &report[..REPORT_LIMIT]
        );
    }
    (report, stage, detail)
}

fn write_failure_report(report: &str, detail: &str) {
    if let Err(error) = std::fs::write(FAILURE_PATH, report) {
        eprintln!("oneshot failure summary: could not write {FAILURE_PATH}: {error}");
    } else if let Err(error) = std::fs::write(FAILURE_REASON_PATH, format!("{}\n", detail.trim())) {
        eprintln!("oneshot failure summary: could not write {FAILURE_PATH}: {error}");
    }
}

fn post_failure_report(owner: &str, repo: &str, issue_number: i64, report: &str, pr: &Value) {
    let mut targets = vec![("issue", issue_number)];
    if let Some(number) = pr.get("number").and_then(Value::as_i64) {
        targets.push(("pull request", number));
    }
    for (label, number) in targets {
        match gh_os(
            "POST",
            &format!("/repos/{owner}/{repo}/issues/{number}/comments"),
            Some(&json!({"body": report})),
            &[200, 201, 204],
        ) {
            Ok(_) => eprintln!("oneshot failure summary: posted the comment on {label} #{number}"),
            Err(error) => eprintln!(
                "oneshot failure summary: could not comment on {label} #{number}: {error}"
            ),
        }
    }
}

fn report_failure(
    issue_number: i64,
    state: &Value,
    stage_failure: &str,
    pr: &Value,
    owner: &str,
    repo: &str,
    use_marker: bool,
) -> String {
    let marker = if use_marker {
        load_json_file(STAGE_FAILURE_PATH)
    } else {
        json!({})
    };
    let review = load_json_file(REVIEW_PATH);
    let (report, stage, detail) =
        build_failure_report(issue_number, state, stage_failure, &marker, &review, pr);
    write_failure_report(&report, &detail);
    eprintln!("oneshot failure summary: wrote {FAILURE_PATH} (stage: {stage})");
    if !owner.is_empty() && !repo.is_empty() {
        post_failure_report(owner, repo, issue_number, &report, pr);
    }
    detail
}

fn push_failure_checkpoint(state: &Value) -> String {
    let Some(issue_number) = state.get("issue").and_then(Value::as_i64) else {
        return String::new();
    };
    let Some(baseline) = state.get("baseline_sha").and_then(Value::as_str) else {
        return String::new();
    };
    if run_allow(&["git", "rev-parse", "--git-dir"]).is_empty() {
        return String::new();
    }
    let _ = run_allow(&["git", "add", "-A"]);
    let tree = run_allow(&["git", "write-tree"]);
    if tree.is_empty() {
        return String::new();
    }
    let diff = run_output(&["git", "diff", "--quiet", baseline, tree.as_str()]).ok();
    if diff.map(|output| output.status.success()).unwrap_or(false) {
        return String::new();
    }
    let branch = format!("oneshot/issue-{issue_number}");
    let refname = format!("refs/heads/{branch}");
    let out = run_allow(&["git", "ls-remote", "--heads", "origin", refname.as_str()]);
    let mut remote_sha = String::new();
    for line in out.lines() {
        let mut parts = line.splitn(2, '\t');
        let candidate = parts.next().unwrap_or("");
        let name = parts.next().unwrap_or("");
        if name == refname {
            remote_sha = candidate.to_string();
        }
    }
    let mut parent = baseline.to_string();
    if !remote_sha.is_empty() {
        let _ = run_allow(&["git", "fetch", "--quiet", "origin", refname.as_str()]);
        let fetched = run_allow(&["git", "rev-parse", "FETCH_HEAD"]);
        if !fetched.is_empty() {
            parent = fetched;
        }
    }
    let mut cmd = vec!["git".to_string()];
    cmd.extend(crate::common::commit_ident_args());
    cmd.extend([
        "commit-tree".to_string(),
        tree,
        "-p".to_string(),
        parent,
        "-m".to_string(),
        format!("oneshot(#{issue_number}): checkpoint a failed run"),
    ]);
    let commit = match run_output(&cmd) {
        Ok(output) if output.status.success() => stdout_trim(&output),
        _ => String::new(),
    };
    if commit.is_empty() {
        return String::new();
    }
    let lease = format!("--force-with-lease={refname}:{remote_sha}");
    let push_ref = format!("{commit}:{refname}");
    let _ = run_output(&[
        "git",
        "push",
        "--quiet",
        lease.as_str(),
        "origin",
        push_ref.as_str(),
    ]);
    branch
}

fn fail(args: &[String]) -> Result<(), String> {
    let issue_number = parse_issue_number(args.first().map(String::as_str).unwrap_or(""))?;
    let stage_failure = read_stdin_text();
    let state = load_state_for_issue(issue_number);
    let (owner, repo) = origin_repo().unwrap_or_default();
    let mut pr = Value::Null;
    if !owner.is_empty() && !repo.is_empty() {
        match find_open_pull_request(&owner, &repo, issue_number) {
            Ok((found, _)) => {
                if let Some(found) = found {
                    pr = found;
                }
            }
            Err(error) => {
                eprintln!("oneshot fail: could not check for an open pull request: {error}")
            }
        }
        let branch = push_failure_checkpoint(&state);
        if !branch.is_empty() {
            eprintln!("oneshot fail: pushed checkpoint branch {branch}");
        }
    }
    let detail = report_failure(
        issue_number,
        &state,
        &stage_failure,
        &pr,
        &owner,
        &repo,
        true,
    );
    let _ = std::fs::remove_file(STAGE_FAILURE_PATH);
    if !owner.is_empty() && !repo.is_empty() {
        mark_failed(issue_number, &owner, &repo);
        eprintln!("oneshot fail: issue #{issue_number} labelled {FAILED_LABEL} for triage");
    }
    println!("{detail}");
    Ok(())
}

fn prepare(args: &[String]) -> Result<(), String> {
    let issue_number = parse_issue_number(args.first().map(String::as_str).unwrap_or(""))?;
    let blocker = github_reachability_blocker();
    if !blocker.is_empty() {
        let resolved = save_environment_blocker(issue_number, &blocker, true)?;
        let blocker = if resolved.is_empty() {
            blocker
        } else {
            resolved
        };
        eprintln!("oneshot prepare: environment blocked: {blocker}");
        print_context(json!({
            "outcome": "succeeded",
            "context_updates": {
                "preflight_status": "BLOCKED",
                "environment_blocker": blocker,
                "stage_failure": format!("prepare: environment preflight: {blocker}"),
            }
        }));
        return Ok(());
    }
    let (owner, repo) = origin_repo()?;
    run_cmd(&["git", "fetch", "--prune", "--quiet", "origin"])?;
    restore_run_files(issue_number)?;
    let (_, issue) = gh_os(
        "GET",
        &format!("/repos/{owner}/{repo}/issues/{issue_number}"),
        None,
        &[200, 201, 204],
    )?;
    let issue = issue.unwrap_or_else(|| json!({}));
    if issue.get("pull_request").is_some() {
        return Err(format!("#{issue_number} is a pull request, not an issue"));
    }
    let labels: Vec<String> = issue
        .get("labels")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("name").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if issue.get("state").and_then(Value::as_str).unwrap_or("") != "open" {
        remove_labels(&owner, &repo, issue_number, &[READY_LABEL, RUNNING_LABEL]);
        skip_prepare(
            issue_number,
            "closed",
            &format!(
                "state is {}",
                issue.get("state").and_then(Value::as_str).unwrap_or("")
            ),
        );
        return Ok(());
    }
    let title = issue
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if title.is_empty() {
        return Err(format!("issue #{issue_number} has an empty title"));
    }
    let mode = issue_mode(&title, issue.get("body").and_then(Value::as_str), &labels);
    let (pull, pull_reason) = find_open_pull_request(&owner, &repo, issue_number)?;
    if let Some(pull) = pull {
        remove_labels(&owner, &repo, issue_number, &[READY_LABEL, RUNNING_LABEL]);
        let detail = format!(
            "open PR #{} {}",
            pull.get("number").map(value_text).unwrap_or_default(),
            if pull_reason == "branch" {
                "tracks the oneshot branch"
            } else {
                "closes the issue"
            }
        );
        skip_prepare(issue_number, "pull_request", &detail);
        return Ok(());
    }
    let mut state_opt = if std::path::Path::new(STATE_PATH).exists() {
        crate::common::read_json(STATE_PATH).ok()
    } else {
        None
    };
    if let Some(state) = &state_opt {
        if state.get("issue").and_then(Value::as_i64) != Some(issue_number) {
            return Err(format!(
                "state file {STATE_PATH} describes issue {}, not #{issue_number}; start a fresh run",
                state.get("issue").map(value_text).unwrap_or_default()
            ));
        }
    }
    if state_opt
        .as_ref()
        .and_then(|state| state.get("preflight_only"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        state_opt = None;
    }
    if state_opt.is_none() {
        if let Some(live) = live_oneshot_runs(&owner, &repo, issue_number) {
            if live.len() > 1 {
                skip_prepare(
                    issue_number,
                    "superseded",
                    &format!("{} live oneshot runs", live.len()),
                );
                return Ok(());
            }
        }
    }
    let fingerprint = issue_fingerprint(&title, issue.get("body").and_then(Value::as_str));
    let (meta, meta_sha) = load_meta(issue_number)?;
    if let Some(state) = &state_opt {
        let Some(meta_value) = &meta else {
            return Err(format!(
                "run state for issue #{issue_number} exists but no fingerprint is recorded at {}; cannot verify it matches the current issue (start a new run instead of resuming this one)",
                meta_branch(issue_number)
            ));
        };
        let recorded = meta_value
            .get("fingerprint")
            .and_then(Value::as_str)
            .unwrap_or("");
        if recorded != fingerprint {
            return Err(format!(
                "issue #{issue_number} changed after this oneshot run started (fingerprint {} recorded {}, current {}); start a new run instead of resuming this one",
                &recorded[..recorded.len().min(12)],
                meta_value.get("recorded_at").and_then(Value::as_str).unwrap_or("unknown"),
                &fingerprint[..fingerprint.len().min(12)]
            ));
        }
        if let Some(state_fp) = state.get("fingerprint").and_then(Value::as_str) {
            if !state_fp.is_empty() && state_fp != recorded {
                return Err(format!(
                    "run state for issue #{issue_number} does not match the fingerprint recorded at {}; start a new run instead of resuming this one",
                    meta_branch(issue_number)
                ));
            }
        }
    } else {
        let branch = format!("oneshot/issue-{issue_number}");
        let refname = format!("refs/heads/{branch}");
        if !run_allow(&["git", "ls-remote", "--heads", "origin", refname.as_str()]).is_empty() {
            if meta.is_none() {
                return Err(format!(
                    "branch {branch} exists for issue #{issue_number} but no fingerprint is recorded at {}; cannot verify the branch matches the current issue (delete the branch and its pull request to regenerate)",
                    meta_branch(issue_number)
                ));
            }
            let recorded = meta
                .as_ref()
                .and_then(|value| value.get("fingerprint"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if recorded != fingerprint {
                return Err(format!(
                    "issue #{issue_number} changed after branch {branch} was published (fingerprint {} recorded {}, current {}); delete the branch and its pull request to regenerate",
                    &recorded[..recorded.len().min(12)],
                    meta.as_ref().and_then(|value| value.get("recorded_at")).and_then(Value::as_str).unwrap_or("unknown"),
                    &fingerprint[..fingerprint.len().min(12)]
                ));
            }
        }
    }
    let mut persist_meta = false;
    let mut state = if let Some(state) = state_opt {
        state
    } else {
        let missing: Vec<&str> = [READY_LABEL, TYPE_LABEL]
            .into_iter()
            .filter(|label| !labels.iter().any(|item| item == label))
            .collect();
        if !missing.is_empty() {
            let mut sorted = labels.clone();
            sorted.sort();
            return Err(format!(
                "issue #{issue_number} is not labelled {} (labels: {}); only correctly labelled oneshots may run",
                missing.join(" + "),
                if sorted.is_empty() { "(none)".to_string() } else { sorted.join(", ") }
            ));
        }
        persist_meta = meta
            .as_ref()
            .and_then(|value| value.get("fingerprint"))
            .and_then(Value::as_str)
            != Some(fingerprint.as_str());
        label_request(
            "DELETE",
            &format!(
                "/repos/{owner}/{repo}/issues/{issue_number}/labels/{}",
                urlencode_plus(FAILED_LABEL)
            ),
            None,
        );
        gh_os(
            "POST",
            &format!("/repos/{owner}/{repo}/issues/{issue_number}/labels"),
            Some(&json!({"labels": [RUNNING_LABEL]})),
            &[200, 201, 204],
        )?;
        gh_os(
            "DELETE",
            &format!(
                "/repos/{owner}/{repo}/issues/{issue_number}/labels/{}",
                urlencode_plus(READY_LABEL)
            ),
            None,
            &[200, 201, 204],
        )?;
        json!({
            "issue": issue_number,
            "issue_title": title,
            "issue_url": issue.get("html_url").and_then(Value::as_str).unwrap_or(""),
            "repo": format!("{owner}/{repo}"),
            "trunk": detect_trunk(),
            "baseline_sha": run_cmd(&["git", "rev-parse", "HEAD"])?,
            "issue_mode": mode,
            "simplify_round": 0,
            "created_at": now_iso(),
            "fingerprint": fingerprint,
        })
    };
    if state.get("preflight_only").is_some() {
        if let Some(object) = state.as_object_mut() {
            object.remove("preflight_only");
            object.remove("environment_blocker");
        }
    } else {
        label_request(
            "DELETE",
            &format!(
                "/repos/{owner}/{repo}/issues/{issue_number}/labels/{}",
                urlencode_plus(FAILED_LABEL)
            ),
            None,
        );
        gh_os(
            "POST",
            &format!("/repos/{owner}/{repo}/issues/{issue_number}/labels"),
            Some(&json!({"labels": [RUNNING_LABEL]})),
            &[200, 201, 204],
        )?;
    }
    state["issue_title"] = json!(title);
    state["issue_url"] = json!(issue.get("html_url").and_then(Value::as_str).unwrap_or(""));
    state["issue_mode"] = json!(mode);
    write_issue_file(&issue, &owner, &repo, &labels)?;
    save_state(&state)?;
    if persist_meta {
        let issue_text = std::fs::read_to_string(ISSUE_PATH).unwrap_or_default();
        record_fingerprint(
            issue_number,
            &fingerprint,
            &state,
            Some(&issue_text),
            meta_sha.as_deref(),
        )?;
    }
    let baseline_sha = state
        .get("baseline_sha")
        .and_then(Value::as_str)
        .unwrap_or("");
    eprintln!(
        "oneshot prepare: issue=#{issue_number} trunk={} baseline={} fingerprint={}",
        state.get("trunk").and_then(Value::as_str).unwrap_or(""),
        &baseline_sha[..baseline_sha.len().min(12)],
        &fingerprint[..fingerprint.len().min(12)]
    );
    print_context(json!({"context_updates": {
        "issue_number": issue_number.to_string(),
        "issue_title": title,
        "trunk": state.get("trunk").cloned().unwrap_or(Value::Null),
        "baseline_sha": state.get("baseline_sha").cloned().unwrap_or(Value::Null),
        "issue_mode": mode,
    }}));
    Ok(())
}

fn shlex_join(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            if !arg.is_empty()
                && arg
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || "_-./:@%+=,".contains(ch))
            {
                arg.clone()
            } else {
                format!("'{}'", arg.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn baseline_command(command: &[String], cwd: &str, deadline: f64, timeout: f64) -> Value {
    let label = shlex_join(command);
    let remaining = deadline - monotonic_now();
    if remaining <= 0.0 {
        return json!({"command": label, "status": "unknown", "reason": "baseline time budget exhausted"});
    }
    let timeout_limit = timeout.min(remaining);
    let mut cmd = Command::new(&command[0]);
    cmd.args(&command[1..])
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE");
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(error) => {
            return json!({"command": label, "status": "unknown", "reason": error.to_string()})
        }
    };
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed().as_secs_f64() >= timeout_limit {
                    let _ = child.kill();
                    let _ = child.wait();
                    return json!({"command": label, "status": "unknown", "reason": "timed out"});
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => {
                return json!({"command": label, "status": "unknown", "reason": error.to_string()})
            }
        }
    };
    let output = child
        .wait_with_output()
        .unwrap_or_else(|_| std::process::Output {
            status,
            stdout: Vec::new(),
            stderr: Vec::new(),
        });
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{stderr}\n{stdout}").trim().to_string();
    let (status_label, reason) = if output.status.success() {
        ("passed".to_string(), "exit 0".to_string())
    } else if Regex::new(r"(?i)could not resolve|temporary failure in name resolution|network is unreachable|connection timed out|unable to access .*could not resolve")
        .map(|re| re.is_match(&combined))
        .unwrap_or(false)
    {
        let tail: String = combined.chars().rev().take(1000).collect::<String>().chars().rev().collect();
        ("unknown".to_string(), format!("network unavailable: {tail}"))
    } else if command.first().map(|value| value == "nix").unwrap_or(false)
        && combined.to_lowercase().contains("error:")
    {
        let tail: String = combined.chars().rev().take(1000).collect::<String>().chars().rev().collect();
        ("unknown".to_string(), format!("Nix flake could not be evaluated in this sandbox: {tail}"))
    } else {
        let code = output.status.code().unwrap_or(1);
        let tail: String = combined.chars().rev().take(1000).collect::<String>().chars().rev().collect();
        (
            "failed".to_string(),
            format!(
                "exit {code}{}",
                if combined.is_empty() { String::new() } else { format!(": {tail}") }
            ),
        )
    };
    json!({"command": label, "status": status_label, "reason": reason})
}

fn monotonic_now() -> f64 {
    use std::sync::OnceLock;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

fn baseline() -> Result<(), String> {
    let mut state = load_state()?;
    let baseline_sha = state
        .get("baseline_sha")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if baseline_sha.is_empty() {
        return Err(format!(
            "state file {STATE_PATH} has no baseline_sha; start a fresh run"
        ));
    }
    let commit_ref = format!("{baseline_sha}^{{commit}}");
    run_cmd(&["git", "cat-file", "-e", commit_ref.as_str()])?;
    let parent_ref = format!("{baseline_sha}^");
    let parent = run_allow(&["git", "rev-parse", "--verify", parent_ref.as_str()]);
    let diff_check: Vec<String> = if !parent.is_empty() {
        vec![
            "git".to_string(),
            "diff".to_string(),
            "--check".to_string(),
            parent,
            baseline_sha.clone(),
        ]
    } else {
        let empty_tree = run_cmd(&["git", "hash-object", "-t", "tree", "/dev/null"])?;
        vec![
            "git".to_string(),
            "diff".to_string(),
            "--check".to_string(),
            empty_tree,
            baseline_sha.clone(),
        ]
    };
    let workflow_paths = run_cmd(&[
        "git",
        "ls-tree",
        "-r",
        "--name-only",
        baseline_sha.as_str(),
        "--",
        ".fabro/workflows",
    ])?;
    let validations: Vec<Vec<String>> = workflow_paths
        .lines()
        .filter(|path| path.ends_with("/workflow.fabro"))
        .map(|path| {
            vec![
                "fabro".to_string(),
                "validate".to_string(),
                "--quiet".to_string(),
                "--no-upgrade-check".to_string(),
                path.to_string(),
            ]
        })
        .collect();
    let mut checks: Vec<(Option<Vec<String>>, f64)> = vec![
        (
            Some(vec![
                "python3".to_string(),
                "tests/dependency-cooldown/cooldown.test.py".to_string(),
            ]),
            BASELINE_TEST_TIMEOUT,
        ),
        (
            Some(vec![
                "python3".to_string(),
                "tests/fabro-workflows/model-fallbacks.test.py".to_string(),
            ]),
            BASELINE_TEST_TIMEOUT,
        ),
        (Some(diff_check), 15.0),
    ];
    for validation in validations {
        checks.push((Some(validation), BASELINE_VALIDATE_TIMEOUT));
    }
    let nix_path = which("nix");
    let mut nix_reason: Option<String> = None;
    if nix_path.is_none() {
        nix_reason = Some("nix is not installed".to_string());
    } else {
        let args = vec![
            "nix".to_string(),
            "eval".to_string(),
            "--impure".to_string(),
            "--raw".to_string(),
            "--expr".to_string(),
            "builtins.currentSystem".to_string(),
        ];
        let envs = vec![
            ("GIT_DIR".to_string(), None),
            ("GIT_WORK_TREE".to_string(), None),
        ];
        let result = run_with_timeout(&args, 15.0, Some(&envs));
        let system = String::from_utf8_lossy(&result.stdout).trim().to_string();
        if result.error.is_some() || result.timed_out {
            nix_reason = Some(format!(
                "Nix evaluator unavailable: {}",
                result.error.unwrap_or_else(|| "timed out".to_string())
            ));
        } else if !result.status.success() || !BASELINE_NIX_SYSTEMS.contains(&system.as_str()) {
            let detail = if !result.stderr.is_empty() {
                String::from_utf8_lossy(&result.stderr).trim().to_string()
            } else if !system.is_empty() {
                system
            } else {
                "unsupported system".to_string()
            };
            let tail: String = detail
                .chars()
                .rev()
                .take(1000)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            nix_reason = Some(format!("Nix flake cannot be evaluated here: {tail}"));
        }
    }
    checks.push((
        if nix_reason.is_none() {
            Some(vec![
                "nix".to_string(),
                "flake".to_string(),
                "check".to_string(),
                "--no-build".to_string(),
            ])
        } else {
            None
        },
        BASELINE_NIX_TIMEOUT,
    ));
    let deadline = monotonic_now() + BASELINE_BUDGET;
    let mut results = Vec::new();
    let worktree_error;
    let remove_error;
    let temp = std::env::temp_dir().join(format!(
        "oneshot-baseline-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    ));
    let checkout = temp.join("checkout");
    let add = std::process::Command::new("git")
        .args(["worktree", "add", "--quiet", "--detach"])
        .arg(&checkout)
        .arg(&baseline_sha)
        .output();
    worktree_error = match add {
        Ok(output) if output.status.success() => String::new(),
        Ok(output) => stderr_trim(&output),
        Err(error) => error.to_string(),
    };
    for (command, timeout) in &checks {
        match command {
            None => results.push(json!({
                "command": "nix flake check --no-build",
                "status": "unknown",
                "reason": nix_reason.clone().unwrap_or_else(|| "Nix evaluation unavailable".to_string()),
            })),
            Some(command) if !worktree_error.is_empty() => results.push(json!({
                "command": shlex_join(command),
                "status": "unknown",
                "reason": format!("could not create baseline worktree: {}", worktree_error.chars().rev().take(1000).collect::<String>().chars().rev().collect::<String>()),
            })),
            Some(command) if (command[0] == "fabro" || command[0] == "nix") && which(&command[0]).is_none() => {
                results.push(json!({
                    "command": shlex_join(command),
                    "status": "unknown",
                    "reason": format!("{} is not installed", command[0]),
                }))
            }
            Some(command) => results.push(baseline_command(
                command,
                checkout.to_str().unwrap_or("."),
                deadline,
                *timeout,
            )),
        }
    }
    let remove = if worktree_error.is_empty() {
        std::process::Command::new("git")
            .args(["worktree", "remove", "--force"])
            .arg(&checkout)
            .output()
    } else {
        Ok(std::process::Output {
            status: Command::new("true")
                .status()
                .unwrap_or_else(|_| exit_status_failure()),
            stdout: Vec::new(),
            stderr: Vec::new(),
        })
    };
    remove_error = match remove {
        Ok(output) if output.status.success() => String::new(),
        Ok(output) => stderr_trim(&output),
        Err(error) => error.to_string(),
    };
    if !worktree_error.is_empty() || !remove_error.is_empty() {
        let reason = if !worktree_error.is_empty() {
            worktree_error
        } else {
            remove_error
        };
        results.push(json!({
            "command": "git worktree cleanup <baseline-worktree>",
            "status": "unknown",
            "reason": format!("could not clean up baseline worktree: {}", reason.chars().rev().take(1000).collect::<String>().chars().rev().collect::<String>()),
        }));
    }
    state["baseline_results"] = Value::Array(results.clone());
    save_state(&state)?;
    persist_meta_state(&state, None);
    let count = |status: &str| {
        results
            .iter()
            .filter(|item| item.get("status").and_then(Value::as_str) == Some(status))
            .count()
    };
    eprintln!(
        "oneshot baseline: {} passed, {} failed, {} unknown",
        count("passed"),
        count("failed"),
        count("unknown")
    );
    print_context(
        json!({"outcome": "succeeded", "context_updates": {"baseline_status": "RECORDED"}}),
    );
    Ok(())
}

fn which(program: &str) -> Option<String> {
    let path = std::env::var("PATH").unwrap_or_default();
    for directory in std::env::split_paths(&path) {
        let candidate = directory.join(program);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().to_string());
        }
    }
    None
}

fn check() -> Result<(), String> {
    let mut state = load_state()?;
    let baseline = state
        .get("baseline_sha")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if baseline.is_empty() {
        return Err(format!(
            "state file {STATE_PATH} has no baseline_sha; start a fresh run"
        ));
    }
    run_cmd(&["git", "add", "-A"])?;
    let out = run_cmd(&["git", "diff", "--cached", "--numstat", baseline.as_str()])?;
    let mut added = 0i64;
    let mut deleted = 0i64;
    let mut files = 0i64;
    for line in out.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 3 {
            continue;
        }
        files += 1;
        if parts[0] == "-" || parts[1] == "-" {
            continue;
        }
        added += parts[0].parse::<i64>().unwrap_or(0);
        deleted += parts[1].parse::<i64>().unwrap_or(0);
    }
    let lines = added + deleted;
    if files == 0 {
        return Err(format!(
            "no changes vs baseline {}; the implementation stage produced nothing to publish",
            &baseline[..baseline.len().min(12)]
        ));
    }
    state["last_diff_lines"] = json!(lines);
    state["last_diff_files"] = json!(files);
    if lines < DIFF_LIMIT {
        save_state(&state)?;
        persist_meta_state(&state, None);
        eprintln!(
            "oneshot check: {lines} lines across {files} files; under the {DIFF_LIMIT}-line limit"
        );
        print_context(json!({"context_updates": {
            "over_limit": "false",
            "diff_lines": lines.to_string(),
            "diff_files": files.to_string(),
        }}));
        return Ok(());
    }
    let round = state
        .get("simplify_round")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        + 1;
    state["simplify_round"] = json!(round);
    let can_simplify = round <= MAX_SIMPLIFY_ROUNDS;
    save_state(&state)?;
    persist_meta_state(&state, None);
    eprintln!(
        "oneshot check: {lines} lines across {files} files; over the {DIFF_LIMIT}-line limit (simplify round {round} of {MAX_SIMPLIFY_ROUNDS})"
    );
    let mut updates = Map::new();
    updates.insert("over_limit".to_string(), json!("true"));
    updates.insert(
        "can_simplify".to_string(),
        json!(if can_simplify { "true" } else { "false" }),
    );
    updates.insert("diff_lines".to_string(), json!(lines.to_string()));
    updates.insert("diff_files".to_string(), json!(files.to_string()));
    updates.insert("simplify_round".to_string(), json!(round.to_string()));
    if !can_simplify {
        updates.insert(
            "stage_failure".to_string(),
            json!(format!(
                "check: issue #{} still needs {lines} changed lines across {files} files after {MAX_SIMPLIFY_ROUNDS} simplification rounds (limit {DIFF_LIMIT}; a modified line counts as one addition plus one deletion): the issue is too large for a oneshot, split it and re-add the {READY_LABEL} label",
                state.get("issue").map(value_text).unwrap_or_default()
            )),
        );
    }
    print_context(json!({"context_updates": Value::Object(updates)}));
    Ok(())
}

fn load_publish_meta(issue_number: i64, _state: &Value) -> (String, String) {
    let mut title = format!("fix(oneshot): implement issue #{issue_number}");
    let mut summary = format!("Implements the change requested in issue #{issue_number}.");
    if std::path::Path::new(PUBLISH_PATH).exists() {
        if let Ok(data) = crate::common::read_json(PUBLISH_PATH) {
            if data.is_object() {
                let proposed = collapse_ws(&truthy_text(data.get("title")));
                let title_re = Regex::new(r"^[a-z][a-z0-9-]*(?:\([a-z0-9._/-]+\))?!?: .{1,}$")
                    .expect("title regex");
                if proposed.chars().count() <= 72 && title_re.is_match(&proposed) {
                    title = proposed;
                }
                let proposed_summary = truthy_text(data.get("summary")).trim().to_string();
                if !proposed_summary.is_empty() {
                    summary = proposed_summary;
                }
            }
        }
    }
    (title, summary)
}

fn publish(args: &[String]) -> Result<(), String> {
    let mut draft = false;
    let mut failure_reason = String::new();
    let mut index = 0;
    while index < args.len() {
        if args[index] == "--draft" {
            draft = true;
        } else if args[index] == "--failure-reason" && index + 1 < args.len() {
            index += 1;
            failure_reason = args[index].clone();
        } else {
            return Err("usage: tools.py publish [--draft] [--failure-reason TEXT]".to_string());
        }
        index += 1;
    }
    if draft && failure_reason.is_empty() {
        let mut raw = String::new();
        let _ = std::io::stdin().read_to_string(&mut raw);
        failure_reason = raw.trim().to_string();
    }
    if draft && failure_reason.is_empty() {
        return Err(
            "draft salvage requires a concrete failure reason from stage_failure".to_string(),
        );
    }
    let state = load_state()?;
    let (owner, repo) = origin_repo()?;
    let slug = format!("{owner}/{repo}");
    let issue_number = state.get("issue").and_then(Value::as_i64).unwrap_or(0);
    let trunk = state
        .get("trunk")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(detect_trunk);
    let branch = format!("oneshot/issue-{issue_number}");
    let (title, summary) = load_publish_meta(issue_number, &state);
    let baseline = state
        .get("baseline_sha")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if baseline.is_empty() {
        return Err(format!(
            "state file {STATE_PATH} has no baseline_sha; cannot verify the change to publish"
        ));
    }
    run_cmd(&["git", "add", "-A"])?;
    let tree = run_cmd(&["git", "write-tree"])?;
    let diff_status = run_output(&["git", "diff", "--quiet", baseline.as_str(), tree.as_str()])?
        .status
        .code()
        .unwrap_or(0);
    if diff_status == 0 {
        let mut reason = format!(
            "working tree has no changes relative to baseline {}; refusing to publish an empty commit",
            &baseline[..baseline.len().min(12)]
        );
        if !failure_reason.is_empty() {
            reason = format!("{reason}; salvage reason: {failure_reason}");
        }
        return Err(reason);
    }
    if diff_status != 1 {
        return Err(format!(
            "failed to compare the working tree with baseline {}",
            &baseline[..baseline.len().min(12)]
        ));
    }
    let refspec = format!("refs/heads/{trunk}");
    run_cmd(&["git", "fetch", "--quiet", "origin", refspec.as_str()])?;
    let base = run_cmd(&["git", "rev-parse", "FETCH_HEAD"])?;
    let trunk_diff = run_output(&["git", "diff", "--quiet", base.as_str(), tree.as_str()])?
        .status
        .code()
        .unwrap_or(0);
    if trunk_diff == 0 {
        let mut reason = format!(
            "working tree has no changes relative to current trunk {}; refusing to publish an empty commit",
            &base[..base.len().min(12)]
        );
        if !failure_reason.is_empty() {
            reason = format!("{reason}; salvage reason: {failure_reason}");
        }
        return Err(reason);
    }
    if trunk_diff != 1 {
        return Err(format!(
            "failed to compare the working tree with current trunk {}",
            &base[..base.len().min(12)]
        ));
    }
    let ident = if run_allow(&["git", "config", "user.name"]).is_empty()
        || run_allow(&["git", "config", "user.email"]).is_empty()
    {
        vec![
            "-c".to_string(),
            "user.name=Fabro".to_string(),
            "-c".to_string(),
            "user.email=noreply@fabro.sh".to_string(),
        ]
    } else {
        Vec::new()
    };
    let mut commit_args = vec!["git".to_string()];
    commit_args.extend(ident);
    commit_args.extend([
        "commit-tree".to_string(),
        tree,
        "-p".to_string(),
        base,
        "-m".to_string(),
        title.clone(),
        "-m".to_string(),
        summary.clone(),
    ]);
    let commit = run_cmd(&commit_args)?;
    let fetch_refspec = format!("refs/heads/{branch}:refs/remotes/origin/{branch}");
    let _ = run_output(&["git", "fetch", "--quiet", "origin", fetch_refspec.as_str()]);
    let push_ref = format!("{commit}:refs/heads/{branch}");
    run_cmd(&[
        "git",
        "push",
        "--quiet",
        "--force-with-lease",
        "origin",
        push_ref.as_str(),
    ])?;
    let mut body = summary.clone();
    if !failure_reason.is_empty() {
        body.push_str(&format!("\n\n## Salvage reason\n\n{failure_reason}"));
    }
    body.push_str(&format!("\n\nCloses #{issue_number}\n"));
    let find_open_pr = || -> Result<Option<Value>, String> {
        let query = urlencode_pairs(&[
            ("state", "open"),
            ("head", &format!("{owner}:{branch}")),
            ("per_page", "100"),
        ]);
        let (_, prs) = gh_os(
            "GET",
            &format!("/repos/{slug}/pulls?{query}"),
            None,
            &[200, 201, 204],
        )?;
        let prs = prs
            .and_then(|value| value.as_array().cloned())
            .unwrap_or_default();
        if prs.len() > 1 {
            let numbers: Vec<Value> = prs
                .iter()
                .filter_map(|pr| pr.get("number").cloned())
                .collect();
            return Err(format!(
                "multiple open pull requests for head {branch}: {numbers:?}"
            ));
        }
        Ok(prs.into_iter().next())
    };
    let set_draft = |mut pr: Value| -> Result<Value, String> {
        if pr.get("draft").and_then(Value::as_bool).unwrap_or(false) == draft {
            return Ok(pr);
        }
        let Some(node_id) = pr.get("node_id").and_then(Value::as_str) else {
            return Err(format!(
                "open PR #{} is missing node_id; cannot change its draft state",
                pr.get("number").map(value_text).unwrap_or_default()
            ));
        };
        let mutation = if draft {
            "convertPullRequestToDraft"
        } else {
            "convertPullRequestToReadyForReview"
        };
        let query = format!(
            r#"mutation {{ {mutation}(input: {{pullRequestId: "{node_id}"}}) {{ pullRequest {{ isDraft }} }} }}"#
        );
        let (_, response) = gh_os(
            "POST",
            "/graphql",
            Some(&json!({"query": query})),
            &[200, 201, 204],
        )?;
        let updated = response
            .as_ref()
            .and_then(|value| value.pointer(&format!("/data/{mutation}/pullRequest")))
            .cloned();
        let Some(updated) = updated else {
            return Err(format!(
                "GitHub did not return the updated draft state for PR #{}",
                pr.get("number").map(value_text).unwrap_or_default()
            ));
        };
        pr["draft"] = json!(updated
            .get("isDraft")
            .and_then(Value::as_bool)
            .unwrap_or(draft));
        Ok(pr)
    };
    let mut pr = find_open_pr()?;
    let mut created_new = false;
    if let Some(existing) = &pr {
        eprintln!(
            "oneshot publish: reusing PR #{} for {branch}",
            existing.get("number").map(value_text).unwrap_or_default()
        );
    } else {
        let (status, created) = gh_os(
            "POST",
            &format!("/repos/{slug}/pulls"),
            Some(&json!({
                "title": title,
                "head": branch,
                "base": trunk,
                "draft": draft,
                "body": body,
            })),
            &[201, 422],
        )?;
        pr = if status == 422 {
            match find_open_pr()? {
                Some(found) => Some(found),
                None => {
                    return Err(format!(
                        "pull request create for head {branch} returned 422 and no open PR exists"
                    ))
                }
            }
        } else {
            created_new = true;
            Some(created.unwrap_or_else(|| json!({})))
        };
        let pr_value = pr.as_ref().unwrap_or(&Value::Null);
        eprintln!(
            "oneshot publish: created PR #{} {branch} -> {trunk}",
            pr_value.get("number").map(value_text).unwrap_or_default()
        );
    }
    let mut pr_value = pr.unwrap_or_else(|| json!({}));
    if !created_new {
        let (_, updated) = gh_os(
            "PATCH",
            &format!(
                "/repos/{slug}/pulls/{}",
                pr_value.get("number").map(value_text).unwrap_or_default()
            ),
            Some(&json!({"title": title, "body": body})),
            &[200, 201, 204],
        )?;
        pr_value = set_draft(updated.unwrap_or(pr_value))?;
    }
    if draft {
        report_failure(
            issue_number,
            &state,
            &failure_reason,
            &pr_value,
            &owner,
            &repo,
            false,
        );
    }
    print_context(json!({"context_updates": {
        "pr_number": pr_value.get("number").map(value_text).unwrap_or_default(),
        "pr_url": pr_value.get("html_url").and_then(Value::as_str).unwrap_or(""),
    }}));
    Ok(())
}

pub fn run(args: &[String]) -> Result<(), String> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err(
            "usage: tools.py <prepare|diagnose|baseline|check|normalize|wait|fail|publish> [args]"
                .to_string(),
        );
    };
    let rest = &args[1..];
    let result = match command {
        "prepare" => prepare(rest),
        "diagnose" => diagnose(rest),
        "baseline" => baseline(),
        "check" => check(),
        "normalize" => normalize(rest),
        "wait" => wait_rate_limit(rest),
        "fail" => fail(rest),
        "publish" => publish(rest),
        other => return Err(format!("unknown command '{other}'")),
    };
    match result {
        Ok(()) => {
            if command != "fail" && std::path::Path::new(STAGE_FAILURE_PATH).exists() {
                let _ = std::fs::remove_file(STAGE_FAILURE_PATH);
            }
            Ok(())
        }
        Err(error) => {
            if command != "fail" {
                record_stage_failure(command, &error);
            }
            Err(error)
        }
    }
}
