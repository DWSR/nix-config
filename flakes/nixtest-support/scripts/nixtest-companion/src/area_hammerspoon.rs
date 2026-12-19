//! macOS Desktop Hammerspoon keybinding companion fixtures.

use crate::area_common::{absolute, matched_unrelated, parse_args, required, ParseOptions};
use crate::harness::{
    evaluation_environment, excerpt, nix_string, py_repr_str, remove_output, run_process,
    write_observation_value, TempDir, MAX_STREAM_CHARS,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const DEFAULT_TIMEOUT_SECONDS: f64 = 120.0;
const SUITE: &str = "macos-desktop/hammerspoon-keybindings";
const CONTROL: &str = "validMulti";
const CONTROL_FRAGMENTS: &[&str] = &["hs.automaticallyCheckForUpdates(false)", "hs.hotkey.bind("];

const HAMMER_UNRELATED_PATTERNS: &[&str] = &[
    r"cannot connect to daemon",
    r"cannot open connection to (?:remote )?store",
    r"cannot query (?:the )?store",
    r"connection refused",
    r"could not resolve hostname",
    r"temporary failure in name resolution",
    r"unable to download",
    r"error: .* is not valid",
    r"no such file or directory",
    r"was not found",
    r"permission denied",
    r"store path",
    r"store is read-only",
    r"sqlite",
    r"nix database",
    r"database is locked",
    r"unable to (?:open|query) .*database",
    r"read-only (?:file system|store)",
    r"cannot be created in read-only mode",
    r"cannot add (?:path|to store)",
    r"error: build of .* failed",
    r"failed to build",
    r"builder failed",
    r"interrupted by the user",
    r"unable to start (?:the )?daemon",
    r"daemon .* failed",
    r"flakes are disabled",
    r"experimental nix feature .* is disabled",
    r"error: flake",
    r"does not provide attribute",
    r"is not a flake",
    r"error: getting status of",
    r"error: cannot (?:access|stat)",
];

const CASES: &[(&str, &str, &str)] = &[
    (
        "duplicate",
        "malformed set \"duplicate\" aborts renderer evaluation naming the offence (4.3)",
        "duplicate hotkey 'cmd+ctrl+a'",
    ),
    (
        "zeroAction",
        "malformed set \"zeroAction\" aborts renderer evaluation naming the offence (4.3)",
        "declares no action",
    ),
    (
        "twoAction",
        "malformed set \"twoAction\" aborts renderer evaluation naming the offence (4.3)",
        "declares 2 actions",
    ),
    (
        "emptyKey",
        "malformed set \"emptyKey\" aborts renderer evaluation naming the offence (4.3)",
        "is missing its key",
    ),
    (
        "badMod",
        "malformed set \"badMod\" aborts renderer evaluation naming the offence (4.3)",
        "unsupported modifier(s) hyper",
    ),
    (
        "badKey",
        "malformed set \"badKey\" aborts renderer evaluation naming the offence (4.3)",
        "unsupported key 'F21'",
    ),
];

pub struct Args {
    pub area_root: PathBuf,
    pub nixpkgs_path: String,
    pub nix_bin: String,
    pub timeout: f64,
    pub output: Option<String>,
}

fn parse_app_args(argv: &[String]) -> Result<Args, String> {
    let parsed = parse_args(
        argv,
        ParseOptions {
            default_timeout: DEFAULT_TIMEOUT_SECONDS,
            default_nix: "nix",
            nix_env: "NIXTEST_NIX_BIN",
            support_offline: false,
        },
    )?;
    let area_root = required(parsed.area_root, "--area-root", "AREA_ROOT")?;
    let nixpkgs_path = required(parsed.nixpkgs_path, "--nixpkgs-path", "NIXPKGS_PATH")?;
    Ok(Args {
        area_root: absolute(&area_root),
        nixpkgs_path,
        nix_bin: parsed.nix_bin,
        timeout: parsed.timeout,
        output: parsed.output,
    })
}

fn fixture_path(area_root: &Path) -> PathBuf {
    area_root
        .join("tests")
        .join("hammerspoon-keybindings")
        .join("fixtures.nix")
}

fn build_expression(area_root: &Path, nixpkgs_path: &str, fixture: &str) -> String {
    format!(
        "\nlet\n  lib = (import {} {{ system = builtins.currentSystem; }}).lib;\n  fixtures = import {};\n  render = import {} {{ inherit lib; }};\nin\nrender fixtures.{}\n",
        nix_string(nixpkgs_path),
        nix_string(&fixture_path(area_root).to_string_lossy()),
        nix_string(
            &area_root
                .join("modules")
                .join("hammerspoon-keybindings")
                .join("render.nix")
                .to_string_lossy()
        ),
        fixture,
    )
}

fn run_nix(
    nix_bin: &str,
    expression: &str,
    env: &[(String, String)],
    work_dir: &Path,
    timeout: f64,
) -> Result<(i32, String, String), String> {
    let argv = vec![
        nix_bin.to_string(),
        "eval".to_string(),
        "--raw".to_string(),
        "--impure".to_string(),
        "--no-write-lock-file".to_string(),
        "--expr".to_string(),
        expression.to_string(),
    ];
    run_process(&argv, work_dir, env, timeout, "nix", MAX_STREAM_CHARS)
}

fn evaluate_control(args: &Args, env: &[(String, String)], work_dir: &Path) -> Result<(), String> {
    let (status, stdout, stderr) = run_nix(
        &args.nix_bin,
        &build_expression(&args.area_root, &args.nixpkgs_path, CONTROL),
        env,
        work_dir,
        args.timeout,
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
    if stdout.trim().is_empty() {
        return Err("control fixture rendered an empty config".to_string());
    }
    for fragment in CONTROL_FRAGMENTS {
        if !stdout.contains(fragment) {
            return Err(format!(
                "control fixture is missing {} in its rendered config",
                py_repr_str(fragment)
            ));
        }
    }
    Ok(())
}

pub fn validate_invalid(
    fixture: &str,
    message_fragment: &str,
    stderr: &str,
) -> Result<String, String> {
    if !stderr.contains("hammerspoon-keybindings:") {
        return Err(format!(
            "case {} is missing the renderer's hammerspoon-keybindings: prefix",
            py_repr_str(fixture)
        ));
    }
    if !stderr.contains(message_fragment) {
        return Err(format!(
            "case {} is missing required diagnostic fragment: {message_fragment}",
            py_repr_str(fixture)
        ));
    }
    let unrelated = matched_unrelated(HAMMER_UNRELATED_PATTERNS, stderr);
    if !unrelated.is_empty() {
        return Err(format!(
            "case {} has an unrelated evaluator failure: {}",
            py_repr_str(fixture),
            unrelated.join(", ")
        ));
    }
    for line in stderr.lines() {
        if line.contains(message_fragment) {
            return Ok(line.to_string());
        }
    }
    Err(format!(
        "case {} is missing a diagnostic line with {}",
        py_repr_str(fixture),
        py_repr_str(message_fragment)
    ))
}

pub fn collect_observations(args: &Args) -> Result<Value, String> {
    let fixtures = fixture_path(&args.area_root);
    if !fixtures.is_file() {
        return Err(format!("missing locked fixture {}", fixtures.display()));
    }
    let mut observations = Vec::new();
    let work = TempDir::new("nixtest-eval-hammerspoon-keybindings")?;
    let env = evaluation_environment(&work.path)?;
    evaluate_control(args, &env, &work.path)?;
    for (fixture, case, message_fragment) in CASES {
        let (status, stdout, stderr) = run_nix(
            &args.nix_bin,
            &build_expression(&args.area_root, &args.nixpkgs_path, fixture),
            &env,
            &work.path,
            args.timeout,
        )?;
        if status == 0 {
            return Err(format!(
                "invalid fixture {fixture} evaluated successfully; expected its diagnostic"
            ));
        }
        let diagnostic = validate_invalid(fixture, message_fragment, &stderr)?;
        observations.push(json!({
            "suite": SUITE,
            "case": case,
            "actual": {
                "status": status,
                "signal": Value::Null,
                "stdout": stdout,
                "stderr": stderr,
                "diagnostic": diagnostic,
            },
        }));
    }
    Ok(Value::Array(observations))
}

pub fn main(argv: &[String]) -> i32 {
    let args = match parse_app_args(argv) {
        Ok(args) => args,
        Err(error) => {
            eprintln!("nixtest-eval-hammerspoon-keybindings: {error}");
            return 2;
        }
    };
    let result = (|| -> Result<(), String> {
        let observations = collect_observations(&args)?;
        write_observation_value(&observations, args.output.as_deref().map(Path::new))
    })();
    match result {
        Ok(()) => 0,
        Err(error) => {
            remove_output(args.output.as_deref().map(Path::new));
            eprintln!("nixtest-eval-hammerspoon-keybindings: {error}");
            1
        }
    }
}
