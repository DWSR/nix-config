use serde_json::Value;
use std::process::{Command, Output};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub fn collapse_ws(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn run_raw<S: AsRef<str>>(args: &[S]) -> Result<Output, String> {
    let mut iter = args.iter();
    let program = iter
        .next()
        .ok_or_else(|| "empty command".to_string())?
        .as_ref();
    let mut command = Command::new(program);
    for arg in iter {
        command.arg(arg.as_ref());
    }
    command
        .output()
        .map_err(|error| format!("command failed: {program}: {error}"))
}

pub fn run_with_env<S: AsRef<str>>(args: &[S], envs: &[(&str, String)]) -> Result<Output, String> {
    let mut iter = args.iter();
    let program = iter
        .next()
        .ok_or_else(|| "empty command".to_string())?
        .as_ref();
    let mut command = Command::new(program);
    for arg in iter {
        command.arg(arg.as_ref());
    }
    for (key, value) in envs {
        command.env(key, value);
    }
    command
        .output()
        .map_err(|error| format!("command failed: {program}: {error}"))
}

fn joined<S: AsRef<str>>(args: &[S]) -> String {
    args.iter()
        .map(|arg| arg.as_ref())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn run<S: AsRef<str>>(args: &[S]) -> Result<String, String> {
    let output = run_raw(args)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(format!("command failed: {}\n{stderr}", joined(args)));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub fn run_env<S: AsRef<str>>(args: &[S], envs: &[(&str, String)]) -> Result<String, String> {
    let output = run_with_env(args, envs)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(format!("command failed: {}\n{stderr}", joined(args)));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub fn run_allow<S: AsRef<str>>(args: &[S]) -> String {
    match run_raw(args) {
        Ok(output) => String::from_utf8_lossy(&output.stdout).trim().to_string(),
        Err(_) => String::new(),
    }
}

pub fn run_output<S: AsRef<str>>(args: &[S]) -> Result<Output, String> {
    run_raw(args)
}

pub fn stdout_trim(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

pub fn stderr_trim(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).trim().to_string()
}

pub fn origin_repo() -> Result<(String, String), String> {
    let url = run(&["git", "config", "--get", "remote.origin.url"]).unwrap_or_default();
    let re = regex::Regex::new(
        r"(?:https://github\.com/|git@github\.com:)([^/]+)/([^/]+?)(?:\.git)?/?$",
    )
    .expect("valid origin regex");
    let captures = re
        .captures(&url)
        .ok_or_else(|| format!("cannot derive owner/repo from origin url {url:?}"))?;
    Ok((captures[1].to_string(), captures[2].to_string()))
}

pub fn detect_trunk() -> String {
    let head = run_allow(&[
        "git",
        "symbolic-ref",
        "-q",
        "--short",
        "refs/remotes/origin/HEAD",
    ]);
    if let Some(branch) = head.strip_prefix("origin/") {
        return branch.to_string();
    }
    let out = run_allow(&["git", "remote", "show", "origin"]);
    let re = regex::Regex::new(r"HEAD branch:\s*(\S+)").expect("valid trunk regex");
    re.captures(&out)
        .map(|captures| captures[1].to_string())
        .unwrap_or_else(|| "main".to_string())
}

pub fn parse_pr_ref(value: &str) -> Result<i64, String> {
    let re = regex::Regex::new(r"/pull/(\d+)").expect("valid pr url regex");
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
        "input 'pr' must be a GitHub pull request number (123), #123, or a pull request URL; got {value:?}"
    ))
}

pub fn optional_pr_ref(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    let text = match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => return None,
    };
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let re = regex::Regex::new(r"/pull/(\d+)").expect("valid pr url regex");
    if let Some(captures) = re.captures(text) {
        return captures[1].parse::<i64>().ok();
    }
    let digits = text.strip_prefix('#').unwrap_or(text);
    if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
        return digits.parse::<i64>().ok();
    }
    None
}

pub fn commit_ident_args() -> Vec<String> {
    if run_allow(&["git", "config", "user.email"]).is_empty() {
        vec![
            "-c".to_string(),
            "user.name=Fabro".to_string(),
            "-c".to_string(),
            "user.email=noreply@fabro.sh".to_string(),
        ]
    } else {
        Vec::new()
    }
}

pub fn commit_ident_present() -> bool {
    !run_allow(&["git", "config", "user.email"]).is_empty()
}

pub fn remote_head(branch: &str) -> Option<String> {
    let refname = format!("refs/heads/{branch}");
    let out = run_allow(&["git", "ls-remote", "--heads", "origin", &refname]);
    for line in out.lines() {
        let mut parts = line.splitn(2, '\t');
        let sha = parts.next().unwrap_or("");
        let name = parts.next().unwrap_or("");
        if name == refname {
            return Some(sha.to_string());
        }
    }
    None
}

pub fn read_json(path: &str) -> Result<Value, String> {
    let raw =
        std::fs::read_to_string(path).map_err(|error| format!("cannot read {path}: {error}"))?;
    serde_json::from_str(&raw).map_err(|error| format!("cannot read {path}: {error}"))
}

pub fn read_json_opt(path: &str) -> Option<Value> {
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn write_json(path: &str, value: &Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|error| error.to_string())?;
    std::fs::write(path, text).map_err(|error| format!("failed to write {path}: {error}"))
}

pub fn write_json_newline(path: &str, value: &Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|error| error.to_string())?;
    std::fs::write(path, format!("{text}\n"))
        .map_err(|error| format!("failed to write {path}: {error}"))
}

pub fn print_context(value: Value) {
    println!(
        "{}",
        serde_json::to_string(&value).expect("JSON serialization")
    );
}

pub static CONTEXT_UPDATES: &str = "context_updates";

pub fn context_updates(updates: Value) -> Value {
    serde_json::json!({ CONTEXT_UPDATES: updates })
}

pub fn urlencode_component(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        let ch = *byte as char;
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~') {
            out.push(ch);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

pub fn urlencode_plus(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        let ch = *byte as char;
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~') {
            out.push(ch);
        } else if ch == ' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

pub fn urlencode_pairs(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(key, value)| format!("{}={}", urlencode_plus(key), urlencode_plus(value)))
        .collect::<Vec<_>>()
        .join("&")
}

pub struct HttpResponse {
    pub status: u16,
    pub raw: String,
    pub json: Option<Value>,
    pub link: Option<String>,
}

pub fn http_send(
    method: &str,
    url: &str,
    headers: &[(&str, String)],
    body: Option<&Value>,
) -> Result<HttpResponse, String> {
    http_send_with_timeout(method, url, headers, body, 60)
}

pub fn http_send_with_timeout(
    method: &str,
    url: &str,
    headers: &[(&str, String)],
    body: Option<&Value>,
    timeout_secs: u64,
) -> Result<HttpResponse, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .map_err(|error| error.to_string())?;
    let method =
        reqwest::Method::from_bytes(method.as_bytes()).map_err(|error| error.to_string())?;
    let mut request = client.request(method, url);
    for (key, value) in headers {
        request = request.header(*key, value);
    }
    if let Some(body) = body {
        let bytes = serde_json::to_vec(body).map_err(|error| error.to_string())?;
        request = request
            .header("Content-Type", "application/json")
            .body(bytes);
    }
    let response = request.send().map_err(|error| error.to_string())?;
    let status = response.status().as_u16();
    let link = response
        .headers()
        .get("link")
        .and_then(|value| value.to_str().ok())
        .map(|value| value.to_string());
    let raw = response.text().map_err(|error| error.to_string())?;
    let json = if raw.trim().is_empty() {
        None
    } else {
        serde_json::from_str(&raw).ok()
    };
    Ok(HttpResponse {
        status,
        raw,
        json,
        link,
    })
}

pub fn gh(
    method: &str,
    base: &str,
    path: &str,
    body: Option<&Value>,
    expect: &[u16],
    token_env: &str,
    user_agent: &str,
) -> Result<(u16, Option<Value>), String> {
    let token = std::env::var(token_env).unwrap_or_default();
    let token = token.trim();
    if token.is_empty() {
        return Err(
            "GITHUB_TOKEN is not set; declare [run.integrations.github.permissions] on this workflow"
                .to_string(),
        );
    }
    let url = format!("{}{}", base.trim_end_matches('/'), path);
    let headers = vec![
        ("Authorization", format!("Bearer {token}")),
        ("Accept", "application/vnd.github+json".to_string()),
        ("X-GitHub-Api-Version", "2026-03-10".to_string()),
        ("User-Agent", user_agent.to_string()),
    ];
    let response = http_send(method, &url, &headers, body)
        .map_err(|error| format!("GitHub API {method} {path} is unreachable: {error}"))?;
    if response.status >= 400 && !expect.contains(&response.status) {
        let raw: String = response.raw.chars().take(1000).collect();
        return Err(format!(
            "GitHub API {method} {path} failed: HTTP {}\n{raw}",
            response.status
        ));
    }
    if response.status >= 400 {
        return Ok((
            response.status,
            response
                .json
                .or_else(|| Some(Value::String(response.raw.clone()))),
        ));
    }
    Ok((response.status, response.json))
}

pub fn now_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

pub fn format_rfc3339(epoch_secs: i64) -> String {
    let days = epoch_secs.div_euclid(86_400);
    let seconds = epoch_secs.rem_euclid(86_400);
    let hour = seconds / 3600;
    let minute = (seconds % 3600) / 60;
    let second = seconds % 60;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    if month <= 2 {
        year += 1;
    }
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

pub fn now_iso() -> String {
    format_rfc3339(now_epoch_secs())
}

pub fn now_iso_minus_hours(hours: i64) -> String {
    format_rfc3339(now_epoch_secs() - hours * 3600)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    digest
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn b64_encode(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub fn truncate_chars(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

pub fn stub_validate_workflow_text(text: &str) -> bool {
    !text.trim().is_empty()
}
