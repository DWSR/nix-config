//! Root registration companion probe: collect declared evaluator diagnostics.

use crate::harness::{
    default_offline, default_timeout, evaluation_environment, excerpt, matched_patterns,
    nix_string, py_repr_str, remove_output, run_process, write_observation_value, TempDir,
    MAX_STREAM_CHARS,
};
use regex::Regex;
use serde_json::{json, Value};
use std::path::Path;

const DEFAULT_TIMEOUT_SECONDS: f64 = 300.0;

const UNRELATED_PATTERNS: &[&str] = &[
    r"cannot connect to daemon",
    r"cannot open connection to (?:remote )?store",
    r"connection refused",
    r"could not resolve hostname",
    r"temporary failure in name resolution",
    r"unable to download",
    r"no such file or directory",
    r"permission denied",
    r"store is read-only",
    r"sqlite",
    r"nix database",
    r"database is locked",
    r"read-only (?:file system|store)",
    r"cannot add (?:path|to store)",
    r"error: build of .* failed",
    r"failed to build",
    r"interrupted by the user",
    r"unable to start (?:the )?daemon",
    r"flakes are disabled",
    r"experimental nix feature .* is disabled",
    r"error: getting status of",
    r"error: cannot (?:access|stat)",
];

fn unrelated_regexes() -> Vec<(&'static str, Regex)> {
    UNRELATED_PATTERNS
        .iter()
        .map(|pattern| {
            (
                *pattern,
                Regex::new(&format!("(?i){pattern}")).expect("unrelated regex"),
            )
        })
        .collect()
}

pub struct Metadata {
    pub suite: String,
    pub case: String,
    pub fixture: String,
    pub control: String,
    pub expected_control: Value,
    pub required: Vec<String>,
    pub forbidden: Vec<String>,
    pub nix_bin: String,
}

fn required_environment(name: &str) -> Result<String, String> {
    match std::env::var(name) {
        Ok(value) if !value.is_empty() => Ok(value),
        _ => Err(format!("missing required environment variable {name}")),
    }
}

fn load_json_environment(name: &str) -> Result<Value, String> {
    let value = required_environment(name)?;
    serde_json::from_str(&value).map_err(|error| format!("{name} is not valid JSON: {error}"))
}

fn string_list(value: &Value, message: &str) -> Result<Vec<String>, String> {
    let items = value.as_array().ok_or_else(|| message.to_string())?;
    let mut out = Vec::new();
    for item in items {
        let text = item
            .as_str()
            .filter(|text| !text.is_empty())
            .ok_or_else(|| message.to_string())?;
        out.push(text.to_string());
    }
    Ok(out)
}

fn load_metadata() -> Result<Metadata, String> {
    let required_value = load_json_environment("NIXTEST_ROOT_REQUIRED")?;
    let required = match required_value.as_array() {
        Some(items) if !items.is_empty() => string_list(
            &required_value,
            "NIXTEST_ROOT_REQUIRED must be a nonempty string list",
        )?,
        _ => return Err("NIXTEST_ROOT_REQUIRED must be a nonempty string list".to_string()),
    };
    let forbidden_value = load_json_environment("NIXTEST_ROOT_FORBIDDEN")?;
    let forbidden = string_list(
        &forbidden_value,
        "NIXTEST_ROOT_FORBIDDEN must be a string list",
    )?;
    let expected_control = load_json_environment("NIXTEST_ROOT_EXPECTED_CONTROL")?;
    if !expected_control.is_object() {
        return Err("NIXTEST_ROOT_EXPECTED_CONTROL must be a JSON object".to_string());
    }
    Ok(Metadata {
        suite: required_environment("NIXTEST_ROOT_SUITE")?,
        case: required_environment("NIXTEST_ROOT_CASE")?,
        fixture: required_environment("NIXTEST_ROOT_FIXTURE")?,
        control: required_environment("NIXTEST_ROOT_CONTROL")?,
        expected_control,
        required,
        forbidden,
        nix_bin: required_environment("NIXTEST_NIX_BIN")?,
    })
}

fn run_nix(
    nix_bin: &str,
    expression: &str,
    env: &[(String, String)],
    work_dir: &Path,
    timeout: f64,
    offline: bool,
) -> Result<(i32, String, String), String> {
    let mut argv = vec![
        nix_bin.to_string(),
        "eval".to_string(),
        "--impure".to_string(),
        "--no-write-lock-file".to_string(),
    ];
    if offline {
        argv.push("--offline".to_string());
    }
    argv.push("--json".to_string());
    argv.push("--expr".to_string());
    argv.push(expression.to_string());
    run_process(&argv, work_dir, env, timeout, "nix", MAX_STREAM_CHARS)
}

pub fn fixture_expression(path: &str) -> String {
    format!("import (/. + {})", nix_string(path))
}

fn evaluate_control(
    metadata: &Metadata,
    env: &[(String, String)],
    work_dir: &Path,
    timeout: f64,
    offline: bool,
) -> Result<(), String> {
    let (status, stdout, stderr) = run_nix(
        &metadata.nix_bin,
        &fixture_expression(&metadata.control),
        env,
        work_dir,
        timeout,
        offline,
    )?;
    if status != 0 {
        let detail = excerpt(&stderr, 2000);
        return Err(format!(
            "control fixture failed with status {status}: {}",
            if detail.is_empty() {
                "no stderr".to_string()
            } else {
                detail
            }
        ));
    }
    let rendered: Value = serde_json::from_str(&stdout).map_err(|error| {
        let detail = excerpt(&stdout, 2000);
        format!(
            "control fixture did not return JSON ({error}): {}",
            if detail.is_empty() {
                "no stdout".to_string()
            } else {
                detail
            }
        )
    })?;
    if rendered != metadata.expected_control {
        return Err(format!(
            "control fixture identity is {}, expected {}",
            excerpt(&serde_json::to_string(&rendered).unwrap_or_default(), 2000),
            excerpt(
                &serde_json::to_string(&metadata.expected_control).unwrap_or_default(),
                2000
            )
        ));
    }
    Ok(())
}

pub fn validate_rejection(metadata: &Metadata, stderr: &str) -> Result<String, String> {
    let missing: Vec<&String> = metadata
        .required
        .iter()
        .filter(|fragment| !stderr.contains((*fragment).as_str()))
        .collect();
    if !missing.is_empty() {
        let detail = excerpt(stderr, 2000);
        return Err(format!(
            "case {} is missing required diagnostic fragment(s): {}\nstderr:\n{}",
            py_repr_str(&metadata.case),
            missing
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            if detail.is_empty() {
                "no stderr".to_string()
            } else {
                detail
            }
        ));
    }
    let found_forbidden: Vec<&String> = metadata
        .forbidden
        .iter()
        .filter(|fragment| stderr.contains((*fragment).as_str()))
        .collect();
    if !found_forbidden.is_empty() {
        return Err(format!(
            "case {} has a forbidden activation diagnostic: {}",
            py_repr_str(&metadata.case),
            found_forbidden
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let regexes = unrelated_regexes();
    let unrelated = matched_patterns(&regexes, stderr);
    if !unrelated.is_empty() {
        return Err(format!(
            "case {} has an unrelated evaluator failure: {}",
            py_repr_str(&metadata.case),
            unrelated.join(", ")
        ));
    }
    let error_line = Regex::new(r"^\s*error:\s*(.*)$").expect("error line regex");
    for line in stderr.lines() {
        if let Some(captures) = error_line.captures(line) {
            let message = captures.get(1).map(|m| m.as_str()).unwrap_or("");
            if metadata
                .required
                .iter()
                .any(|fragment| message.contains(fragment.as_str()))
            {
                let trimmed = message.trim();
                if !trimmed.is_empty() {
                    return Ok(trimmed.to_string());
                }
            }
        }
    }
    Err(format!(
        "case {} is missing its required diagnostic line",
        py_repr_str(&metadata.case)
    ))
}

pub fn collect_observations(
    metadata: &Metadata,
    timeout: f64,
    offline: bool,
) -> Result<Value, String> {
    for path in [&metadata.control, &metadata.fixture] {
        if !Path::new(path).is_file() {
            return Err(format!("missing locked fixture {path}"));
        }
    }
    let work = TempDir::new("nixtest-root-probe")?;
    let env = evaluation_environment(&work.path)?;
    evaluate_control(metadata, &env, &work.path, timeout, offline)?;
    let (status, _stdout, stderr) = run_nix(
        &metadata.nix_bin,
        &fixture_expression(&metadata.fixture),
        &env,
        &work.path,
        timeout,
        offline,
    )?;
    if status == 0 {
        let name = Path::new(&metadata.fixture)
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        return Err(format!(
            "invalid fixture {name} evaluated successfully; expected its diagnostic"
        ));
    }
    let diagnostic = validate_rejection(metadata, &stderr)?;
    Ok(json!([{
        "suite": metadata.suite,
        "case": metadata.case,
        "actual": {
            "status": status,
            "signal": Value::Null,
            "diagnostic": diagnostic,
        },
    }]))
}

struct Args {
    timeout: f64,
    offline: bool,
    output: Option<String>,
}

fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut timeout: Option<f64> = None;
    let mut offline: Option<bool> = None;
    let mut output: Option<String> = None;
    let mut index = 0;
    while index < argv.len() {
        match argv[index].as_str() {
            "--timeout" => {
                let value = argv
                    .get(index + 1)
                    .ok_or("argument --timeout: expected one argument")?;
                timeout = Some(value.parse::<f64>().map_err(|_| {
                    format!(
                        "argument --timeout: invalid float value: {}",
                        py_repr_str(value)
                    )
                })?);
                index += 2;
            }
            "--offline" => {
                offline = Some(true);
                index += 1;
            }
            "--output" => {
                output = Some(
                    argv.get(index + 1)
                        .ok_or("argument --output: expected one argument")?
                        .clone(),
                );
                index += 2;
            }
            other => return Err(format!("unrecognized arguments: {other}")),
        }
    }
    let timeout = match timeout {
        Some(value) => value,
        None => default_timeout(DEFAULT_TIMEOUT_SECONDS)?,
    };
    if timeout <= 0.0 {
        return Err("--timeout must be positive".to_string());
    }
    Ok(Args {
        timeout,
        offline: offline.unwrap_or_else(default_offline),
        output,
    })
}

pub fn main(argv: &[String]) -> i32 {
    let args = match parse_args(argv) {
        Ok(args) => args,
        Err(error) => {
            eprintln!("nixtest-eval-root-registration: {error}");
            return 2;
        }
    };
    let result = (|| -> Result<(), String> {
        let metadata = load_metadata()?;
        let observations = collect_observations(&metadata, args.timeout, args.offline)?;
        let output_path = args.output.as_deref().map(Path::new);
        write_observation_value(&observations, output_path)
    })();
    match result {
        Ok(()) => 0,
        Err(error) => {
            remove_output(args.output.as_deref().map(Path::new));
            eprintln!("nixtest-eval-root-registration: {error}");
            1
        }
    }
}
