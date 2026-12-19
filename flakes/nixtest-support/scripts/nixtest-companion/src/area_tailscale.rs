//! Home Base Tailscale Serve companion fixtures.

use crate::area_common::{
    absolute, matched_unrelated, parse_args, required, ParseOptions, AREA_UNRELATED_PATTERNS,
};
use crate::harness::{
    evaluation_environment, excerpt, nix_string, py_repr_str, remove_output, run_process,
    write_observation_value, TempDir, MAX_STREAM_CHARS,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const DEFAULT_TIMEOUT_SECONDS: f64 = 300.0;
const SUITE: &str = "home-base/tailscale-serve";
const FORBIDDEN_FRAGMENTS: &[&str] = &[
    "Applying Tailscale Serve entry:",
    "Missing Tailscale CLI path:",
    "Failed to apply Tailscale Serve entry:",
];
const VALID_FIXTURE: &str = "tailscale-serve-valid-control.nix";
const BASE_MODULE: &str = r#"{
  home.username = "tailscale-serve-test";
  home.homeDirectory = "/Users/tailscale-serve-test";
  home.stateVersion = "25.11";
}"#;

struct Case {
    fixture: &'static str,
    case: &'static str,
    required_groups: &'static [&'static [&'static str]],
}

const CASES: &[Case] = &[
    Case {
        fixture: "tailscale-serve-invalid-port.nix",
        case: "standalone Tailscale Serve module rejects unsupported exposure declarations (listener port below range)",
        required_groups: &[
            &["home.tailscaleServe.entries.badPort.listen.port"],
            &["TCP port from 1 through 65535"],
        ],
    },
    Case {
        fixture: "tailscale-serve-invalid-funnel-public.nix",
        case: "standalone Tailscale Serve module rejects unsupported exposure declarations (funnel/public exposure shape)",
        required_groups: &[
            &["home.tailscaleServe.entries.publicWeb.public"],
            &["does not exist"],
        ],
    },
    Case {
        fixture: "tailscale-serve-invalid-file-kind.nix",
        case: "standalone Tailscale Serve module rejects unsupported exposure declarations (file target kind)",
        required_groups: &[
            &[
                "home.tailscaleServe.entries.fileServer.target.kind",
                "home.tailscaleServe.entries.fileServer.target.path",
            ],
            &["`kind'", "not of type", "does not exist"],
        ],
    },
    Case {
        fixture: "tailscale-serve-invalid-directory-kind.nix",
        case: "standalone Tailscale Serve module rejects unsupported exposure declarations (directory target kind)",
        required_groups: &[
            &[
                "home.tailscaleServe.entries.dirServer.target.kind",
                "home.tailscaleServe.entries.dirServer.target.path",
            ],
            &["`kind'", "not of type", "does not exist"],
        ],
    },
    Case {
        fixture: "tailscale-serve-invalid-text-kind.nix",
        case: "standalone Tailscale Serve module rejects unsupported exposure declarations (static text target kind)",
        required_groups: &[
            &[
                "home.tailscaleServe.entries.textServer.target.kind",
                "home.tailscaleServe.entries.textServer.target.text",
            ],
            &["`kind'", "not of type", "does not exist"],
        ],
    },
    Case {
        fixture: "tailscale-serve-invalid-remote-url.nix",
        case: "standalone Tailscale Serve module rejects unsupported exposure declarations (non-local URL target)",
        required_groups: &[
            &["home.tailscaleServe.entries.remote.target.url"],
            &["local loopback proxy URL"],
        ],
    },
    Case {
        fixture: "tailscale-serve-invalid-listener-port-above.nix",
        case: "standalone Tailscale Serve module rejects unsupported exposure declarations (listener port above range)",
        required_groups: &[
            &["home.tailscaleServe.entries.badPort.listen.port"],
            &["TCP port from 1 through 65535"],
        ],
    },
    Case {
        fixture: "tailscale-serve-invalid-target-port-below.nix",
        case: "standalone Tailscale Serve module rejects unsupported exposure declarations (target port below range)",
        required_groups: &[
            &["home.tailscaleServe.entries.badTargetPort.target.port"],
            &["TCP port from 1 through 65535"],
        ],
    },
    Case {
        fixture: "tailscale-serve-invalid-target-port-above.nix",
        case: "standalone Tailscale Serve module rejects unsupported exposure declarations (target port above range)",
        required_groups: &[
            &["home.tailscaleServe.entries.badTargetPort.target.port"],
            &["TCP port from 1 through 65535"],
        ],
    },
    Case {
        fixture: "tailscale-serve-invalid-tcp-path.nix",
        case: "standalone Tailscale Serve module rejects unsupported exposure declarations (TCP listener path)",
        required_groups: &[
            &["home.tailscaleServe.entries.tcpPath.listen.path"],
            &["only supported for http and https listeners"],
        ],
    },
    Case {
        fixture: "tailscale-serve-invalid-tls-tcp-path.nix",
        case: "standalone Tailscale Serve module rejects unsupported exposure declarations (TLS-terminated TCP listener path)",
        required_groups: &[
            &["home.tailscaleServe.entries.tlsPath.listen.path"],
            &["only supported for http and https listeners"],
        ],
    },
    Case {
        fixture: "tailscale-serve-invalid-url-port-above.nix",
        case: "standalone Tailscale Serve module rejects unsupported exposure declarations (URL target port above range)",
        required_groups: &[
            &["home.tailscaleServe.entries.badUrlPort.target.url"],
            &["local loopback proxy URL"],
        ],
    },
];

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

fn fixture_path(area_root: &Path, name: &str) -> PathBuf {
    area_root
        .join("tests")
        .join("nixtest")
        .join("fixtures")
        .join(name)
}

fn control_entries() -> Value {
    json!({
        "web": {
            "listen": {"path": null, "port": 443, "protocol": "https"},
            "target": {"kind": "url", "port": null, "url": "http://localhost:3000"},
        }
    })
}

fn control_commands() -> Value {
    json!([{
        "name": "web",
        "argv": [
            "/opt/tailscale/bin/tailscale",
            "serve",
            "--bg",
            "--yes",
            "--https=443",
            "http://localhost:3000",
        ],
    }])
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
  pkgs = import {} {{ system = {}; }};
  hmLib = import {} {{
    lib = import {};
  }};
  hm = hmLib.homeManagerConfiguration {{
    inherit pkgs;
    modules = [
      {}
      {}
      (import {})
    ];
  }};
in
{{
  entries = hm.config.home.tailscaleServe.entries;
  renderedCommands = hm.config.home.tailscaleServe._renderedCommands;
}}
"#,
        nix_string(nixpkgs_path),
        nix_string(system),
        nix_string(&format!("{home_manager_path}/lib")),
        nix_string(&format!("{nixpkgs_path}/lib")),
        nix_string(
            &area_root
                .join("modules")
                .join("tailscale-serve.nix")
                .to_string_lossy()
        ),
        BASE_MODULE,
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
    if object.get("entries") != Some(&control_entries()) {
        return Err(format!(
            "control fixture rendered unexpected entries: {}",
            excerpt(
                &serde_json::to_string(object.get("entries").unwrap_or(&Value::Null))
                    .unwrap_or_default(),
                2000
            )
        ));
    }
    if object.get("renderedCommands") != Some(&control_commands()) {
        return Err(format!(
            "control fixture rendered unexpected commands: {}",
            excerpt(
                &serde_json::to_string(object.get("renderedCommands").unwrap_or(&Value::Null))
                    .unwrap_or_default(),
                2000
            )
        ));
    }
    Ok(())
}

pub fn validate_invalid(
    case: &str,
    stderr: &str,
    required_groups: &[&[&str]],
    forbidden_fragments: &[&str],
) -> Result<String, String> {
    let missing: Vec<String> = required_groups
        .iter()
        .filter(|group| !group.iter().any(|fragment| stderr.contains(fragment)))
        .map(|group| group.join(" or "))
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "case {} is missing required diagnostic fragment(s): {}",
            py_repr_str(case),
            missing.join(", ")
        ));
    }
    let found_forbidden: Vec<&str> = forbidden_fragments
        .iter()
        .copied()
        .filter(|fragment| stderr.contains(fragment))
        .collect();
    if !found_forbidden.is_empty() {
        return Err(format!(
            "case {} has a forbidden activation diagnostic: {}",
            py_repr_str(case),
            found_forbidden.join(", ")
        ));
    }
    let unrelated = matched_unrelated(AREA_UNRELATED_PATTERNS, stderr);
    if !unrelated.is_empty() {
        return Err(format!(
            "case {} has an unrelated evaluator failure: {}",
            py_repr_str(case),
            unrelated.join(", ")
        ));
    }
    let fragments = required_groups.get(1).copied().unwrap_or(&[]);
    let diagnostic = stderr
        .lines()
        .find(|line| fragments.iter().any(|fragment| line.contains(fragment)))
        .unwrap_or("");
    if diagnostic.is_empty() {
        return Err(format!(
            "case {} is missing required diagnostic line with {}",
            py_repr_str(case),
            fragments.join(" or ")
        ));
    }
    Ok(diagnostic.to_string())
}

pub fn collect_observations(args: &Args) -> Result<Value, String> {
    for case in CASES {
        let path = fixture_path(&args.area_root, case.fixture);
        if !path.is_file() {
            return Err(format!("missing locked fixture {}", path.display()));
        }
    }
    let mut observations = Vec::new();
    let work = TempDir::new("nixtest-eval-tailscale-serve")?;
    let env = evaluation_environment(&work.path)?;
    evaluate_control(
        args,
        &env,
        &work.path,
        &fixture_path(&args.area_root, VALID_FIXTURE),
    )?;
    for case in CASES {
        let fixture = fixture_path(&args.area_root, case.fixture);
        let (status, stdout, stderr) = run_nix(
            &args.nix_bin,
            &build_expression(
                &args.area_root,
                &args.nixpkgs_path,
                &args.home_manager_path,
                &args.system,
                &fixture,
            ),
            &env,
            &work.path,
            args.timeout,
            args.offline,
        )?;
        if status == 0 {
            return Err(format!(
                "invalid fixture {} evaluated successfully; expected its diagnostic",
                case.fixture
            ));
        }
        let diagnostic = validate_invalid(
            case.case,
            &stderr,
            case.required_groups,
            FORBIDDEN_FRAGMENTS,
        )?;
        observations.push(json!({
            "suite": SUITE,
            "case": case.case,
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
            eprintln!("nixtest-eval-tailscale-serve: {error}");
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
            eprintln!("nixtest-eval-tailscale-serve: {error}");
            1
        }
    }
}
