//! Root LiteLLM service companion: evaluate fixed Home Manager diagnostics.

use crate::harness::{
    default_timeout, excerpt, matched_patterns, nix_string, py_repr_str, remove_output,
    run_process, write_observation_value, MAX_STREAM_CHARS,
};
use regex::Regex;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const DEFAULT_TIMEOUT_SECONDS: f64 = 300.0;
const SUITE: &str = "root/litellm-service";
const FIXTURE_DIR: &str = "tests/nixtest-migration/root/fixtures/litellm-service";
const CONTROL_FIXTURE: &str = "control.nix";

fn control_projection() -> Value {
    json!({
        "hasAgent": true,
        "label": "dev.dwsr.litellm",
        "wrapperRendered": true,
        "settingsRendered": true,
        "masterKeyExcluded": true,
    })
}

struct Case {
    fixture: &'static str,
    case: &'static str,
    diagnostic: &'static str,
}

const CASES: &[Case] = &[
    Case {
        fixture: "empty-settings.nix",
        case: "enabled with empty settings fails the eval loudly",
        diagnostic: "programs.litellm.settings must be non-empty",
    },
    Case {
        fixture: "undeclared-master-key-reference.nix",
        case: "masterKeyReference must name a declared keychain secret when home.mcp is in scope",
        diagnostic: "programs.litellm.masterKeyReference must name a home.mcp.keychainSecrets entry",
    },
    Case {
        fixture: "undeclared-provider-key-reference.nix",
        case: "undeclared provider key references fail the eval loudly",
        diagnostic: "programs.litellm.providerKeys.OPENCODE_API_KEY must name a home.mcp.keychainSecrets entry",
    },
];

const CONTROL_EXPRESSION: &str = r#"
let
  wrapperPath = toString config.programs.litellm._wrapper;
  settingsPath = toString config.programs.litellm._settingsFile;
in
{
  hasAgent = config.launchd.agents ? litellm;
  label = config.launchd.agents.litellm.config.Label;
  wrapperRendered = lib.hasInfix "litellm-launchd-wrapper" wrapperPath;
  settingsRendered = lib.hasInfix "litellm-config.yaml" settingsPath;
  masterKeyExcluded =
    !(config.launchd.agents.litellm.config.EnvironmentVariables
      ? LITELLM_MASTER_KEY);
}
"#;

const REJECTION_EXPRESSION: &str = "builtins.toJSON config.launchd.agents.litellm.config.Label";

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
    r"error: path .* is not valid",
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

fn reject_unrelated(stderr: &str) -> Result<(), String> {
    let regexes = unrelated_regexes();
    let unrelated = matched_patterns(&regexes, stderr);
    if !unrelated.is_empty() {
        let detail = excerpt(stderr, 2000);
        return Err(format!(
            "the evaluator hit an unrelated Nix/store/daemon error: {}\nstderr:\n{}",
            unrelated.join(", "),
            if detail.is_empty() {
                "no stderr".to_string()
            } else {
                detail
            }
        ));
    }
    Ok(())
}

fn evaluation_expression(repo: &Path, fixture_path: &str, projection: &str) -> String {
    format!(
        r#"
let
  repo = {};
  flake = builtins.getFlake (toString repo);
  nixpkgs = flake.inputs.nixpkgs;
  pkgs = import nixpkgs {{
    system = builtins.currentSystem;
    overlays = [ flake.overlays.fixed-packages ];
  }};
  lib = pkgs.lib;
  fakeMcp = {{ lib, ... }}: {{
    options.home.mcp.keychainSecrets = lib.mkOption {{
      type = lib.types.attrsOf lib.types.str;
      default = {{ }};
    }};
  }};
  base = {{ pkgs, lib, ... }}: {{
    home.username = "litellm-test";
    home.homeDirectory = "/Users/litellm-test";
    home.stateVersion = "26.05";
    home.packages = lib.mkForce [ ];
    programs.litellm.package = pkgs.writeShellScriptBin "litellm" "exit 0";
  }};
  home = flake.inputs.home-manager.lib.homeManagerConfiguration {{
    inherit pkgs;
    modules = [
      (/. + (repo + "/flakes/litellm/home-manager.nix"))
      fakeMcp
      base
      (import (/. + {}))
    ];
  }};
  config = home.config;
in
{}
"#,
        nix_string(&repo.to_string_lossy()),
        nix_string(fixture_path),
        projection,
    )
}

fn run_nix(
    nix_bin: &str,
    expression: &str,
    repo: &Path,
    timeout: f64,
) -> Result<(i32, String, String), String> {
    let argv = vec![
        nix_bin.to_string(),
        "eval".to_string(),
        "--json".to_string(),
        "--impure".to_string(),
        "--no-write-lock-file".to_string(),
        "--builders".to_string(),
        String::new(),
        "--max-jobs".to_string(),
        "1".to_string(),
        "--extra-experimental-features".to_string(),
        "nix-command flakes".to_string(),
        "--expr".to_string(),
        expression.to_string(),
    ];
    let env: Vec<(String, String)> = std::env::vars().collect();
    run_process(&argv, repo, &env, timeout, "nix", MAX_STREAM_CHARS)
}

fn fixture_path(repo: &Path, name: &str) -> Result<String, String> {
    let path = repo.join(FIXTURE_DIR).join(name);
    if !path.is_file() {
        return Err(format!("missing fixture {}", path.display()));
    }
    Ok(path.to_string_lossy().to_string())
}

pub fn parse_control(stdout: &str) -> Result<Value, String> {
    let payload: Value = serde_json::from_str(stdout).map_err(|error| {
        let detail = excerpt(stdout, 2000);
        format!(
            "the control evaluator did not return JSON ({error}): {}",
            if detail.is_empty() {
                "no stdout".to_string()
            } else {
                detail
            }
        )
    })?;
    if !payload.is_object() {
        let detail = excerpt(stdout, 2000);
        return Err(format!(
            "the control projection must be a JSON object: {}",
            if detail.is_empty() {
                "no stdout".to_string()
            } else {
                detail
            }
        ));
    }
    Ok(payload)
}

pub fn validate_control(status: i32, stdout: &str, stderr: &str) -> Result<(), String> {
    reject_unrelated(stderr)?;
    if status != 0 {
        let detail = excerpt(stderr, 2000);
        return Err(format!(
            "the valid control failed with status {status}; the evaluator boundary is broken\nstderr:\n{}",
            if detail.is_empty() {
                "no stderr".to_string()
            } else {
                detail
            }
        ));
    }
    let projected = parse_control(stdout)?;
    let expected = control_projection();
    if projected != expected {
        return Err(format!(
            "the valid control projected {}, expected {}",
            py_repr_str(&serde_json::to_string(&projected).unwrap_or_default()),
            py_repr_str(&serde_json::to_string(&expected).unwrap_or_default())
        ));
    }
    Ok(())
}

pub fn validate_rejection(
    case_index: usize,
    status: i32,
    stdout: &str,
    stderr: &str,
) -> Result<Value, String> {
    let case = &CASES[case_index];
    if status == 0 {
        let detail = excerpt(stdout, 2000);
        return Err(format!(
            "the invalid fixture {} unexpectedly succeeded: {}",
            py_repr_str(case.fixture),
            if detail.is_empty() {
                "no stdout".to_string()
            } else {
                detail
            }
        ));
    }
    reject_unrelated(stderr)?;
    if !stderr.contains(case.diagnostic) {
        let detail = excerpt(stderr, 2000);
        return Err(format!(
            "the required diagnostic {} is absent for {}\nstderr:\n{}",
            py_repr_str(case.diagnostic),
            py_repr_str(case.fixture),
            if detail.is_empty() {
                "no stderr".to_string()
            } else {
                detail
            }
        ));
    }
    Ok(json!({
        "suite": SUITE,
        "case": case.case,
        "actual": {
            "status": status,
            "signal": Value::Null,
            "diagnostic": case.diagnostic,
        },
    }))
}

pub fn collect_observations(repo: &Path, nix_bin: &str, timeout: f64) -> Result<Value, String> {
    let control = fixture_path(repo, CONTROL_FIXTURE)?;
    let (status, stdout, stderr) = run_nix(
        nix_bin,
        &evaluation_expression(repo, &control, CONTROL_EXPRESSION),
        repo,
        timeout,
    )?;
    validate_control(status, &stdout, &stderr)?;

    let mut observations = Vec::with_capacity(CASES.len());
    for (index, case) in CASES.iter().enumerate() {
        let path = fixture_path(repo, case.fixture)?;
        let (status, stdout, stderr) = run_nix(
            nix_bin,
            &evaluation_expression(repo, &path, REJECTION_EXPRESSION),
            repo,
            timeout,
        )?;
        observations.push(validate_rejection(index, status, &stdout, &stderr)?);
    }
    Ok(Value::Array(observations))
}

struct Args {
    repo: PathBuf,
    nix_bin: String,
    timeout: f64,
    output: Option<String>,
}

fn flag_value<'a>(argv: &'a [String], index: &mut usize, name: &str) -> Result<&'a str, String> {
    let arg = argv[*index].as_str();
    if let Some(value) = arg.strip_prefix(&format!("{name}=")) {
        *index += 1;
        return Ok(value);
    }
    let value = argv
        .get(*index + 1)
        .ok_or_else(|| format!("argument {name}: expected one argument"))?;
    *index += 2;
    Ok(value)
}

fn parse_args(argv: &[String]) -> Result<Args, String> {
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let mut repo = cwd.clone();
    let mut nix_bin = std::env::var("NIXTEST_NIX_BIN").unwrap_or_else(|_| "nix".to_string());
    let mut timeout: Option<f64> = None;
    let mut output = None;
    let mut index = 0;
    while index < argv.len() {
        match argv[index].as_str() {
            "--repo" => repo = PathBuf::from(flag_value(argv, &mut index, "--repo")?),
            value if value.starts_with("--repo=") => {
                repo = PathBuf::from(flag_value(argv, &mut index, "--repo")?)
            }
            "--nix" => nix_bin = flag_value(argv, &mut index, "--nix")?.to_string(),
            value if value.starts_with("--nix=") => {
                nix_bin = flag_value(argv, &mut index, "--nix")?.to_string()
            }
            "--timeout" => {
                let raw = flag_value(argv, &mut index, "--timeout")?;
                timeout = Some(raw.parse::<f64>().map_err(|_| {
                    format!(
                        "argument --timeout: invalid float value: {}",
                        py_repr_str(raw)
                    )
                })?);
            }
            value if value.starts_with("--timeout=") => {
                let raw = flag_value(argv, &mut index, "--timeout")?;
                timeout = Some(raw.parse::<f64>().map_err(|_| {
                    format!(
                        "argument --timeout: invalid float value: {}",
                        py_repr_str(raw)
                    )
                })?);
            }
            "--output" => output = Some(flag_value(argv, &mut index, "--output")?.to_string()),
            value if value.starts_with("--output=") => {
                output = Some(flag_value(argv, &mut index, "--output")?.to_string())
            }
            other => return Err(format!("unrecognized arguments: {other}")),
        }
    }
    let repo = if repo.is_absolute() {
        repo
    } else {
        cwd.join(repo)
    };
    let timeout = match timeout {
        Some(value) => value,
        None => default_timeout(DEFAULT_TIMEOUT_SECONDS)?,
    };
    if timeout <= 0.0 {
        return Err("--timeout must be positive".to_string());
    }
    Ok(Args {
        repo,
        nix_bin,
        timeout,
        output,
    })
}

fn requested_output(argv: &[String]) -> Option<String> {
    let mut output = None;
    let mut index = 0;
    while index < argv.len() {
        let argument = &argv[index];
        if argument == "--output" {
            if index + 1 < argv.len() {
                output = Some(argv[index + 1].clone());
            }
        } else if let Some(value) = argument.strip_prefix("--output=") {
            output = Some(value.to_string());
        }
        index += 1;
    }
    output
}

pub fn main(argv: &[String]) -> i32 {
    let output = requested_output(argv);
    let args = match parse_args(argv) {
        Ok(args) => args,
        Err(error) => {
            remove_output(output.as_deref().map(Path::new));
            eprintln!("nixtest-eval-root-litellm-service: {error}");
            return 2;
        }
    };
    let result = (|| -> Result<(), String> {
        if !args.repo.join("flake.nix").is_file() {
            return Err(format!(
                "{} is not a nix-config checkout (missing flake.nix); run from the repository root",
                args.repo.display()
            ));
        }
        let observations = collect_observations(&args.repo, &args.nix_bin, args.timeout)?;
        write_observation_value(&observations, args.output.as_deref().map(Path::new))
    })();
    match result {
        Ok(()) => 0,
        Err(error) => {
            remove_output(args.output.as_deref().map(Path::new));
            eprintln!("nixtest-eval-root-litellm-service: {error}");
            1
        }
    }
}
