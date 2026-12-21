use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn temp_dir(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "agentmemory-tools-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn write_executable(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_agentmemory-tools")
}

#[test]
fn importer_rejects_endpoint_override() {
    let output = Command::new(binary())
        .args(["import-obsidian", "--url", "http://example.invalid"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("does not accept --endpoint or --url"));
}

#[test]
fn status_reports_healthy_when_probes_and_listeners_are_up() {
    let root = temp_dir("status");
    let curl = root.join("curl");
    write_executable(
        &curl,
        "#!/usr/bin/env bash\ncase \"$*\" in\n  *livez*) printf '\\n200' ;;\n  *health*) printf '{\"status\":\"healthy\"}\\n200' ;;\n  *) exit 1 ;;\nesac\n",
    );
    let lsof = root.join("lsof");
    write_executable(&lsof, "#!/usr/bin/env bash\necho 123\n");
    let launchctl = root.join("launchctl");
    write_executable(&launchctl, "#!/usr/bin/env bash\nexit 0\n");
    let output = Command::new(binary())
        .arg("status")
        .env("AGENTMEMORY_STATUS_CURL_BIN", &curl)
        .env("AGENTMEMORY_STATUS_LSOF_BIN", &lsof)
        .env("AGENTMEMORY_STATUS_LAUNCHCTL_BIN", &launchctl)
        .env("AGENTMEMORY_STATUS_DATA_DIR", "/tmp/data")
        .env("AGENTMEMORY_STATUS_LOG_FILE", "/tmp/log")
        .env("AGENTMEMORY_STATUS_SOURCE_REVISION", "src")
        .env("AGENTMEMORY_STATUS_III_REVISION", "iii")
        .env("AGENTMEMORY_STATUS_REST_PORT", "3111")
        .env("AGENTMEMORY_STATUS_STREAM_PORT", "3112")
        .env("AGENTMEMORY_STATUS_VIEWER_PORT", "3113")
        .env("AGENTMEMORY_STATUS_ENGINE_PORT", "3114")
        .env("AGENTMEMORY_STATUS_LAUNCHD_DOMAIN", "gui/501")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("status=healthy"));
    assert!(stdout.contains("health=healthy"));
    assert!(stdout.contains("listener_rest=listening"));
    assert!(stdout.contains("action=none"));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn reap_ends_only_stale_active_sessions() {
    let root = temp_dir("reap");
    let log = root.join("ends.log");
    let curl = root.join("curl");
    write_executable(
        &curl,
        &format!(
            "#!/usr/bin/env bash\nlast=\"\"\nfor arg in \"$@\"; do last=\"$arg\"; done\ncase \"$last\" in\n  */livez) exit 0 ;;\n  */sessions*) printf '{{\"sessions\":[{{\"id\":\"old\",\"status\":\"active\",\"startedAt\":\"2000-01-01T00:00:00Z\"}},{{\"id\":\"new\",\"status\":\"active\",\"startedAt\":\"2999-01-01T00:00:00Z\"}}]}}' ;;\n  */session/end) printf '%s\\n' \"$*\" >> {} ;;\n  *) exit 1 ;;\nesac\n",
            log.display()
        ),
    );
    let output = Command::new(binary())
        .arg("reap-sessions")
        .env("AGENTMEMORY_REAPER_URL", "http://127.0.0.1:3111")
        .env("AGENTMEMORY_REAPER_CURL_BIN", &curl)
        .env("AGENTMEMORY_SECRET", "secret")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).contains("Completed leaked AgentMemory session: old"));
    let ends = fs::read_to_string(&log).unwrap();
    assert!(ends.contains("\"sessionId\":\"old\""));
    assert!(!ends.contains("\"sessionId\":\"new\""));
    fs::remove_dir_all(&root).unwrap();
}
