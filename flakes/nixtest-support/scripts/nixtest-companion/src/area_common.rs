//! Shared CLI and process helpers for owner-scoped area companion apps.

use crate::harness::{default_offline, default_timeout, py_repr_str};
use regex::Regex;
use std::path::PathBuf;

pub const AREA_UNRELATED_PATTERNS: &[&str] = &[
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
    r"error: getting status of",
    r"error: cannot (?:access|stat)",
];

pub fn matched_unrelated(patterns: &[&str], stderr: &str) -> Vec<String> {
    patterns
        .iter()
        .filter(|pattern| {
            Regex::new(&format!("(?i){pattern}")).is_ok_and(|regex| regex.is_match(stderr))
        })
        .map(|pattern| (*pattern).to_string())
        .collect()
}

pub struct ParseOptions {
    pub default_timeout: f64,
    pub default_nix: &'static str,
    pub nix_env: &'static str,
    pub support_offline: bool,
}

pub struct ParsedArgs {
    pub area_root: Option<String>,
    pub nixpkgs_path: Option<String>,
    pub home_manager_path: Option<String>,
    pub system: Option<String>,
    pub nix_bin: String,
    pub timeout: f64,
    pub output: Option<String>,
    pub offline: bool,
}

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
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

pub fn parse_args(argv: &[String], options: ParseOptions) -> Result<ParsedArgs, String> {
    let mut area_root = env_nonempty("NIXTEST_AREA_ROOT");
    let mut nixpkgs_path = env_nonempty("NIXTEST_NIXPKGS_PATH");
    let mut home_manager_path = env_nonempty("NIXTEST_HOME_MANAGER_PATH");
    let mut system = env_nonempty("NIXTEST_SYSTEM");
    let mut nix_bin =
        env_nonempty(options.nix_env).unwrap_or_else(|| options.default_nix.to_string());
    let mut timeout: Option<f64> = None;
    let mut output = None;
    let mut offline = options.support_offline && default_offline();

    let mut index = 0;
    while index < argv.len() {
        match argv[index].as_str() {
            "--area-root" => {
                area_root = Some(flag_value(argv, &mut index, "--area-root")?.to_string())
            }
            value if value.starts_with("--area-root=") => {
                area_root = Some(flag_value(argv, &mut index, "--area-root")?.to_string())
            }
            "--nixpkgs-path" => {
                nixpkgs_path = Some(flag_value(argv, &mut index, "--nixpkgs-path")?.to_string())
            }
            value if value.starts_with("--nixpkgs-path=") => {
                nixpkgs_path = Some(flag_value(argv, &mut index, "--nixpkgs-path")?.to_string())
            }
            "--home-manager-path" => {
                home_manager_path =
                    Some(flag_value(argv, &mut index, "--home-manager-path")?.to_string())
            }
            value if value.starts_with("--home-manager-path=") => {
                home_manager_path =
                    Some(flag_value(argv, &mut index, "--home-manager-path")?.to_string())
            }
            "--system" => system = Some(flag_value(argv, &mut index, "--system")?.to_string()),
            value if value.starts_with("--system=") => {
                system = Some(flag_value(argv, &mut index, "--system")?.to_string())
            }
            "--nix-bin" => nix_bin = flag_value(argv, &mut index, "--nix-bin")?.to_string(),
            value if value.starts_with("--nix-bin=") => {
                nix_bin = flag_value(argv, &mut index, "--nix-bin")?.to_string()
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
            "--offline" if options.support_offline => {
                offline = true;
                index += 1;
            }
            other => return Err(format!("unrecognized arguments: {other}")),
        }
    }
    let timeout = match timeout {
        Some(value) => value,
        None => default_timeout(options.default_timeout)?,
    };
    if timeout <= 0.0 {
        return Err("--timeout must be positive".to_string());
    }
    Ok(ParsedArgs {
        area_root,
        nixpkgs_path,
        home_manager_path,
        system,
        nix_bin,
        timeout,
        output,
        offline,
    })
}

pub fn required(value: Option<String>, flag: &str, env: &str) -> Result<String, String> {
    value.ok_or_else(|| {
        format!("{flag} is required (or set its NIXTEST_{env} environment variable)")
    })
}

pub fn absolute(path: &str) -> PathBuf {
    let path = PathBuf::from(path);
    if path.is_absolute() {
        path
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(&path))
            .unwrap_or(path)
    }
}
