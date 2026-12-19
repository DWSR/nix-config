//! Fabro VM sandbox pin companion fixtures.

use crate::area_common::{
    absolute, matched_unrelated, parse_args, required, ParseOptions, AREA_UNRELATED_PATTERNS,
};
use crate::harness::{
    evaluation_environment, excerpt, nix_string, py_repr_str, remove_output, run_process,
    write_observation_value, TempDir, MAX_STREAM_CHARS,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const DEFAULT_TIMEOUT_SECONDS: f64 = 120.0;
const SUITE: &str = "fabro-vm/sandbox-pin";
const PINNED_REV: &str = "8e875fb8eeb28947e2b4c3e7552f511d8d1f405a";
const PINNED_NAR_HASH: &str = "sha256-uPdgkgNV4nOKeGRH2Ucy0XlR0pVgfxvi7w55GfBVo3A=";
const PINNED_NODE: &str = "nix-snapshotter_2";
const PINNED_NAME: &str = "fabro-sandbox-pinned";
const CONTROLS: &[&str] = &["flake.lock.renamed", "flake.lock.follows"];
const INVALID_CASES: &[(&str, &str, &str)] = &[
    (
        "flake.lock.unpinned",
        "the pinned wrapper rejects an unpinned node with the named message",
        "fabro-sandbox-pinned: the node 'nix-snapshotter_2' resolved from flake.lock root.inputs.nix-snapshotter is unpinned",
    ),
    (
        "flake.lock.missing",
        "the pinned wrapper rejects a lock without the root edge with the named message",
        "fabro-sandbox-pinned: flake.lock has no root.inputs.nix-snapshotter edge",
    ),
    (
        "flake.lock.dangling",
        "the pinned wrapper rejects a dangling root edge with the named message",
        "fabro-sandbox-pinned: flake.lock root.inputs.nix-snapshotter edge is dangling",
    ),
];

pub struct Args {
    pub area_root: PathBuf,
    pub nix_bin: String,
    pub timeout: f64,
    pub output: Option<String>,
}

fn parse_app_args(argv: &[String]) -> Result<Args, String> {
    let parsed = parse_args(
        argv,
        ParseOptions {
            default_timeout: DEFAULT_TIMEOUT_SECONDS,
            default_nix: "nix-instantiate",
            nix_env: "NIXTEST_NIX_INSTANTIATE_BIN",
            support_offline: false,
        },
    )?;
    let area_root = required(parsed.area_root, "--area-root", "AREA_ROOT")?;
    Ok(Args {
        area_root: absolute(&area_root),
        nix_bin: parsed.nix_bin,
        timeout: parsed.timeout,
        output: parsed.output,
    })
}

fn fixture_lock(area_root: &Path, name: &str) -> PathBuf {
    area_root
        .join("tests")
        .join("sandbox")
        .join("fixtures")
        .join(name)
}

fn build_expression(area_root: &Path, lock_name: &str) -> String {
    let check_path = area_root.join("scripts").join("fabro-sandbox-pinned.nix");
    let lock_file = fixture_lock(area_root, lock_name);
    format!(
        r#"
let
  lib = {{ assertMsg = cond: msg: if cond then true else throw msg; }};
  pkgs = {{
    inherit lib;
    runCommand = name: env: text: {{
      inherit name env text;
      passthru = env.passthru or {{ }};
    }};
  }};
in
import {} {{
  inherit pkgs;
  lockFile = {};
}}
"#,
        nix_string(&check_path.to_string_lossy()),
        nix_string(&lock_file.to_string_lossy()),
    )
}

fn run_eval(
    nix_bin: &str,
    expression: &str,
    env: &[(String, String)],
    work_dir: &Path,
    timeout: f64,
) -> Result<(i32, String, String), String> {
    let argv = vec![
        nix_bin.to_string(),
        "--eval".to_string(),
        "--strict".to_string(),
        "--json".to_string(),
        "--store".to_string(),
        "dummy://".to_string(),
        "--expr".to_string(),
        expression.to_string(),
    ];
    run_process(
        &argv,
        work_dir,
        env,
        timeout,
        "nix-instantiate",
        MAX_STREAM_CHARS,
    )
}

fn evaluate_control(
    args: &Args,
    env: &[(String, String)],
    work_dir: &Path,
    lock_name: &str,
) -> Result<(), String> {
    let (status, stdout, stderr) = run_eval(
        &args.nix_bin,
        &build_expression(&args.area_root, lock_name),
        env,
        work_dir,
        args.timeout,
    )?;
    if status != 0 {
        let detail = excerpt(&stderr, 2000);
        return Err(format!(
            "control fixture {lock_name} failed with status {status}: {}",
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
            "control fixture {lock_name} did not return JSON ({error}): {}",
            if detail.is_empty() {
                "no stdout".to_string()
            } else {
                detail
            }
        )
    })?;
    let object = rendered
        .as_object()
        .ok_or_else(|| format!("control fixture {lock_name} result is not a JSON object"))?;
    if object.get("name").and_then(Value::as_str) != Some(PINNED_NAME) {
        return Err(format!(
            "control fixture {lock_name} rendered an unexpected derivation name: {}",
            excerpt(
                &object
                    .get("name")
                    .map(|value| match value.as_str() {
                        Some(text) => text.to_string(),
                        None => value.to_string(),
                    })
                    .unwrap_or_else(|| "None".to_string()),
                2000
            )
        ));
    }
    let passthru = object.get("passthru").and_then(Value::as_object);
    if passthru
        .and_then(|values| values.get("node"))
        .and_then(Value::as_str)
        != Some(PINNED_NODE)
    {
        return Err(format!(
            "control fixture {lock_name} rendered an unexpected wrapper node"
        ));
    }
    let env_attrs = object
        .get("env")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("control fixture {lock_name} rendered no environment"))?;
    if env_attrs.get("rev").and_then(Value::as_str) != Some(PINNED_REV) {
        return Err(format!(
            "control fixture {lock_name} rendered an unexpected locked revision"
        ));
    }
    if env_attrs.get("narHash").and_then(Value::as_str) != Some(PINNED_NAR_HASH) {
        return Err(format!(
            "control fixture {lock_name} rendered an unexpected locked narHash"
        ));
    }
    Ok(())
}

pub fn validate_invalid(
    lock_name: &str,
    required_fragment: &str,
    stderr: &str,
) -> Result<String, String> {
    if !stderr.contains(required_fragment) {
        return Err(format!(
            "missing required diagnostic fragment for {lock_name}: {required_fragment}"
        ));
    }
    let unrelated = matched_unrelated(AREA_UNRELATED_PATTERNS, stderr);
    if !unrelated.is_empty() {
        return Err(format!(
            "unrelated evaluator failure appeared for {lock_name}: {}",
            unrelated.join(", ")
        ));
    }
    for line in stderr.lines() {
        if line.contains(required_fragment) {
            return Ok(line.to_string());
        }
    }
    Err(format!(
        "missing required diagnostic line for {lock_name} with {}",
        py_repr_str(required_fragment)
    ))
}

pub fn collect_observations(args: &Args) -> Result<Value, String> {
    for lock_name in CONTROLS {
        let path = fixture_lock(&args.area_root, lock_name);
        if !path.is_file() {
            return Err(format!("missing locked fixture {}", path.display()));
        }
    }
    for (lock_name, _case, _fragment) in INVALID_CASES {
        let path = fixture_lock(&args.area_root, lock_name);
        if !path.is_file() {
            return Err(format!("missing locked fixture {}", path.display()));
        }
    }
    let mut observations = Vec::new();
    let work = TempDir::new("nixtest-eval-sandbox-pin")?;
    let env = evaluation_environment(&work.path)?;
    for lock_name in CONTROLS {
        evaluate_control(args, &env, &work.path, lock_name)?;
    }
    for (lock_name, case, required_fragment) in INVALID_CASES {
        let (status, stdout, stderr) = run_eval(
            &args.nix_bin,
            &build_expression(&args.area_root, lock_name),
            &env,
            &work.path,
            args.timeout,
        )?;
        if status == 0 {
            return Err(format!(
                "invalid fixture {lock_name} evaluated successfully; expected its named diagnostic"
            ));
        }
        let diagnostic = validate_invalid(lock_name, required_fragment, &stderr)?;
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
            eprintln!("nixtest-eval-sandbox-pin: {error}");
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
            eprintln!("nixtest-eval-sandbox-pin: {error}");
            1
        }
    }
}
