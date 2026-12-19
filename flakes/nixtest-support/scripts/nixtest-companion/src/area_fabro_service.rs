//! Fabro service keychain companion fixture.

use crate::area_common::{
    absolute, matched_unrelated, parse_args, required, ParseOptions, AREA_UNRELATED_PATTERNS,
};
use crate::harness::{
    evaluation_environment, excerpt, nix_string, py_repr_str, remove_output, run_process,
    write_observation_value, TempDir, MAX_STREAM_CHARS,
};
use regex::Regex;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const DEFAULT_TIMEOUT_SECONDS: f64 = 300.0;
const SUITE: &str = "fabro/fabro-service";
const CASE: &str = "undeclared keychain secret references fail the eval loudly";
const REQUIRED_FRAGMENT: &str =
    "programs.fabro.keychainSecrets.SESSION_SECRET must name a home.mcp.keychainSecrets entry";
const FORBIDDEN_FRAGMENTS: &[&str] =
    &["unavailable from macOS Keychain", "not starting without it"];
const CONTROL_PROGRAM_ARGUMENTS: &[&str] = &["server", "start", "--foreground", "--no-web"];

pub struct Args {
    pub area_root: PathBuf,
    pub nixpkgs_path: String,
    pub home_manager_path: String,
    pub system: String,
    pub nix_bin: String,
    pub timeout: f64,
    pub output: Option<String>,
    pub offline: bool,
}

fn parse_app_args(argv: &[String]) -> Result<Args, String> {
    let parsed = parse_args(
        argv,
        ParseOptions {
            default_timeout: DEFAULT_TIMEOUT_SECONDS,
            default_nix: "nix",
            nix_env: "NIXTEST_NIX_BIN",
            support_offline: true,
        },
    )?;
    let area_root = required(parsed.area_root, "--area-root", "AREA_ROOT")?;
    let nixpkgs_path = required(parsed.nixpkgs_path, "--nixpkgs-path", "NIXPKGS_PATH")?;
    let home_manager_path = required(
        parsed.home_manager_path,
        "--home-manager-path",
        "HOME_MANAGER_PATH",
    )?;
    let system = required(parsed.system, "--system", "SYSTEM")?;
    Ok(Args {
        area_root: absolute(&area_root),
        nixpkgs_path,
        home_manager_path,
        system,
        nix_bin: parsed.nix_bin,
        timeout: parsed.timeout,
        output: parsed.output,
        offline: parsed.offline,
    })
}

fn fixture_paths(area_root: &Path) -> (PathBuf, PathBuf) {
    let fixtures = area_root.join("tests").join("nixtest").join("fixtures");
    (
        fixtures.join("fabro-service-valid-control.nix"),
        fixtures.join("fabro-service-undeclared-keychain.nix"),
    )
}

fn build_expression(
    area_root: &Path,
    nixpkgs_path: &str,
    home_manager_path: &str,
    system: &str,
    fixture: &Path,
) -> String {
    format!(
        r#"
let
  pkgs = import {} {{
    system = {};
    overlays = [
      (_final: prev: {{
        fabro = prev.runCommand "fabro-fixture" {{ }} ''
          mkdir -p "$out/bin"
          printf '#!/bin/sh\\nexit 0\\n' >"$out/bin/fabro"
          chmod +x "$out/bin/fabro"
        '';
      }})
    ];
  }};
  hmLib = import {} {{
    lib = import {};
  }};
  hm = hmLib.homeManagerConfiguration {{
    inherit pkgs;
    modules = [
      {}
      {{
        home.username = "fabro-test";
        home.homeDirectory = "/Users/fabro-test";
        home.stateVersion = "26.05";
        manual.manpages.enable = false;
      }}
      (import {})
    ];
  }};
  agent = hm.config.launchd.agents.fabro;
in
{{
  hasAgent = hm.config.launchd.agents ? fabro;
  programArguments = map toString agent.config.ProgramArguments;
  wrapper = hm.config.programs.fabro._wrapper;
}}
"#,
        nix_string(nixpkgs_path),
        nix_string(system),
        nix_string(&format!("{home_manager_path}/lib")),
        nix_string(&format!("{nixpkgs_path}/lib")),
        nix_string(
            &area_root
                .join("modules")
                .join("fabro.nix")
                .to_string_lossy()
        ),
        nix_string(&fixture.to_string_lossy()),
    )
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

fn evaluate_control(
    args: &Args,
    env: &[(String, String)],
    work_dir: &Path,
    fixture: &Path,
) -> Result<(), String> {
    let (status, stdout, stderr) = run_nix(
        &args.nix_bin,
        &build_expression(
            &args.area_root,
            &args.nixpkgs_path,
            &args.home_manager_path,
            &args.system,
            fixture,
        ),
        env,
        work_dir,
        args.timeout,
        args.offline,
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
    let object = rendered
        .as_object()
        .ok_or_else(|| "control fixture result is not a JSON object".to_string())?;
    if object.get("hasAgent").and_then(Value::as_bool) != Some(true) {
        return Err("control fixture did not register the fabro launchd agent".to_string());
    }
    if !object.get("wrapper").is_none_or(Value::is_null) {
        return Err("control fixture rendered an unexpected keychain wrapper".to_string());
    }
    let program_arguments = object
        .get("programArguments")
        .and_then(Value::as_array)
        .filter(|arguments| arguments.len() >= 2)
        .ok_or_else(|| "control fixture rendered invalid program arguments".to_string())?;
    let executable = program_arguments[0].as_str().unwrap_or("");
    let suffix = Regex::new(r"/bin/fabro$").expect("fabro suffix regex");
    if !suffix.is_match(executable) {
        return Err(format!(
            "control fixture rendered an unexpected fabro executable: {}",
            excerpt(executable, 2000)
        ));
    }
    let rest: Vec<&str> = program_arguments[1..]
        .iter()
        .filter_map(Value::as_str)
        .collect();
    if rest != CONTROL_PROGRAM_ARGUMENTS || rest.len() != program_arguments.len() - 1 {
        return Err(format!(
            "control fixture rendered unexpected program arguments: {}",
            excerpt(
                &serde_json::to_string(&program_arguments[1..]).unwrap_or_default(),
                2000
            )
        ));
    }
    Ok(())
}

pub fn validate_invalid(stderr: &str, forbidden_fragments: &[&str]) -> Result<String, String> {
    if !stderr.contains(REQUIRED_FRAGMENT) {
        return Err(format!(
            "missing required diagnostic fragment(s): {REQUIRED_FRAGMENT}"
        ));
    }
    let found_forbidden: Vec<&str> = forbidden_fragments
        .iter()
        .copied()
        .filter(|fragment| stderr.contains(fragment))
        .collect();
    if !found_forbidden.is_empty() {
        return Err(format!(
            "forbidden keychain wrapper diagnostic appeared: {}",
            found_forbidden.join(", ")
        ));
    }
    let unrelated = matched_unrelated(AREA_UNRELATED_PATTERNS, stderr);
    if !unrelated.is_empty() {
        return Err(format!(
            "unrelated evaluator failure appeared: {}",
            unrelated.join(", ")
        ));
    }
    for line in stderr.lines() {
        if line.contains(REQUIRED_FRAGMENT) {
            return Ok(line.to_string());
        }
    }
    Err(format!(
        "missing required diagnostic line with {}",
        py_repr_str(REQUIRED_FRAGMENT)
    ))
}

pub fn collect_observations(args: &Args) -> Result<Value, String> {
    let (valid_fixture, invalid_fixture) = fixture_paths(&args.area_root);
    for fixture in [&valid_fixture, &invalid_fixture] {
        if !fixture.is_file() {
            return Err(format!("missing locked fixture {}", fixture.display()));
        }
    }
    let work = TempDir::new("nixtest-eval-fabro-service")?;
    let env = evaluation_environment(&work.path)?;
    evaluate_control(args, &env, &work.path, &valid_fixture)?;
    let (status, stdout, stderr) = run_nix(
        &args.nix_bin,
        &build_expression(
            &args.area_root,
            &args.nixpkgs_path,
            &args.home_manager_path,
            &args.system,
            &invalid_fixture,
        ),
        &env,
        &work.path,
        args.timeout,
        args.offline,
    )?;
    if status == 0 {
        return Err(
            "invalid fixture evaluated successfully; expected the undeclared-keychain diagnostic"
                .to_string(),
        );
    }
    let diagnostic = validate_invalid(&stderr, FORBIDDEN_FRAGMENTS)?;
    Ok(json!([{
        "suite": SUITE,
        "case": CASE,
        "actual": {
            "status": status,
            "signal": Value::Null,
            "stdout": stdout,
            "stderr": stderr,
            "diagnostic": diagnostic,
        },
    }]))
}

pub fn main(argv: &[String]) -> i32 {
    let args = match parse_app_args(argv) {
        Ok(args) => args,
        Err(error) => {
            eprintln!("nixtest-eval-fabro-service: {error}");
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
            eprintln!("nixtest-eval-fabro-service: {error}");
            1
        }
    }
}
