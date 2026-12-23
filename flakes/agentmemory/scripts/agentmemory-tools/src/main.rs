use std::env;
use std::ffi::OsString;
use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

fn main() -> ExitCode {
    let mut args = env::args_os();
    let _program = args.next();
    let command = args.next();
    let rest: Vec<OsString> = args.collect();
    let code = match command.as_deref().and_then(|value| value.to_str()) {
        Some("status") => status(),
        Some("reap-sessions") => reap_sessions(),
        Some("restart") => restart(),
        Some("launch") => launch(rest),
        Some("import-obsidian") => import_obsidian(rest),
        Some(other) => {
            eprintln!("agentmemory-tools: unknown command: {other}");
            2
        }
        None => {
            eprintln!("agentmemory-tools: expected status|reap-sessions|restart|launch|import-obsidian");
            2
        }
    };
    ExitCode::from(code as u8)
}

fn env_or(name: &str, default: &str) -> String {
    env::var(name).unwrap_or_else(|_| default.to_owned())
}

fn env_bin(name: &str, default: &str) -> String {
    env_or(name, default)
}

fn current_user_number() -> String {
    Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "0".to_owned())
}

fn restart() -> i32 {
    let launchctl = env_bin("AGENTMEMORY_RESTART_LAUNCHCTL_BIN", "/bin/launchctl");
    let domain = env::var("AGENTMEMORY_RESTART_LAUNCHD_DOMAIN")
        .unwrap_or_else(|_| format!("gui/{}", current_user_number()));
    let status = Command::new(launchctl)
        .args(["kickstart", "-k"])
        .arg(format!("{domain}/dev.dwsr.agentmemory"))
        .status();
    match status {
        Ok(status) => status.code().unwrap_or(1),
        Err(error) => {
            eprintln!("restart-agentmemory: could not run launchctl: {error}");
            1
        }
    }
}

fn keychain_secret(
    security_bin: &str,
    bearer: &str,
    keychain_path: &str,
) -> Option<String> {
    let output = Command::new("timeout")
        .args(["--kill-after=2s", "5s", security_bin, "find-generic-password", "-s", "mcpproxy", "-a", bearer, "-w", keychain_path])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if value.is_empty() { None } else { Some(value) }
}

fn launch(args: Vec<OsString>) -> i32 {
    if args.len() < 4 {
        eprintln!("agentmemory-tools: launch expects RUNTIME ENGINE_PORT KEYCHAIN_PATH BEARER_REFERENCE [ARGS…]");
        return 2;
    }
    let engine_port = match args[1].to_string_lossy().parse::<u16>() {
        Ok(port) if port > 0 => port,
        _ => {
            eprintln!("agentmemory-tools: launch engine port must be between 1 and 65535");
            return 2;
        }
    };
    clear_engine_listeners(engine_port);
    let security = env::var("AGENTMEMORY_SECURITY_BIN")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "/usr/bin/security".to_owned());
    let keychain = env::var("AGENTMEMORY_KEYCHAIN_PATH")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| args[2].to_string_lossy().into_owned());
    let bearer = args[3].to_string_lossy();
    let Some(secret) = keychain_secret(&security, &bearer, &keychain) else {
        eprintln!("ERROR: AgentMemory bearer unavailable from macOS Keychain; daemon not started.");
        eprintln!(
            "Recover AgentMemory with: launchctl kickstart -k gui/{}/dev.dwsr.agentmemory",
            current_user_number()
        );
        return 1;
    };
    let error = Command::new(&args[0])
        .args(&args[4..])
        .env("AGENTMEMORY_SECRET", secret)
        .exec();
    eprintln!("agentmemory-tools: could not exec AgentMemory runtime: {error}");
    1
}

fn engine_listener_pids(lsof: &str, port: u16) -> Vec<i32> {
    Command::new(lsof)
        .arg(format!("-tiTCP:{port}"))
        .arg("-sTCP:LISTEN")
        .output()
        .ok()
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .split_whitespace()
                .filter_map(|pid| pid.parse().ok())
                .filter(|pid| *pid > 0)
                .collect()
        })
        .unwrap_or_default()
}

fn clear_engine_listeners(port: u16) {
    let lsof = env::var("AGENTMEMORY_LAUNCH_LSOF_BIN")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "lsof".to_owned());
    let kill = env::var("AGENTMEMORY_LAUNCH_KILL_BIN")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "/bin/kill".to_owned());
    for pid in engine_listener_pids(&lsof, port) {
        let _ = Command::new(&kill)
            .arg(pid.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    for _ in 0..20 {
        if engine_listener_pids(&lsof, port).is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

fn curl_get_json(url: &str, secret: Option<&str>, max_time: &str) -> Option<String> {
    let curl = env_bin("AGENTMEMORY_REAPER_CURL_BIN", "curl");
    let mut command = Command::new(curl);
    command.args(["--fail", "--silent", "--show-error", "--max-time", max_time]);
    if let Some(secret) = secret {
        command.args(["--header", &format!("Authorization: Bearer {secret}")]);
    }
    let output = command.arg(url).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn parse_timestamp(value: &str) -> Option<i64> {
    let value = value.trim();
    let value = value.strip_suffix('Z')?;
    let value = value.split('.').next().unwrap_or(value);
    let (date, time) = value.split_once('T')?;
    let mut date_parts = date.split('-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: i64 = date_parts.next()?.parse().ok()?;
    let day: i64 = date_parts.next()?.parse().ok()?;
    let mut time_parts = time.split(':');
    let hour: i64 = time_parts.next()?.parse().ok()?;
    let minute: i64 = time_parts.next()?.parse().ok()?;
    let second: i64 = time_parts.next()?.parse().ok()?;
    let adjusted_month = month - if month <= 2 { 1 } else { 0 };
    let adjusted_year = year - if adjusted_month <= 0 { 1 } else { 0 };
    let era = adjusted_year / 400;
    let year_of_era = adjusted_year - era * 400;
    let day_of_year = (153 * (adjusted_month + if adjusted_month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146097 + day_of_era - 719468;
    Some(days * 86400 + hour * 3600 + minute * 60 + second)
}

fn reap_sessions() -> i32 {
    let endpoint = env_or("AGENTMEMORY_REAPER_URL", "http://127.0.0.1:3111");
    let curl = env_bin("AGENTMEMORY_REAPER_CURL_BIN", "curl");
    let security = env_bin("AGENTMEMORY_REAPER_SECURITY_BIN", "/usr/bin/security");
    let keychain = env_or("AGENTMEMORY_REAPER_KEYCHAIN_PATH", "");
    let bearer = env_or("AGENTMEMORY_REAPER_BEARER_REFERENCE", "");

    let livez = Command::new(&curl)
        .args(["--fail", "--silent", "--show-error", "--max-time", "10"])
        .arg(format!("{endpoint}/agentmemory/livez"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if !livez.map(|status| status.success()).unwrap_or(false) {
        eprintln!("AgentMemory is unavailable; skipping session reap.");
        return 0;
    }

    let secret = env::var("AGENTMEMORY_SECRET")
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| keychain_secret(&security, &bearer, &keychain));
    let Some(secret) = secret else {
        eprintln!("AgentMemory bearer unavailable; skipping session reap.");
        return 0;
    };

    let Some(sessions) = curl_get_json(&format!("{endpoint}/agentmemory/sessions?agentId=*"), Some(&secret), "30") else {
        eprintln!("agentmemory-tools: could not list sessions");
        return 1;
    };
    let document: serde_json::Value = match serde_json::from_str(&sessions) {
        Ok(document) => document,
        Err(error) => {
            eprintln!("agentmemory-tools: invalid sessions response: {error}");
            return 1;
        }
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|value| value.as_secs() as i64).unwrap_or(0);
    let max_age = 604800;
    let stale: Vec<String> = document
        .get("sessions")
        .and_then(|value| value.as_array())
        .map(|sessions| {
            sessions
                .iter()
                .filter(|session| session.get("status").and_then(|value| value.as_str()) == Some("active"))
                .filter_map(|session| {
                    let started = session.get("startedAt").and_then(|value| value.as_str()).and_then(parse_timestamp)?;
                    if started < now - max_age {
                        session.get("id").and_then(|value| value.as_str()).map(str::to_owned)
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    for stale_session in stale {
        let payload = serde_json::json!({ "sessionId": stale_session });
        let status = Command::new(&curl)
            .args(["--fail", "--silent", "--show-error", "--max-time", "30", "--request", "POST", "--header", &format!("Authorization: Bearer {secret}"), "--header", "Content-Type: application/json", "--data"])
            .arg(payload.to_string())
            .arg(format!("{endpoint}/agentmemory/session/end"))
            .stdout(Stdio::null())
            .status();
        if !status.map(|status| status.success()).unwrap_or(false) {
            eprintln!("agentmemory-tools: could not end session {stale_session}");
            return 1;
        }
        println!("Completed leaked AgentMemory session: {stale_session}");
    }
    0
}

fn probe_endpoint(curl: &str, endpoint: &str, secret: Option<&str>) -> (String, String) {
    let mut command = Command::new(curl);
    command.args(["--silent", "--show-error", "--max-time", "2"]);
    if let Some(secret) = secret {
        command.args(["--header", &format!("Authorization: Bearer {secret}")]);
    }
    command.args(["--output", "-", "--write-out", "\n%{http_code}", "--", endpoint]);
    match command.output() {
        Ok(output) if output.status.success() || !output.stdout.is_empty() => {
            let text = String::from_utf8_lossy(&output.stdout).into_owned();
            if let Some((body, code)) = text.rsplit_once('\n') {
                (body.to_owned(), code.to_owned())
            } else {
                (String::new(), "000".to_owned())
            }
        }
        _ => (String::new(), "000".to_owned()),
    }
}

fn health_from_body(body: &str) -> Option<&'static str> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    match value.get("status").and_then(|status| status.as_str()) {
        Some("healthy") | Some("ok") => Some("healthy"),
        Some("degraded") => Some("degraded"),
        _ => None,
    }
}

fn listener_state(lsof: &str, port: &str) -> &'static str {
    let output = Command::new(lsof)
        .args(["-nP", "-iTCP", &format!(":{port}"), "-sTCP:LISTEN", "-t"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    match output {
        Ok(output) if !String::from_utf8_lossy(&output.stdout).trim().is_empty() => "listening",
        _ => "not-listening",
    }
}

fn status() -> i32 {
    let data_dir = env_or("AGENTMEMORY_STATUS_DATA_DIR", "");
    let log_file = env_or("AGENTMEMORY_STATUS_LOG_FILE", "");
    let source_revision = env_or("AGENTMEMORY_STATUS_SOURCE_REVISION", "");
    let iii_revision = env_or("AGENTMEMORY_STATUS_III_REVISION", "");
    let rest_port = env_or("AGENTMEMORY_STATUS_REST_PORT", "3111");
    let stream_port = env_or("AGENTMEMORY_STATUS_STREAM_PORT", "3112");
    let viewer_port = env_or("AGENTMEMORY_STATUS_VIEWER_PORT", "3113");
    let engine_port = env_or("AGENTMEMORY_STATUS_ENGINE_PORT", "3114");
    let curl = env_bin("AGENTMEMORY_STATUS_CURL_BIN", "curl");
    let launchctl = env_bin("AGENTMEMORY_STATUS_LAUNCHCTL_BIN", "/bin/launchctl");
    let lsof = env_bin("AGENTMEMORY_STATUS_LSOF_BIN", "lsof");
    let security = env_bin("AGENTMEMORY_STATUS_SECURITY_BIN", "/usr/bin/security");
    let keychain = env_or("AGENTMEMORY_STATUS_KEYCHAIN_PATH", "");
    let bearer = env_or("AGENTMEMORY_STATUS_BEARER_REFERENCE", "");
    let domain = env::var("AGENTMEMORY_STATUS_LAUNCHD_DOMAIN").unwrap_or_else(|_| format!("gui/{}", current_user_number()));

    let secret = env::var("AGENTMEMORY_SECRET")
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| keychain_secret(&security, &bearer, &keychain));

    let (_, livez_code) = probe_endpoint(&curl, &format!("http://127.0.0.1:{rest_port}/agentmemory/livez"), None);
    let (health_body, health_code) = probe_endpoint(&curl, &format!("http://127.0.0.1:{rest_port}/agentmemory/health"), secret.as_deref());
    let health = if health_code == "200" {
        match health_from_body(&health_body) {
            Some(value) => value,
            None => "unhealthy",
        }
    } else if health_code == "000" {
        "unreachable"
    } else {
        "unhealthy"
    };

    let listener_rest = listener_state(&lsof, &rest_port);
    let listener_stream = listener_state(&lsof, &stream_port);
    let listener_viewer = listener_state(&lsof, &viewer_port);
    let listener_engine = listener_state(&lsof, &engine_port);
    let launchd_loaded = Command::new(&launchctl)
        .args(["print", &format!("{domain}/dev.dwsr.agentmemory")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    let all_listening = [listener_rest, listener_stream, listener_viewer, listener_engine]
        .iter()
        .all(|state| *state == "listening");
    let all_not_listening = [listener_rest, listener_stream, listener_viewer, listener_engine]
        .iter()
        .all(|state| *state == "not-listening");

    let (status, action, exit_code) = if livez_code == "200"
        && (health == "healthy" || health == "degraded")
        && all_listening
    {
        (health, "none".to_owned(), 0)
    } else if livez_code == "000" && !launchd_loaded && all_not_listening {
        ("stopped", format!("launchctl kickstart -k {domain}/dev.dwsr.agentmemory"), 1)
    } else {
        ("failed-startup", format!("inspect {log_file}"), 2)
    };

    println!("status={status}");
    println!("health={health}");
    println!("agentmemory_revision={source_revision}");
    println!("iii_revision={iii_revision}");
    println!("data_dir={data_dir}");
    println!("listener_rest={listener_rest}");
    println!("listener_stream={listener_stream}");
    println!("listener_viewer={listener_viewer}");
    println!("listener_engine={listener_engine}");
    println!("action={action}");
    let _ = io::stdout().flush();
    exit_code
}

fn import_obsidian(args: Vec<OsString>) -> i32 {
    let mut requires_secret = true;
    for arg in &args {
        let value = arg.to_string_lossy();
        if value == "--endpoint" || value == "--url" || value.starts_with("--endpoint=") || value.starts_with("--url=") {
            eprintln!("ERROR: managed importer does not accept --endpoint or --url; it always uses the configured AgentMemory service.");
            return 2;
        }
        if value == "--dry-run" || value == "--help" || value == "-h" {
            requires_secret = false;
        }
    }
    if requires_secret && env::var("AGENTMEMORY_SECRET").map(|value| value.is_empty()).unwrap_or(true) {
        let security = env_bin("AGENTMEMORY_IMPORT_SECURITY_BIN", "/usr/bin/security");
        let keychain = env::var("AGENTMEMORY_IMPORT_KEYCHAIN_PATH").unwrap_or_else(|_| {
            let home = env::var("HOME").unwrap_or_default();
            format!("{home}/Library/Keychains/login.keychain-db")
        });
        let bearer = env_or("AGENTMEMORY_IMPORT_BEARER_REFERENCE", "");
        let Some(secret) = keychain_secret(&security, &bearer, &keychain) else {
            eprintln!("ERROR: AgentMemory bearer unavailable from macOS Keychain; import not started.");
            return 1;
        };
        env::set_var("AGENTMEMORY_SECRET", secret);
    }
    let endpoint = env_or("AGENTMEMORY_IMPORT_REST_ENDPOINT", "http://127.0.0.1:3111");
    let node_path = env_or("AGENTMEMORY_IMPORT_NODE_PATH", "");
    let node = env_or("AGENTMEMORY_IMPORT_NODE", "node");
    let ts = env_or("AGENTMEMORY_IMPORT_TS", "");
    env::set_var("AGENTMEMORY_URL", endpoint);
    if !node_path.is_empty() {
        env::set_var("NODE_PATH", node_path);
    }
    let error = Command::new(node)
        .args(["--experimental-strip-types"])
        .arg(ts)
        .args(&args)
        .exec();
    eprintln!("agentmemory-tools: could not exec node: {error}");
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fractional_and_plain_rfc3339() {
        assert_eq!(parse_timestamp("2026-08-29T12:00:00Z"), parse_timestamp("2026-08-29T12:00:00.123Z"));
        assert!(parse_timestamp("2026-08-29T12:00:00Z").is_some());
        assert!(parse_timestamp("not-a-time").is_none());
    }

    #[test]
    fn health_requires_the_status_field() {
        assert_eq!(health_from_body(r#"{"status":"healthy"}"#), Some("healthy"));
        assert_eq!(health_from_body(r#"{"status":"ok"}"#), Some("healthy"));
        assert_eq!(health_from_body(r#"{"status":"degraded"}"#), Some("degraded"));
        assert_eq!(health_from_body(r#"{"status":"unhealthy","message":"ok"}"#), None);
    }
}
