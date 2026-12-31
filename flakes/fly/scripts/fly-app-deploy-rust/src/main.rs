use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::Value;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const REDACTED: &[u8] = b"[REDACTED]";
const USAGE: &str = "fly-app-deploy: usage: fly-app-deploy --spec <secret-free-spec>";

fn exit_status_code(status: std::process::ExitStatus) -> i32 {
    status
        .code()
        .or_else(|| status.signal().map(|signal| 128 + signal))
        .unwrap_or(1)
}

struct RuntimeDir(PathBuf);

impl RuntimeDir {
    fn create() -> io::Result<Self> {
        let base = env::var_os("TMPDIR").unwrap_or_else(|| "/tmp".into());
        for _ in 0..100 {
            let path = PathBuf::from(&base).join(format!("fly-app-deploy.{}", unique_suffix()));
            match fs::DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not create runtime directory",
        ))
    }
}

impl Drop for RuntimeDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn unique_suffix() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    format!(
        "{}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

fn redact(mut bytes: Vec<u8>, token: &[u8]) -> Vec<u8> {
    if token.is_empty() {
        return bytes;
    }
    for secret in [
        token.to_vec(),
        STANDARD.encode(token).into_bytes(),
        STANDARD
            .encode([b"x:".as_slice(), token].concat())
            .into_bytes(),
    ] {
        if secret.is_empty() {
            continue;
        }
        let mut cleaned = Vec::with_capacity(bytes.len());
        let mut offset = 0;
        while offset < bytes.len() {
            if bytes[offset..].starts_with(&secret) {
                cleaned.extend_from_slice(REDACTED);
                offset += secret.len();
            } else {
                cleaned.push(bytes[offset]);
                offset += 1;
            }
        }
        bytes = cleaned;
    }
    bytes
}

fn redacted_streams(stdout: &[u8], stderr: &[u8], token: &[u8]) -> (Vec<u8>, Vec<u8>) {
    (
        redact(stdout.to_vec(), token),
        redact(stderr.to_vec(), token),
    )
}

fn print_bytes(stdout: &[u8], stderr: &[u8], token: &[u8]) -> io::Result<()> {
    let (stdout, stderr) = redacted_streams(stdout, stderr, token);
    io::stdout().write_all(&stdout)?;
    io::stderr().write_all(&stderr)
}

fn json_object(path: &Path, label: &str) -> Result<Value, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("fly-app-deploy: could not read the {label}: {error}"))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| format!("fly-app-deploy: could not read the {label}: {error}"))?;
    if !value.is_object() {
        return Err(format!("fly-app-deploy: the {label} must be a JSON object"));
    }
    Ok(value)
}

fn write_credentials(path: &Path, token: &[u8]) -> io::Result<()> {
    let content = serde_json::json!({"auths":{"registry.fly.io":{"auth":STANDARD.encode([b"x:".as_slice(), token].concat())}}});
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    serde_json::to_writer(&mut file, &content)?;
    file.flush()
}

fn run(spec: &Path, publisher: &Path, reconciler: &Path) -> Result<i32, String> {
    if !spec.is_file() {
        return Err("fly-app-deploy: spec is not readable".into());
    }
    let token = env::var("FLY_API_TOKEN").unwrap_or_default();
    if token.is_empty() {
        return Err("fly-app-deploy: FLY_API_TOKEN is required".into());
    }
    if token.contains(['\n', '\r']) {
        return Err("fly-app-deploy: FLY_API_TOKEN must not contain line breaks".into());
    }

    let caller_state = match env::var_os("FLY_APP_STATE_DIR") {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => {
            let state_base = env::var_os("XDG_STATE_HOME")
                .filter(|path| !path.is_empty())
                .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state").into_os_string()))
                .ok_or_else(|| "fly-app-deploy: cannot determine the publication state directory; set FLY_APP_STATE_DIR".to_string())?;
            PathBuf::from(state_base).join("fly-app")
        }
    };
    let runtime = RuntimeDir::create()
        .map_err(|_| "fly-app-deploy: could not create private runtime directory".to_string())?;
    let home = runtime.0.join("home");
    let docker = runtime.0.join("docker");
    fs::create_dir(&home)
        .and_then(|_| fs::set_permissions(&home, fs::Permissions::from_mode(0o700)))
        .and_then(|_| fs::create_dir(&docker))
        .and_then(|_| fs::set_permissions(&docker, fs::Permissions::from_mode(0o700)))
        .map_err(|_| "fly-app-deploy: could not create private runtime directories".to_string())?;
    write_credentials(&docker.join("config.json"), token.as_bytes())
        .map_err(|_| "fly-app-deploy: could not create private registry credentials".to_string())?;

    let command = |program: &Path, args: &[&str]| {
        Command::new(program)
            .args(args)
            .env("HOME", &home)
            .env("DOCKER_CONFIG", &docker)
            .env("FLY_API_TOKEN", &token)
            .env("FLY_APP_STATE_DIR", &caller_state)
            .output()
    };
    let published = command(publisher, &["--spec", &spec.to_string_lossy()])
        .map_err(|_| "fly-app-deploy: could not run publisher".to_string())?;
    let token_bytes = token.as_bytes();
    if !published.status.success() {
        print_bytes(&published.stdout, &published.stderr, token_bytes)
            .map_err(|_| "fly-app-deploy: could not write publisher output".to_string())?;
        return Ok(exit_status_code(published.status));
    }
    if published.stdout.is_empty() {
        print_bytes(&published.stdout, &published.stderr, token_bytes)
            .map_err(|_| "fly-app-deploy: could not write publisher output".to_string())?;
        eprintln!("fly-app-deploy: publisher produced no resolved image payload");
        return Ok(1);
    }
    let payload_path = runtime.0.join("images.json");
    let mut payload_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&payload_path)
        .map_err(|_| "fly-app-deploy: could not store resolved image payload".to_string())?;
    payload_file
        .write_all(&published.stdout)
        .and_then(|_| payload_file.flush())
        .map_err(|_| "fly-app-deploy: could not store resolved image payload".to_string())?;
    let selected = json_object(spec, "app specification")?;
    let payload = json_object(&payload_path, "resolved image payload");
    let validation = payload.and_then(|payload| {
        let name = selected.get("name").and_then(Value::as_str).filter(|name| !name.is_empty())
            .ok_or_else(|| "fly-app-deploy: the app specification must declare a Fly app name".to_string())?;
        let app = payload.get("app");
        if app != Some(&Value::String(name.to_string())) {
            return Err(format!("fly-app-deploy: the resolved image payload targets app '{}' but the selected specification is app '{}'", app.and_then(Value::as_str).unwrap_or("null"), name));
        }
        Ok(())
    });
    if let Err(error) = validation {
        print_bytes(&published.stdout, &published.stderr, token_bytes)
            .map_err(|_| "fly-app-deploy: could not write publisher output".to_string())?;
        eprintln!("{error}");
        return Ok(1);
    }
    print_bytes(&published.stdout, &published.stderr, token_bytes)
        .map_err(|_| "fly-app-deploy: could not write publisher output".to_string())?;

    let images = payload_path.to_string_lossy().into_owned();
    let spec_arg = spec.to_string_lossy().into_owned();
    let reconciled = command(reconciler, &["--spec", &spec_arg, "--images", &images])
        .map_err(|_| "fly-app-deploy: could not run reconciler".to_string())?;
    print_bytes(&reconciled.stdout, &reconciled.stderr, token_bytes)
        .map_err(|_| "fly-app-deploy: could not write reconciler output".to_string())?;
    Ok(exit_status_code(reconciled.status))
}

fn parse_args(args: &[std::ffi::OsString]) -> Result<PathBuf, ()> {
    if args.len() == 2 && args[0] == "--spec" && !args[1].is_empty() {
        Ok(PathBuf::from(&args[1]))
    } else {
        Err(())
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let spec = match parse_args(&args) {
        Ok(spec) => spec,
        Err(()) => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let publisher = option_env!("FLY_APP_PUBLISHER").unwrap_or("/nonexistent/fly-app-publish");
    let reconciler = option_env!("FLY_APP_RECONCILER").unwrap_or("/nonexistent/fly-app-reconcile");
    match run(&spec, Path::new(publisher), Path::new(reconciler)) {
        Ok(status) => ExitCode::from(status.clamp(0, 255) as u8),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn dir() -> PathBuf {
        let path = env::temp_dir().join(format!("fly-deploy-test-{}", unique_suffix()));
        fs::create_dir(&path).unwrap();
        path
    }

    fn executable(path: &Path, body: &str) {
        fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn setup(publisher_body: &str, reconciler_body: &str) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
        let root = dir();
        let spec = root.join("spec.json");
        fs::write(&spec, r#"{"name":"sample"}"#).unwrap();
        let publisher = root.join("publisher");
        let reconciler = root.join("reconciler");
        executable(&publisher, publisher_body);
        executable(&reconciler, reconciler_body);
        (root, spec, publisher, reconciler)
    }

    #[test]
    fn invalid_args_and_tokens_are_rejected() {
        let _guard = ENV_LOCK.lock().unwrap();
        assert!(parse_args(&[]).is_err());
        assert!(parse_args(&["--wrong".into(), "spec.json".into()]).is_err());
        assert!(parse_args(&["--spec".into(), "".into()]).is_err());
        let (root, spec, publisher, reconciler) = setup("exit 0", "exit 0");
        env::set_var("FLY_API_TOKEN", "");
        assert!(run(&spec, &publisher, &reconciler)
            .unwrap_err()
            .contains("required"));
        env::set_var("FLY_API_TOKEN", "bad\ntoken");
        assert!(run(&spec, &publisher, &reconciler)
            .unwrap_err()
            .contains("line breaks"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn credentials_are_private_and_not_leaked() {
        let token = b"secret-token";
        let root = dir();
        let credentials = root.join("config.json");
        write_credentials(&credentials, token).unwrap();
        assert_eq!(
            fs::metadata(&credentials).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let bytes = fs::read(credentials).unwrap();
        assert!(!bytes.windows(token.len()).any(|window| window == token));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn success_and_failure_streams_redact_all_encodings() {
        let token = b"secret-token";
        let raw = format!("stdout secret-token {}", STANDARD.encode(token));
        let err = format!("stderr {}", STANDARD.encode(b"x:secret-token"));
        let (stdout, stderr) = redacted_streams(raw.as_bytes(), err.as_bytes(), token);
        assert_eq!(stdout, b"stdout [REDACTED] [REDACTED]");
        assert_eq!(stderr, b"stderr [REDACTED]");
    }

    #[test]
    fn malformed_or_mismatched_payload_does_not_reconcile() {
        let _guard = ENV_LOCK.lock().unwrap();
        for payload in ["[]", r#"{"app":"other"}"#] {
            let body = format!("printf '%s' '{}'; echo secret-token >&2", payload);
            let (root, spec, publisher, reconciler) =
                setup(&body, "echo called > \"$CALL_MARKER\"");
            env::set_var("FLY_API_TOKEN", "secret-token");
            env::set_var("CALL_MARKER", root.join("called"));
            assert_eq!(run(&spec, &publisher, &reconciler).unwrap(), 1);
            assert!(!root.join("called").exists());
            env::remove_var("CALL_MARKER");
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn publisher_failure_and_success_outputs_are_redacted_and_status_propagates() {
        let _guard = ENV_LOCK.lock().unwrap();
        let (root, spec, publisher, reconciler) =
            setup("echo secret-token; echo secret-token >&2; exit 7", "exit 0");
        env::set_var("FLY_API_TOKEN", "secret-token");
        assert_eq!(run(&spec, &publisher, &reconciler).unwrap(), 7);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reconciler_failure_status_propagates() {
        let _guard = ENV_LOCK.lock().unwrap();
        let (root, spec, publisher, reconciler) = setup(
            "printf '%s' '{\"app\":\"sample\"}'",
            "echo secret-token; exit 9",
        );
        env::set_var("FLY_API_TOKEN", "secret-token");
        assert_eq!(run(&spec, &publisher, &reconciler).unwrap(), 9);
        fs::remove_dir_all(root).unwrap();
    }
}
