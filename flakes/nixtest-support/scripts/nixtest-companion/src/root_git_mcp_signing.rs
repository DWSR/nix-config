//! Root Git MCP signing companion: evaluate fixed diagnostic fixtures.

use crate::harness::{
    default_timeout, excerpt, matched_patterns, nix_string, py_repr_str, remove_output,
    run_process, write_observation_value, MAX_STREAM_CHARS,
};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const DEFAULT_TIMEOUT_SECONDS: f64 = 300.0;
const MAX_STREAM_CHARS_LOCAL: usize = 1024 * 1024;
const SUITE: &str = "root/git-mcp-signing";
const FIXTURE_DIR: &str = "tests/nixtest-migration/root/fixtures/git-mcp-signing";
const CASES_FILE: &str = "cases.json";
pub const LARGE_VALID_KEY_FIXTURE: &str = "ssh-sk-16k.pub";
const CONTROL_CASE: &str = "isolated-enabled";
const HOST_NAME: &str = "Brandons-MacBook-Pro";
const USER_NAME: &str = "brandonmcnama";
const SSH_SK_P256_POINT_OFFSET: usize = 54;
const SSH_SK_P256_POINT_LENGTH: usize = 65;
pub const MAX_SSH_PUBLIC_KEY_LINE_LENGTH: usize = 64 * 1024;
const EXPECTED_NEGATIVE_CASES: usize = 23;

const REQUIRED_DIAGNOSTICS: &[&str] = &[
    "identityLabel",
    "githubSigningKeyRegistered",
    "stateDir",
    "ctkPublicKeyHash",
    "sshPublicKey",
    "sshFingerprint",
    "signerPackage",
    "adminPackage",
];
const ENROLLMENT_FIELDS: &[&str] = &[
    "enable",
    "stateDir",
    "identityLabel",
    "ctkPublicKeyHash",
    "sshPublicKey",
    "sshFingerprint",
    "githubSigningKeyRegistered",
];
const SPEC_KINDS: &[&str] = &[
    "application",
    "invalid-point",
    "large-application",
    "nul-application",
    "trailing-wire",
    "truncate-base64",
    "unpadded-partial",
];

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

const CONTROL_PROJECTION: &str = r#"
builtins.toJSON {
  drvPath = builtins.unsafeDiscardStringContext fixture.config.system.build.toplevel.drvPath;
  signing = {
    enable = config.home.mcp.gitMcpSigning.enable;
    identityLabel = config.home.mcp.gitMcpSigning.identityLabel;
    ctkPublicKeyHash = config.home.mcp.gitMcpSigning.ctkPublicKeyHash;
    stateDir = config.home.mcp.gitMcpSigning.stateDir;
  };
}
"#;

const REJECTION_PROJECTION: &str =
    "\nbuiltins.unsafeDiscardStringContext fixture.config.system.build.toplevel.drvPath\n";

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

pub fn unrelated_patterns(stderr: &str) -> Vec<String> {
    matched_patterns(&unrelated_regexes(), stderr)
}

fn reject_unrelated(stderr: &str) -> Result<(), String> {
    let unrelated = unrelated_patterns(stderr);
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

fn fixture_path(repo: &Path) -> Result<PathBuf, String> {
    let path = repo.join(FIXTURE_DIR).join(CASES_FILE);
    if !path.is_file() {
        return Err(format!("missing fixture {}", path.display()));
    }
    Ok(path)
}

pub fn load_cases(repo: &Path) -> Result<Value, String> {
    let path = fixture_path(repo)?;
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("cannot read fixture {}: {error}", path.display()))?;
    let data: Value = serde_json::from_str(&text)
        .map_err(|error| format!("fixture {} is not valid JSON: {error}", path.display()))?;
    validate_fixture(&data)?;
    Ok(data)
}

fn string_field<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    value.get(field).and_then(Value::as_str)
}

fn nonempty_string_field<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    string_field(value, field).filter(|text| !text.is_empty())
}

pub fn validate_fixture(data: &Value) -> Result<(), String> {
    let object = data
        .as_object()
        .ok_or_else(|| "the signing fixture must be a JSON object".to_string())?;
    if object.get("schemaVersion").and_then(Value::as_i64) != Some(1) {
        return Err("the signing fixture schemaVersion must be 1".to_string());
    }
    let enrollment = object
        .get("fixtureEnrollment")
        .and_then(Value::as_object)
        .ok_or_else(|| "the signing fixture is missing fixtureEnrollment".to_string())?;
    for field in ENROLLMENT_FIELDS {
        if !enrollment.contains_key(*field) {
            return Err(format!("the signing fixture enrollment is missing {field}"));
        }
    }
    if enrollment.get("enable").and_then(Value::as_bool) != Some(true) {
        return Err("the signing fixture enrollment must be enabled".to_string());
    }
    let cases = object
        .get("cases")
        .and_then(Value::as_array)
        .filter(|cases| !cases.is_empty())
        .ok_or_else(|| "the signing fixture must declare a non-empty cases list".to_string())?;
    let mut names = HashSet::new();
    for case in cases {
        if !case.is_object() {
            return Err("every signing fixture case must be an object".to_string());
        }
        let name = nonempty_string_field(case, "fixture")
            .ok_or_else(|| "a signing fixture case is missing its fixture name".to_string())?;
        if !names.insert(name.to_string()) {
            return Err(format!("duplicate fixture case {}", py_repr_str(name)));
        }
    }
    let valid: Vec<&Value> = cases
        .iter()
        .filter(|case| case.get("valid").and_then(Value::as_bool) == Some(true))
        .collect();
    if valid.len() != 1 || valid[0].get("fixture").and_then(Value::as_str) != Some(CONTROL_CASE) {
        return Err(format!(
            "the signing fixture must declare exactly one valid {} control",
            py_repr_str(CONTROL_CASE)
        ));
    }
    let negatives = negative_cases(data);
    if negatives.len() != EXPECTED_NEGATIVE_CASES {
        return Err(format!(
            "the signing fixture must declare {EXPECTED_NEGATIVE_CASES} negative cases, found {}",
            negatives.len()
        ));
    }
    for case in negatives {
        for field in ["case", "baselineCase", "subcase"] {
            if nonempty_string_field(case, field).is_none() {
                return Err(format!(
                    "signing fixture case {} is missing {field}",
                    py_repr_str(case.get("fixture").and_then(Value::as_str).unwrap_or(""))
                ));
            }
        }
        let required = case
            .get("required")
            .and_then(Value::as_array)
            .filter(|items| !items.is_empty())
            .ok_or_else(|| {
                format!(
                    "signing fixture case {} must declare required diagnostics",
                    py_repr_str(case.get("fixture").and_then(Value::as_str).unwrap_or(""))
                )
            })?;
        for token in required {
            let token_string = token.as_str();
            if !token_string.is_some_and(|token| REQUIRED_DIAGNOSTICS.contains(&token)) {
                return Err(format!(
                    "signing fixture case {} names unknown diagnostic {}",
                    py_repr_str(case.get("fixture").and_then(Value::as_str).unwrap_or("")),
                    py_repr_str(token_string.unwrap_or("null"))
                ));
            }
        }
        if let Some(forbidden) = case.get("forbidden") {
            let valid_forbidden = forbidden.as_array().is_some_and(|items| {
                items
                    .iter()
                    .all(|item| item.as_str().is_some_and(|text| !text.is_empty()))
            });
            if !valid_forbidden {
                return Err(format!(
                    "signing fixture case {} has malformed forbidden diagnostics",
                    py_repr_str(case.get("fixture").and_then(Value::as_str).unwrap_or(""))
                ));
            }
        }
        if !case.get("mcpEnabled").is_some_and(Value::is_boolean) {
            return Err(format!(
                "signing fixture case {} must declare mcpEnabled",
                py_repr_str(case.get("fixture").and_then(Value::as_str).unwrap_or(""))
            ));
        }
        let overrides = case.get("overrides").cloned().unwrap_or_else(|| json!({}));
        let raw_packages = case
            .get("rawPackages")
            .cloned()
            .unwrap_or_else(|| json!({}));
        if !overrides.is_object() || !raw_packages.is_object() {
            return Err(format!(
                "signing fixture case {} has malformed overrides or rawPackages",
                py_repr_str(case.get("fixture").and_then(Value::as_str).unwrap_or(""))
            ));
        }
        if let Some(spec) = case.get("sshPublicKeySpec") {
            if !spec.is_object()
                || !spec
                    .get("kind")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| SPEC_KINDS.contains(&kind))
            {
                return Err(format!(
                    "signing fixture case {} has an unknown sshPublicKeySpec",
                    py_repr_str(case.get("fixture").and_then(Value::as_str).unwrap_or(""))
                ));
            }
        }
    }
    Ok(())
}

pub fn negative_cases(data: &Value) -> Vec<&Value> {
    data.get("cases")
        .and_then(Value::as_array)
        .map(|cases| {
            cases
                .iter()
                .filter(|case| case.get("valid").and_then(Value::as_bool) != Some(true))
                .collect()
        })
        .unwrap_or_default()
}

fn control_case(data: &Value) -> Result<&Value, String> {
    data.get("cases")
        .and_then(Value::as_array)
        .and_then(|cases| {
            cases
                .iter()
                .find(|case| case.get("valid").and_then(Value::as_bool) == Some(true))
        })
        .ok_or_else(|| "the signing fixture is missing its valid control".to_string())
}

pub fn split_public_key(enrollment: &Value) -> Result<(String, String, Vec<String>), String> {
    let key = enrollment
        .get("sshPublicKey")
        .and_then(Value::as_str)
        .ok_or_else(|| "the fixture SSH public key is not an OpenSSH key line".to_string())?;
    let parts: Vec<&str> = key.split(' ').collect();
    if parts.len() < 2 {
        return Err("the fixture SSH public key is not an OpenSSH key line".to_string());
    }
    Ok((
        parts[0].to_string(),
        parts[1].to_string(),
        parts[2..].iter().map(|part| part.to_string()).collect(),
    ))
}

pub fn encode_public_key(key_type: &str, blob: &[u8], comment: &[String]) -> String {
    let mut parts = vec![key_type.to_string(), base64_encode(blob)];
    parts.extend(comment.iter().cloned());
    parts.join(" ")
}

pub fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    fn value(byte: u8) -> Option<u8> {
        match byte {
            b'A'..=b'Z' => Some(byte - b'A'),
            b'a'..=b'z' => Some(byte - b'a' + 26),
            b'0'..=b'9' => Some(byte - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = text
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    let mut out = Vec::new();
    for chunk in bytes.chunks(4) {
        if chunk.len() < 2 {
            return Err("invalid base64 input".to_string());
        }
        let a = value(chunk[0]).ok_or_else(|| "invalid base64 input".to_string())?;
        let b = value(chunk[1]).ok_or_else(|| "invalid base64 input".to_string())?;
        out.push((a << 2) | (b >> 4));
        if chunk.len() > 2 && chunk[2] != b'=' {
            let c = value(chunk[2]).ok_or_else(|| "invalid base64 input".to_string())?;
            out.push(((b & 0x0f) << 4) | (c >> 2));
            if chunk.len() > 3 && chunk[3] != b'=' {
                let d = value(chunk[3]).ok_or_else(|| "invalid base64 input".to_string())?;
                out.push(((c & 0x03) << 6) | d);
            }
        }
    }
    Ok(out)
}

fn with_application(enrollment: &Value, application: &[u8]) -> Result<String, String> {
    let (key_type, encoded, comment) = split_public_key(enrollment)?;
    let mut blob = base64_decode(&encoded)?;
    let point_end = SSH_SK_P256_POINT_OFFSET + SSH_SK_P256_POINT_LENGTH;
    if blob.len() < point_end {
        return Err("the fixture SSH public key blob is too short".to_string());
    }
    blob.truncate(point_end);
    blob.extend_from_slice(&(application.len() as u32).to_be_bytes());
    blob.extend_from_slice(application);
    Ok(encode_public_key(&key_type, &blob, &comment))
}

pub fn build_ssh_public_key(spec: &Value, enrollment: &Value) -> Result<String, String> {
    let kind = spec
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| "unknown sshPublicKeySpec kind 'null'".to_string())?;
    let (key_type, encoded, comment) = split_public_key(enrollment)?;
    let blob = base64_decode(&encoded)?;
    match kind {
        "truncate-base64" => {
            let characters = spec
                .get("characters")
                .and_then(Value::as_i64)
                .ok_or_else(|| "truncate-base64 needs a positive character count".to_string())?;
            if characters <= 0 {
                return Err("truncate-base64 needs a positive character count".to_string());
            }
            let count = characters as usize;
            if count >= encoded.len() {
                return Err("truncate-base64 character count is too large".to_string());
            }
            let mut parts = vec![key_type, encoded[..encoded.len() - count].to_string()];
            parts.extend(comment);
            Ok(parts.join(" "))
        }
        "trailing-wire" => {
            let mut trailing = blob;
            trailing.extend_from_slice(&[0, 0, 0, 0]);
            Ok(encode_public_key(&key_type, &trailing, &comment))
        }
        "invalid-point" => {
            let point_end = SSH_SK_P256_POINT_OFFSET + SSH_SK_P256_POINT_LENGTH;
            if blob.len() < point_end {
                return Err("the fixture SSH public key blob is too short".to_string());
            }
            let mut modified = blob;
            for byte in &mut modified[(SSH_SK_P256_POINT_OFFSET + 1)..point_end] {
                *byte = 0;
            }
            Ok(encode_public_key(&key_type, &modified, &comment))
        }
        "nul-application" => with_application(enrollment, b"ssh:\x00fixture"),
        "application" | "large-application" => {
            let size = spec
                .get("bytes")
                .and_then(Value::as_i64)
                .ok_or_else(|| format!("{kind} needs a byte count of at least 4"))?;
            if size < 4 {
                return Err(format!("{kind} needs a byte count of at least 4"));
            }
            let mut application = b"ssh:".to_vec();
            application.extend(std::iter::repeat(b'a').take((size - 4) as usize));
            with_application(enrollment, &application)
        }
        "unpadded-partial" => {
            let unpadded = if encoded.ends_with("==") {
                encoded[..encoded.len() - 2].to_string()
            } else {
                encoded.trim_end_matches('=').to_string()
            };
            let mut parts = vec![key_type, unpadded];
            parts.extend(comment);
            Ok(parts.join(" "))
        }
        other => Err(format!(
            "unknown sshPublicKeySpec kind {}",
            py_repr_str(other)
        )),
    }
}

pub fn case_ssh_public_key(case: &Value, enrollment: &Value) -> Result<String, String> {
    if let Some(spec) = case.get("sshPublicKeySpec") {
        if !spec.is_null() {
            return build_ssh_public_key(spec, enrollment);
        }
    }
    if let Some(overrides) = case.get("overrides").and_then(Value::as_object) {
        if let Some(value) = overrides.get("sshPublicKey") {
            return value
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| "sshPublicKey override must be a string".to_string());
        }
    }
    enrollment
        .get("sshPublicKey")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "fixture enrollment is missing sshPublicKey".to_string())
}

fn evaluation_expression(
    repo: &Path,
    fixture_name: &str,
    ssh_public_key: &str,
    projection: &str,
) -> String {
    let declaration = repo.join(FIXTURE_DIR).join("declaration.nix");
    format!(
        r#"
let
  repo = {};
  flake = builtins.getFlake repo;
  host = flake.darwinConfigurations.{};
  fixture = host.extendModules {{
    modules = [
      (import (/. + {}) {{
        case = {};
        sshPublicKey = {};
      }})
    ];
  }};
  config = fixture.config.home-manager.users.{};
in
{}
"#,
        nix_string(&repo.to_string_lossy()),
        nix_string(HOST_NAME),
        nix_string(&declaration.to_string_lossy()),
        nix_string(fixture_name),
        nix_string(ssh_public_key),
        nix_string(USER_NAME),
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
        "--raw".to_string(),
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
    run_process(
        &argv,
        repo,
        &env,
        timeout,
        "nix",
        MAX_STREAM_CHARS_LOCAL.min(MAX_STREAM_CHARS * 16),
    )
}

pub fn parse_json_object(stdout: &str, label: &str) -> Result<Value, String> {
    let payload: Value = serde_json::from_str(stdout).map_err(|error| {
        let detail = excerpt(stdout, 2000);
        format!(
            "the {label} evaluator did not return JSON ({error}): {}",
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
            "the {label} projection must be a JSON object: {}",
            if detail.is_empty() {
                "no stdout".to_string()
            } else {
                detail
            }
        ));
    }
    Ok(payload)
}

fn expected_control_signing(enrollment: &Value) -> Value {
    json!({
        "enable": true,
        "identityLabel": enrollment.get("identityLabel").cloned().unwrap_or(Value::Null),
        "ctkPublicKeyHash": enrollment.get("ctkPublicKeyHash").cloned().unwrap_or(Value::Null),
        "stateDir": enrollment.get("stateDir").cloned().unwrap_or(Value::Null),
    })
}

pub fn validate_control(
    status: i32,
    stdout: &str,
    stderr: &str,
    enrollment: &Value,
) -> Result<(), String> {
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
    let payload = parse_json_object(stdout, "valid control")?;
    let drv_path = payload.get("drvPath").and_then(Value::as_str);
    if !drv_path.is_some_and(|path| path.starts_with("/nix/store/") && path.ends_with(".drv")) {
        return Err(format!(
            "the valid control did not project a host toplevel drvPath: {}",
            py_repr_str(
                &serde_json::to_string(&payload.get("drvPath").cloned().unwrap_or(Value::Null))
                    .unwrap_or_default()
            )
        ));
    }
    let expected = expected_control_signing(enrollment);
    let signing = payload.get("signing").cloned().unwrap_or(Value::Null);
    if signing != expected {
        return Err(format!(
            "the valid control signing projection was {}, expected {}",
            py_repr_str(&serde_json::to_string(&signing).unwrap_or_default()),
            py_repr_str(&serde_json::to_string(&expected).unwrap_or_default())
        ));
    }
    Ok(())
}

pub fn missing_diagnostics(case: &Value, stderr: &str) -> Vec<String> {
    case.get("required")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .filter(|token| !stderr.contains(token))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

pub fn forbidden_diagnostics(case: &Value, stderr: &str) -> Vec<String> {
    case.get("forbidden")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .filter(|token| {
                    Regex::new(&format!("(?i){token}")).is_ok_and(|regex| regex.is_match(stderr))
                })
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

pub fn validate_rejection(
    case: &Value,
    status: i32,
    stdout: &str,
    stderr: &str,
) -> Result<Value, String> {
    if status == 0 {
        let detail = excerpt(stdout, 2000);
        let fixture_name = case.get("fixture").and_then(Value::as_str).unwrap_or("");
        return Err(format!(
            "the invalid fixture {} unexpectedly succeeded: {}",
            py_repr_str(fixture_name),
            if detail.is_empty() {
                "no stdout".to_string()
            } else {
                detail
            }
        ));
    }
    reject_unrelated(stderr)?;
    let missing = missing_diagnostics(case, stderr);
    if !missing.is_empty() {
        let detail = excerpt(stderr, 2000);
        let fixture_name = case.get("fixture").and_then(Value::as_str).unwrap_or("");
        return Err(format!(
            "the required diagnostic(s) {} are absent for {}\nstderr:\n{}",
            missing.join(", "),
            py_repr_str(fixture_name),
            if detail.is_empty() {
                "no stderr".to_string()
            } else {
                detail
            }
        ));
    }
    let forbidden = forbidden_diagnostics(case, stderr);
    if !forbidden.is_empty() {
        let detail = excerpt(stderr, 2000);
        let fixture_name = case.get("fixture").and_then(Value::as_str).unwrap_or("");
        return Err(format!(
            "the forbidden diagnostic(s) {} are present for {}\nstderr:\n{}",
            forbidden.join(", "),
            py_repr_str(fixture_name),
            if detail.is_empty() {
                "no stderr".to_string()
            } else {
                detail
            }
        ));
    }
    let required: Vec<Value> = case
        .get("required")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let forbidden_values: Vec<Value> = case
        .get("forbidden")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(json!({
        "suite": SUITE,
        "case": case.get("case").cloned().unwrap_or(Value::Null),
        "actual": {
            "status": status,
            "signal": Value::Null,
            "diagnostic": required.first().cloned().unwrap_or(Value::Null),
            "required": required,
            "forbidden": forbidden_values,
        },
    }))
}

pub fn collect_observations(repo: &Path, nix_bin: &str, timeout: f64) -> Result<Value, String> {
    let data = load_cases(repo)?;
    let enrollment = data
        .get("fixtureEnrollment")
        .ok_or_else(|| "the signing fixture is missing fixtureEnrollment".to_string())?;
    let control = control_case(&data)?;
    let control_name = control
        .get("fixture")
        .and_then(Value::as_str)
        .ok_or_else(|| "the signing fixture case is missing its fixture name".to_string())?;
    let status_stdout_stderr = run_nix(
        nix_bin,
        &evaluation_expression(
            repo,
            control_name,
            &case_ssh_public_key(control, enrollment)?,
            CONTROL_PROJECTION,
        ),
        repo,
        timeout,
    )?;
    validate_control(
        status_stdout_stderr.0,
        &status_stdout_stderr.1,
        &status_stdout_stderr.2,
        enrollment,
    )?;

    let mut observations = Vec::new();
    for case in negative_cases(&data) {
        let fixture_name = case
            .get("fixture")
            .and_then(Value::as_str)
            .ok_or_else(|| "a signing fixture case is missing its fixture name".to_string())?;
        let (status, stdout, stderr) = run_nix(
            nix_bin,
            &evaluation_expression(
                repo,
                fixture_name,
                &case_ssh_public_key(case, enrollment)?,
                REJECTION_PROJECTION,
            ),
            repo,
            timeout,
        )?;
        observations.push(validate_rejection(case, status, &stdout, &stderr)?);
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
            eprintln!("nixtest-eval-root-git-mcp-signing: {error}");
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
            eprintln!("nixtest-eval-root-git-mcp-signing: {error}");
            1
        }
    }
}
