use nixtest_companion::harness::MAX_STREAM_CHARS;
use nixtest_companion::root_probe::{collect_observations, validate_rejection, Metadata};
use serde_json::json;
use std::path::PathBuf;
use std::process::Command;

const REJECTION: &str =
    "nixtest root registration diagnostic: the unrelated host contract was rejected";

fn bash() -> String {
    let path = std::env::var("PATH").expect("PATH");
    for directory in std::env::split_paths(&path) {
        let candidate = directory.join("bash");
        if candidate.is_file() {
            return candidate.to_string_lossy().to_string();
        }
    }
    "/bin/bash".to_string()
}

fn write_executable(path: &PathBuf, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, script).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn metadata() -> Metadata {
    Metadata {
        suite: "root/registration".to_string(),
        case: "root registration evaluator probe reports the fixed rejection diagnostic"
            .to_string(),
        fixture: "/tmp/diagnostic.nix".to_string(),
        control: "/tmp/control.nix".to_string(),
        expected_control: json!({}),
        required: vec![REJECTION.to_string()],
        forbidden: vec!["switch-to-configuration".to_string()],
        nix_bin: "nix".to_string(),
    }
}

fn rejection_stderr(message: &str) -> String {
    format!(
        "error:\n       … while calling the 'throw' builtin\n         at «string»:1:1:\n            1| throw \"{message}\"\n             | ^\n\n       error: {message}\n"
    )
}

#[test]
fn normalizes_the_error_line_not_the_source_echo() {
    let diagnostic = validate_rejection(&metadata(), &rejection_stderr(REJECTION)).unwrap();
    assert_eq!(diagnostic, REJECTION);
}

#[test]
fn rejection_validation_failure_modes() {
    let missing = validate_rejection(&metadata(), "error: evaluator exploded\n").unwrap_err();
    assert!(missing.contains("missing required diagnostic"), "{missing}");
    let forbidden = validate_rejection(
        &metadata(),
        &format!(
            "{}sudo switch-to-configuration darwin\n",
            rejection_stderr(REJECTION)
        ),
    )
    .unwrap_err();
    assert!(
        forbidden.contains("forbidden activation diagnostic"),
        "{forbidden}"
    );
    let unrelated = validate_rejection(
        &metadata(),
        &format!(
            "{}error: cannot connect to daemon\n",
            rejection_stderr(REJECTION)
        ),
    )
    .unwrap_err();
    assert!(
        unrelated.contains("unrelated evaluator failure"),
        "{unrelated}"
    );
}

fn fake_nix(dir: &PathBuf, body: &str) -> PathBuf {
    let path = dir.join("fake-nix");
    write_executable(&path, &format!("#!{}\nset -euo pipefail\n{body}\n", bash()));
    path
}

fn collect_fixture(body: &str) -> (Metadata, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "nixtest-probe-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let control = dir.join("control.nix");
    let diagnostic = dir.join("diagnostic.nix");
    std::fs::write(&control, "{}\n").unwrap();
    std::fs::write(&diagnostic, "{}\n").unwrap();
    let nix = fake_nix(&dir, body);
    let mut meta = metadata();
    meta.control = control.to_string_lossy().to_string();
    meta.fixture = diagnostic.to_string_lossy().to_string();
    meta.nix_bin = nix.to_string_lossy().to_string();
    (meta, dir)
}

const SPLIT_BODY: &str = r#"
expr=""
while [ $# -gt 0 ]; do
  if [ "$1" = "--expr" ]; then expr="$2"; shift 2; else shift; fi
done
case "$expr" in
  *control.nix*) printf '{"owner":"root"}\n'; exit 0 ;;
  *diagnostic.nix*) printf 'error: %s\n' "nixtest root registration diagnostic: the unrelated host contract was rejected" >&2; exit 1 ;;
  *) exit 9 ;;
esac
"#;

#[test]
fn expected_rejection_emits_declared_observation() {
    let (mut meta, dir) = collect_fixture(SPLIT_BODY);
    meta.expected_control = json!({"owner": "root"});
    let observations = collect_observations(&meta, 5.0, false).unwrap();
    assert_eq!(
        observations,
        json!([{
            "suite": meta.suite,
            "case": meta.case,
            "actual": {"status": 1, "signal": null, "diagnostic": REJECTION},
        }])
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn unexpected_success_control_and_fixture_failures() {
    let (mut meta, dir) = collect_fixture(SPLIT_BODY);
    meta.expected_control = json!({"owner": "root"});
    std::fs::write(dir.join("diagnostic.nix"), "{}\n").unwrap();
    meta.fixture = meta.control.clone();
    let error = collect_observations(&meta, 5.0, false).unwrap_err();
    assert!(error.contains("evaluated successfully"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);

    let (mut meta, dir) = collect_fixture("printf 'error: control\\n' >&2; exit 1");
    let error = collect_observations(&meta, 5.0, false).unwrap_err();
    assert!(error.contains("control fixture failed"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);

    let (mut meta, dir) = collect_fixture("printf '{}\\n'; exit 0");
    meta.expected_control = json!({"owner": "root"});
    let error = collect_observations(&meta, 5.0, false).unwrap_err();
    assert!(error.contains("control fixture identity"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);

    let (mut meta, dir) = collect_fixture(SPLIT_BODY);
    meta.fixture = dir.join("missing.nix").to_string_lossy().to_string();
    let error = collect_observations(&meta, 5.0, false).unwrap_err();
    assert!(error.contains("missing locked fixture"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn spawn_timeout_and_signal_propagate() {
    let (mut meta, dir) = collect_fixture("");
    meta.nix_bin = "/nonexistent/nix".to_string();
    let error = collect_observations(&meta, 5.0, false).unwrap_err();
    assert!(error.contains("cannot start nix"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);

    let (meta, dir) = collect_fixture("exec sleep 5");
    let error = collect_observations(&meta, 0.2, false).unwrap_err();
    assert!(error.contains("timed out"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);

    let (meta, dir) = collect_fixture("kill -9 $$");
    let error = collect_observations(&meta, 5.0, false).unwrap_err();
    assert!(error.contains("signal 9"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
}

fn metadata_env(meta: &Metadata) -> Vec<(String, String)> {
    vec![
        ("NIXTEST_ROOT_SUITE".to_string(), meta.suite.clone()),
        ("NIXTEST_ROOT_CASE".to_string(), meta.case.clone()),
        ("NIXTEST_ROOT_FIXTURE".to_string(), meta.fixture.clone()),
        ("NIXTEST_ROOT_CONTROL".to_string(), meta.control.clone()),
        (
            "NIXTEST_ROOT_EXPECTED_CONTROL".to_string(),
            serde_json::to_string(&meta.expected_control).unwrap(),
        ),
        (
            "NIXTEST_ROOT_REQUIRED".to_string(),
            serde_json::to_string(&meta.required).unwrap(),
        ),
        (
            "NIXTEST_ROOT_FORBIDDEN".to_string(),
            serde_json::to_string(&meta.forbidden).unwrap(),
        ),
        ("NIXTEST_NIX_BIN".to_string(), meta.nix_bin.clone()),
    ]
}

#[test]
fn main_writes_and_removes_output_file() {
    let (mut meta, dir) = collect_fixture(SPLIT_BODY);
    meta.expected_control = json!({"owner": "root"});
    let output = dir.join("observation.json");
    let mut command = Command::new(env!("CARGO_BIN_EXE_nixtest-companion"));
    command.args(["root-probe", "--output", output.to_str().unwrap()]);
    for (key, value) in metadata_env(&meta) {
        command.env(key, value);
    }
    let result = command.output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let observations: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&output).unwrap()).unwrap();
    assert_eq!(observations.as_array().unwrap().len(), 1);

    std::fs::write(&output, "stale").unwrap();
    meta.fixture = dir.join("missing.nix").to_string_lossy().to_string();
    let mut command = Command::new(env!("CARGO_BIN_EXE_nixtest-companion"));
    command.args(["root-probe", "--output", output.to_str().unwrap()]);
    for (key, value) in metadata_env(&meta) {
        command.env(key, value);
    }
    let result = command.output().unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(!output.exists(), "a failed probe must not leave output");
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("nixtest-eval-root-registration: missing locked fixture"),
        "{stderr}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn maximum_stream_value_is_documented() {
    assert_eq!(MAX_STREAM_CHARS, 65536);
}
