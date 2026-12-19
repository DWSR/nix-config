use nixtest_companion::harness::*;
use regex::Regex;
use serde_json::json;
use std::path::Path;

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

#[test]
fn nix_string_is_ascii_json() {
    assert_eq!(nix_string("a'b"), "\"a'b\"");
    assert_eq!(nix_string("\u{00e9}"), "\"\\u00e9\"");
}

#[test]
fn excerpt_keeps_the_tail() {
    assert_eq!(excerpt("  short  ", 2000), "short");
    assert_eq!(excerpt("abcdef", 3), "...def");
}

#[test]
fn read_tail_bounds_the_stream() {
    let data = vec![b'x'; MAX_STREAM_CHARS + 10];
    assert_eq!(
        read_tail_bytes(&data, MAX_STREAM_CHARS).len(),
        MAX_STREAM_CHARS
    );
    assert_eq!(read_tail_bytes(&data, 12).len(), 12);
}

#[test]
fn matched_patterns_reports_matching_sources() {
    let regexes = [
        ("daemon", Regex::new("(?i)daemon").unwrap()),
        ("other", Regex::new("other").unwrap()),
    ];
    assert_eq!(matched_patterns(&regexes, "Cannot DAEMON"), vec!["daemon"]);
}

#[test]
fn evaluation_environment_is_isolated() {
    let work = TempDir::new("harness-env").unwrap();
    let env = evaluation_environment(&work.path).unwrap();
    let map: std::collections::HashMap<_, _> = env.into_iter().collect();
    assert!(!map.contains_key("NIX_REMOTE"));
    assert_eq!(
        map.get("HOME").unwrap(),
        &work.path.join("home").to_string_lossy().to_string()
    );
    assert_eq!(map.get("NIX_USER_CONF_FILES").unwrap(), "");
    assert!(work.path.join("tmp").is_dir());
}

#[test]
fn environment_defaults_parse() {
    std::env::remove_var("NIXTEST_TIMEOUT");
    std::env::remove_var("NIXTEST_NIX_OFFLINE");
    assert_eq!(default_timeout(120.0).unwrap(), 120.0);
    assert!(!default_offline());
    std::env::set_var("NIXTEST_TIMEOUT", "7");
    assert_eq!(default_timeout(120.0).unwrap(), 7.0);
    std::env::set_var("NIXTEST_TIMEOUT", "soon");
    assert!(default_timeout(120.0).unwrap_err().contains("not a number"));
    std::env::set_var("NIXTEST_NIX_OFFLINE", "yes");
    assert!(default_offline());
    std::env::remove_var("NIXTEST_TIMEOUT");
    std::env::remove_var("NIXTEST_NIX_OFFLINE");
}

#[test]
fn write_observation_writes_file_and_names_failure() {
    let work = TempDir::new("harness-observe").unwrap();
    let observation = json!([{"suite": "s", "case": "c", "actual": 1}]);
    let output = work.path.join("observation.json");
    write_observation_value(&observation, Some(&output)).unwrap();
    let parsed: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&output).unwrap()).unwrap();
    assert_eq!(parsed, observation);
    let error =
        write_observation_value(&json!([]), Some(&work.path.join("missing/out.json"))).unwrap_err();
    assert!(error.contains("cannot write observation"));
    remove_output(None);
    remove_output(Some(Path::new("/nonexistent/observation.json")));
    std::fs::write(&output, "stale").unwrap();
    remove_output(Some(&output));
    assert!(!output.exists());
}

#[test]
fn process_spawn_error_names_label_and_program() {
    let env: Vec<(String, String)> = std::env::vars().collect();
    let error = run_process(
        &["/nonexistent/nix".to_string()],
        Path::new("."),
        &env,
        5.0,
        "nix",
        MAX_STREAM_CHARS,
    )
    .unwrap_err();
    assert!(
        error.contains("cannot start nix '/nonexistent/nix'"),
        "{error}"
    );
}

#[test]
fn process_timeout_and_signal_fail() {
    let env: Vec<(String, String)> = std::env::vars().collect();
    let bash = bash();
    let timeout_error = run_process(
        &[bash.clone(), "-c".to_string(), "sleep 5".to_string()],
        Path::new("."),
        &env,
        0.2,
        "nix-instantiate",
        MAX_STREAM_CHARS,
    )
    .unwrap_err();
    assert!(
        timeout_error.contains("nix-instantiate evaluation timed out"),
        "{timeout_error}"
    );
    let signal_error = run_process(
        &[bash, "-c".to_string(), "kill -9 $$".to_string()],
        Path::new("."),
        &env,
        5.0,
        "nix",
        MAX_STREAM_CHARS,
    )
    .unwrap_err();
    assert!(signal_error.contains("signal 9"), "{signal_error}");
}
