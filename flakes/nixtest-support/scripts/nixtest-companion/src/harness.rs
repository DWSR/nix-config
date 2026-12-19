//! Shared Nixtest evaluator harness and JSON/process helpers.

use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub const DEFAULT_TIMEOUT_SECONDS: f64 = 300.0;
pub const MAX_STREAM_CHARS: usize = 65536;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn py_repr_str(text: &str) -> String {
    let use_double = text.contains('\'') && !text.contains('"');
    let quote = if use_double { '"' } else { '\'' };
    let mut out = String::new();
    out.push(quote);
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

pub fn ensure_ascii_json(value: &Value) -> String {
    let text = serde_json::to_string(value).unwrap_or_else(|_| "null".to_string());
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let code = ch as u32;
        if code > 0xFFFF {
            let adjusted = code - 0x10000;
            let high = 0xD800 + (adjusted >> 10);
            let low = 0xDC00 + (adjusted & 0x3FF);
            out.push_str(&format!("\\u{high:04x}\\u{low:04x}"));
        } else if code > 0x7F {
            out.push_str(&format!("\\u{code:04x}"));
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn nix_string(value: &str) -> String {
    ensure_ascii_json(&Value::String(value.to_string()))
}

pub fn excerpt(text: &str, limit: usize) -> String {
    let text = text.trim();
    let chars: Vec<char> = text.chars().collect();
    if chars.len() > limit {
        format!(
            "...{}",
            chars[chars.len() - limit..].iter().collect::<String>()
        )
    } else {
        text.to_string()
    }
}

pub fn read_tail_bytes(data: &[u8], limit: usize) -> String {
    let start = data.len().saturating_sub(limit);
    String::from_utf8_lossy(&data[start..]).to_string()
}

fn read_tail_file(path: &Path, limit: usize) -> Result<String, String> {
    let mut file = File::open(path).map_err(|error| error.to_string())?;
    let length = file.metadata().map_err(|error| error.to_string())?.len();
    let start = length.saturating_sub(limit as u64);
    file.seek(SeekFrom::Start(start))
        .map_err(|error| error.to_string())?;
    let mut data = Vec::new();
    file.read_to_end(&mut data)
        .map_err(|error| error.to_string())?;
    Ok(String::from_utf8_lossy(&data).to_string())
}

pub fn evaluation_environment(work_dir: &Path) -> Result<Vec<(String, String)>, String> {
    let home = work_dir.join("home");
    let tmp = work_dir.join("tmp");
    let config = home.join(".config");
    std::fs::create_dir_all(&tmp).map_err(|error| error.to_string())?;
    std::fs::create_dir_all(config.join("nix")).map_err(|error| error.to_string())?;
    let mut env: HashMap<String, String> = std::env::vars().collect();
    for name in [
        "NIX_REMOTE",
        "NIX_STORE",
        "NIX_STORE_DIR",
        "NIX_STATE_DIR",
        "NIX_LOG_DIR",
        "NIX_DAEMON_SOCKET_PATH",
    ] {
        env.remove(name);
    }
    let entries = [
        ("HOME", home.to_string_lossy().to_string()),
        ("TMPDIR", tmp.to_string_lossy().to_string()),
        (
            "XDG_CACHE_HOME",
            home.join(".cache").to_string_lossy().to_string(),
        ),
        ("XDG_CONFIG_HOME", config.to_string_lossy().to_string()),
        (
            "XDG_DATA_HOME",
            home.join(".local/share").to_string_lossy().to_string(),
        ),
        (
            "XDG_STATE_HOME",
            home.join(".local/state").to_string_lossy().to_string(),
        ),
        (
            "NIX_CONF_DIR",
            config.join("nix").to_string_lossy().to_string(),
        ),
        ("NIX_USER_CONF_FILES", String::new()),
        (
            "NIX_CONFIG",
            "experimental-features = nix-command flakes".to_string(),
        ),
        ("NIX_PATH", String::new()),
        ("LANG", "C.UTF-8".to_string()),
        ("LC_ALL", "C.UTF-8".to_string()),
    ];
    for (key, value) in entries {
        env.insert(key.to_string(), value);
    }
    Ok(env.into_iter().collect())
}

pub fn remove_output(output: Option<&Path>) {
    if let Some(path) = output {
        let _ = std::fs::remove_file(path);
    }
}

pub fn write_observation_value(observations: &Value, output: Option<&Path>) -> Result<(), String> {
    let payload = format!("{}\n", ensure_ascii_json(observations));
    match output {
        None => {
            print!("{payload}");
            Ok(())
        }
        Some(path) => std::fs::write(path, payload)
            .map_err(|error| format!("cannot write observation {}: {error}", path.display())),
    }
}

pub fn default_timeout(default: f64) -> Result<f64, String> {
    match std::env::var("NIXTEST_TIMEOUT") {
        Err(_) => Ok(default),
        Ok(raw) => raw
            .trim()
            .parse::<f64>()
            .map_err(|_| format!("NIXTEST_TIMEOUT is not a number: {}", py_repr_str(&raw))),
    }
}

pub fn default_offline() -> bool {
    match std::env::var("NIXTEST_NIX_OFFLINE") {
        Err(_) => false,
        Ok(raw) => matches!(raw.trim().to_lowercase().as_str(), "1" | "true" | "yes"),
    }
}

pub fn matched_patterns(patterns: &[(&str, Regex)], stderr: &str) -> Vec<String> {
    patterns
        .iter()
        .filter(|(_, regex)| regex.is_match(stderr))
        .map(|(pattern, _)| (*pattern).to_string())
        .collect()
}

fn format_seconds(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

fn temp_paths() -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir();
    let id = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let prefix = format!(".nixtest-{}-{nanos}-{id}", std::process::id());
    (
        base.join(format!("{prefix}.out")),
        base.join(format!("{prefix}.err")),
    )
}

pub fn run_process(
    argv: &[String],
    cwd: &Path,
    env: &[(String, String)],
    timeout: f64,
    label: &str,
    max_stream_chars: usize,
) -> Result<(i32, String, String), String> {
    let (stdout_path, stderr_path) = temp_paths();
    let stdout_file: File = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&stdout_path)
        .map_err(|error| format!("cannot create temporary stdout file: {error}"))?;
    let stderr_file: File = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&stderr_path)
        .map_err(|error| format!("cannot create temporary stderr file: {error}"))?;
    let program = argv.first().cloned().unwrap_or_default();
    let result = (|| -> Result<(i32, String, String), String> {
        let mut attempts = 0;
        let mut child = loop {
            let stdout = stdout_file
                .try_clone()
                .map_err(|error| format!("cannot clone temporary stdout file: {error}"))?;
            let stderr = stderr_file
                .try_clone()
                .map_err(|error| format!("cannot clone temporary stderr file: {error}"))?;
            let mut command = Command::new(&program);
            command
                .args(&argv[1..])
                .current_dir(cwd)
                .env_clear()
                .envs(env.iter().cloned())
                .stdin(Stdio::null())
                .stdout(Stdio::from(stdout))
                .stderr(Stdio::from(stderr));
            match command.spawn() {
                Ok(child) => break child,
                Err(error) if error.raw_os_error() == Some(26) && attempts < 20 => {
                    attempts += 1;
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(error) => {
                    return Err(format!(
                        "cannot start {label} {}: {error}",
                        py_repr_str(&program)
                    ))
                }
            }
        };
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    if started.elapsed().as_secs_f64() >= timeout {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(format!(
                            "{label} evaluation timed out after {} seconds",
                            format_seconds(timeout)
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(error.to_string()),
            }
        };
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return Err(format!(
                "{label} evaluation was terminated by signal {signal}"
            ));
        }
        let code = status.code().unwrap_or(0);
        let stdout = read_tail_file(&stdout_path, max_stream_chars)?;
        let stderr = read_tail_file(&stderr_path, max_stream_chars)?;
        Ok((code, stdout, stderr))
    })();
    let _ = std::fs::remove_file(&stdout_path);
    let _ = std::fs::remove_file(&stderr_path);
    result
}

/// Write a temporary file under the system temp directory; returns path and guard.
pub struct TempDir {
    pub path: PathBuf,
}

impl TempDir {
    pub fn new(prefix: &str) -> Result<Self, String> {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!("{prefix}-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&path).map_err(|error| error.to_string())?;
        Ok(Self { path })
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub fn write_file(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|error| format!("cannot write {}: {error}", path.display()))
}

pub fn flush_stdout() {
    let _ = std::io::stdout().flush();
}
