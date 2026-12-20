use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread::sleep;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const BUILDER_HOST: &str = "linux-builder.tuxedo-musical.ts.net";
const LINUX_SYSTEM: &str = "aarch64-linux";
const DARWIN_ENDPOINT: &str = "ssh-ng://nix-builder@mac-builder.tuxedo-musical.ts.net";
const DARWIN_SYSTEM: &str = "aarch64-darwin";
const LINUX_CLIENT_KEY: &str = "/run/secrets/linux-builder-client-key";
const MACHINES_FILE: &str = "/run/fabro-darwin-builders/machines";
const DEFAULT_RESULTS: &str =
    ".kiro/specs/create-a-linux-nix-remote-builder-instance/live-validation-7.md";

const USAGE: &str = "Usage: linux-builder-live-validate [OPTIONS]

Task 7 live acceptance for the Linux Nix remote builder. Run on the personal
Mac after the design's \"## Operator Provisioning\" steps and both client
switches are complete.

Live mode (default; requires --confirm-live-state-changes and a TTY):
  --confirm-live-state-changes   Acknowledge that the no-fallback check stops
                                 and restarts the linux-builder Lima instance
  --repo PATH                    Repository checkout (default: current directory)
  --pin PATH                     Public host-key pin
                                 (default: certificates/linux-builder/ssh_host_ed25519_key.pub)
  --results PATH                 Evidence file
                                 (default: .kiro/specs/create-a-linux-nix-remote-builder-instance/live-validation-7.md)

Offline modes (no Lima, tailnet, or secret access):
  --check-machine-record FILE    Validate the rendered Darwin and Linux records
  --profile fabro|personal       Machine-record Darwin profile (default: fabro;
                                 use personal for the Mac's generated file)
  --check-host-key-pin FILE      Validate a single-line ssh-ed25519 pin
  --classify-unsupported-platform CLIENT_SYSTEM
                                 Read a build diagnostic on stdin; exit 0 only
                                 for a platform-mismatch rejection
  --classify-no-fallback BUILDER_HOST
                                 Read a build diagnostic on stdin; exit 0 only
                                 for a builder transport failure with local
                                 builds disabled
  --help                         Show this help

Live checks recorded: tailnet registration and tag, pinned host identity,
Fabro Linux build, personal Linux build, Darwin dispatch preservation,
unsupported platform rejection, and the no-fallback outage/recovery check.
The harness never reads a private key or a secret value.";

fn usage_stdout() {
    println!("{USAGE}");
}

fn usage_stderr() {
    eprintln!("{USAGE}");
}

fn error_exit(message: &str) -> i32 {
    eprintln!("ERROR: {message}");
    1
}

fn usage_error_exit(message: &str) -> i32 {
    eprintln!("ERROR: {message}");
    usage_stderr();
    2
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path)
        .map(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

fn command_exists(name: &str) -> bool {
    if name.contains('/') {
        return is_executable(Path::new(name));
    }
    env::var_os("PATH")
        .map(|path| env::split_paths(&path).any(|dir| is_executable(&dir.join(name))))
        .unwrap_or(false)
}

fn decode_base64(value: &str) -> Option<Vec<u8>> {
    let bytes = value.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let mut padded = value.to_string();
    let padding = padded
        .chars()
        .rev()
        .take_while(|character| *character == '=')
        .count();
    if padding > 2 {
        return None;
    }
    while padded.len() % 4 != 0 {
        padded.push('=');
    }
    if padded.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::new();
    let mut index = 0;
    let chars: Vec<u8> = padded.bytes().collect();
    while index < chars.len() {
        let mut values = [0u8; 4];
        let mut pad = 0;
        for slot in 0..4 {
            let byte = chars[index + slot];
            if byte == b'=' {
                pad += 1;
                values[slot] = 0;
            } else {
                if pad > 0 {
                    return None;
                }
                values[slot] = match byte {
                    b'A'..=b'Z' => byte - b'A',
                    b'a'..=b'z' => byte - b'a' + 26,
                    b'0'..=b'9' => byte - b'0' + 52,
                    b'+' => 62,
                    b'/' => 63,
                    _ => return None,
                };
            }
        }
        if pad > 2 {
            return None;
        }
        out.push((values[0] << 2) | (values[1] >> 4));
        if pad < 2 {
            out.push((values[1] << 4) | (values[2] >> 2));
        }
        if pad < 1 {
            out.push((values[2] << 6) | values[3]);
        }
        index += 4;
    }
    Some(out)
}

fn sha256_hex(bytes: &[u8]) -> Result<String, String> {
    let mut child = Command::new("sha256sum")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("failed to run sha256sum: {error}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(bytes)
            .map_err(|error| format!("failed to write sha256sum input: {error}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|error| format!("failed to run sha256sum: {error}"))?;
    if !output.status.success() {
        return Err("sha256sum failed".to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string())
}

fn validate_ed25519_base64(value: &str, label: &str) -> Result<(), String> {
    if value.is_empty()
        || !value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '+' | '/' | '=')
        })
        || value
            .chars()
            .rev()
            .take_while(|character| *character == '=')
            .count()
            > 2
    {
        return Err(format!("{label} is not base64: {value}"));
    }
    let decoded = decode_base64(value).ok_or_else(|| format!("{label} is not decodable base64"))?;
    const PREFIX: [u8; 19] = [
        0, 0, 0, 0x0b, b's', b's', b'h', b'-', b'e', b'd', b'2', b'5', b'5', b'1', b'9', 0, 0, 0,
        0x20,
    ];
    if decoded.len() != 51 || decoded[..19] != PREFIX {
        return Err(format!("{label} is not a valid Ed25519 public key blob"));
    }
    Ok(())
}

fn nonempty_lines(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .collect()
}

fn pin_fields(pin_path: &Path) -> Result<(String, String), String> {
    let metadata = fs::metadata(pin_path).map_err(|_| {
        format!(
            "host-key pin is missing, unreadable, or empty: {}",
            pin_path.display()
        )
    })?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(format!(
            "host-key pin is missing, unreadable, or empty: {}",
            pin_path.display()
        ));
    }
    let text = fs::read_to_string(pin_path).map_err(|_| {
        format!(
            "host-key pin is missing, unreadable, or empty: {}",
            pin_path.display()
        )
    })?;
    let lines = nonempty_lines(&text);
    if lines.len() != 1 {
        return Err(format!(
            "host-key pin must contain exactly one non-empty line: {}",
            pin_path.display()
        ));
    }
    let fields: Vec<&str> = lines[0].split_whitespace().collect();
    let key_type = fields.first().copied().unwrap_or("").to_string();
    let key_data = fields.get(1).copied().unwrap_or("").to_string();
    if key_type != "ssh-ed25519" {
        return Err(format!(
            "host-key pin must be an ssh-ed25519 public key: {}",
            pin_path.display()
        ));
    }
    validate_ed25519_base64(&key_data, "host-key pin")?;
    Ok((key_type, key_data))
}

fn pin_fingerprint(key_data: &str) -> Result<String, String> {
    let decoded = decode_base64(key_data)
        .ok_or_else(|| "host-key pin is not decodable base64".to_string())?;
    sha256_hex(&decoded)
}

fn validate_pin(pin_path: &Path, print: bool) -> Result<(), String> {
    let (key_type, key_data) = pin_fields(pin_path)?;
    let fingerprint = pin_fingerprint(&key_data)?;
    if print {
        println!("host-key pin: {key_type} SHA256:{fingerprint}");
    }
    Ok(())
}

fn validate_host_key_field(value: &str, label: &str) -> Result<(), String> {
    if value.is_empty()
        || !value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '+' | '/' | '=')
        })
        || value
            .chars()
            .rev()
            .take_while(|character| *character == '=')
            .count()
            > 2
    {
        return Err(format!("{label} is not base64: {value}"));
    }
    let decoded = decode_base64(value).ok_or_else(|| format!("{label} is not decodable base64"))?;
    let text = String::from_utf8_lossy(&decoded);
    let first_line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("");
    let fields: Vec<&str> = first_line.split_whitespace().collect();
    let key_type = fields.first().copied().unwrap_or("");
    let key_data = fields.get(1).copied().unwrap_or("");
    if key_type != "ssh-ed25519" {
        return Err(format!(
            "{label} does not decode to an ssh-ed25519 public key"
        ));
    }
    validate_ed25519_base64(key_data, &format!("{label} key data"))
}

fn validate_machines_text(text: &str, profile: &str) -> Result<String, String> {
    let (expected_darwin_key, expected_darwin_jobs, expected_darwin_speed) = match profile {
        "fabro" => ("/run/secrets/build-client-key", "4", "2"),
        "personal" => ("/run/secrets/mac-builder-ssh-private-key", "8", "1"),
        other => return Err(format!("unknown machine-record profile: {other}")),
    };
    let lines = nonempty_lines(text);
    if lines.len() != 2 {
        return Err(format!(
            "machines file must contain exactly two non-empty records (Darwin then Linux); found {}",
            lines.len()
        ));
    }
    let darwin_fields: Vec<&str> = lines[0].split_whitespace().collect();
    let linux_fields: Vec<&str> = lines[1].split_whitespace().collect();
    if darwin_fields.len() != 8 {
        return Err(format!(
            "Darwin machine record must have eight fields: {}",
            lines[0]
        ));
    }
    if linux_fields.len() != 8 {
        return Err(format!(
            "Linux machine record must have eight fields: {}",
            lines[1]
        ));
    }
    if darwin_fields[0] != DARWIN_ENDPOINT || darwin_fields[1] != DARWIN_SYSTEM {
        return Err(format!(
            "the Darwin machine record changed its endpoint or system: {}",
            lines[0]
        ));
    }
    if darwin_fields[2] != expected_darwin_key
        || darwin_fields[3] != expected_darwin_jobs
        || darwin_fields[4] != expected_darwin_speed
        || darwin_fields[5] != "-"
        || darwin_fields[6] != "-"
    {
        return Err(format!(
            "the {profile} Darwin machine record changed its client key, job count, or speed factor: {}",
            lines[0]
        ));
    }
    if linux_fields[0] != format!("ssh-ng://builder@{BUILDER_HOST}") {
        return Err(format!(
            "the Linux machine record must target ssh-ng://builder@{BUILDER_HOST}: {}",
            lines[1]
        ));
    }
    if linux_fields[1] != LINUX_SYSTEM {
        return Err(format!(
            "the Linux machine record must advertise only {LINUX_SYSTEM}: {}",
            lines[1]
        ));
    }
    if linux_fields[2] != LINUX_CLIENT_KEY {
        return Err(format!(
            "the Linux machine record must use the runtime client-key path {LINUX_CLIENT_KEY}: {}",
            lines[1]
        ));
    }
    if linux_fields[3] != "4"
        || linux_fields[4] != "1"
        || linux_fields[5] != "-"
        || linux_fields[6] != "-"
    {
        return Err(format!(
            "the Linux machine record must use max-jobs 4 and speed factor 1: {}",
            lines[1]
        ));
    }
    validate_host_key_field(linux_fields[7], "Linux machine-record host key")?;
    validate_host_key_field(darwin_fields[7], "Darwin machine-record host key")?;
    Ok(format!(
        "machine records ({profile} profile): Darwin {DARWIN_ENDPOINT} {DARWIN_SYSTEM}; Linux ssh-ng://builder@{BUILDER_HOST} {LINUX_SYSTEM} max-jobs={} speed-factor={}",
        linux_fields[3], linux_fields[4]
    ))
}

fn validate_machines_file(file: &Path, profile: &str) -> Result<String, String> {
    let metadata = fs::metadata(file)
        .map_err(|_| format!("machines file is missing or unreadable: {}", file.display()))?;
    if !metadata.is_file() {
        return Err(format!(
            "machines file is missing or unreadable: {}",
            file.display()
        ));
    }
    let text = fs::read_to_string(file)
        .map_err(|_| format!("machines file is missing or unreadable: {}", file.display()))?;
    validate_machines_text(&text, profile)
}

fn classify_unsupported_platform(
    expected_client_system: &str,
    diagnostic: &str,
) -> Result<(), String> {
    let lowered = diagnostic.to_lowercase();
    if !lowered.contains("x86_64-linux") {
        return Err("diagnostic does not name the rejected x86_64-linux platform".to_string());
    }
    if !lowered.contains(expected_client_system) {
        return Err(format!(
            "diagnostic does not name the client system {expected_client_system}"
        ));
    }
    if ![
        "platform mismatch",
        "required system",
        "required to build",
        "i am a",
        "current system",
    ]
    .iter()
    .any(|needle| lowered.contains(needle))
    {
        return Err("diagnostic is not a platform-mismatch rejection".to_string());
    }
    println!("unsupported-platform rejection: x86_64-linux rejected on {expected_client_system}");
    Ok(())
}

fn classify_no_fallback(expected_builder_host: &str, diagnostic: &str) -> Result<(), String> {
    let lowered = diagnostic.to_lowercase();
    if !lowered.contains(&expected_builder_host.to_lowercase())
        && !lowered.contains("linux-builder")
    {
        return Err(format!(
            "diagnostic does not name the Linux builder endpoint {expected_builder_host}"
        ));
    }
    if ![
        "failed to start ssh connection",
        "cannot build on",
        "connection refused",
        "could not resolve hostname",
        "connection timed out",
        "remote build",
        "failed to find a machine for remote build",
    ]
    .iter()
    .any(|needle| lowered.contains(needle))
    {
        return Err("diagnostic is not a builder transport or remote-build failure".to_string());
    }
    if !lowered.contains("max-jobs = 0") && !lowered.contains("local builds are disabled") {
        return Err("diagnostic does not prove local builds were disabled".to_string());
    }
    println!("no-local-fallback rejection: {expected_builder_host} was unavailable and local builds stayed disabled");
    Ok(())
}

fn store_path_match(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("/nix/store/") else {
        return false;
    };
    let mut chars = rest.chars();
    let mut hash = 0;
    while let Some(character) = chars.next() {
        if hash == 32 {
            if character != '-' {
                return false;
            }
            let name: String = chars.collect();
            return !name.is_empty()
                && name.chars().all(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '_' | '?' | '=' | '-')
                });
        }
        if !(character.is_ascii_digit() || character.is_ascii_lowercase()) {
            return false;
        }
        hash += 1;
    }
    false
}

fn assert_store_path(output: &str, label: &str) -> Result<(), String> {
    if store_path_match(output.trim()) {
        Ok(())
    } else {
        Err(format!(
            "{label} did not return exactly one Nix store path: {output}"
        ))
    }
}

fn assert_no_output_path(stdout: &str, label: &str) -> Result<(), String> {
    for line in stdout.lines() {
        if store_path_match(line) && !line.ends_with(".drv") {
            return Err(format!(
                "{label} printed an output path instead of failing without a local build"
            ));
        }
    }
    Ok(())
}

struct LiveConfig {
    builder_name: String,
    fabro_guest: String,
    lima_vmctl: String,
    lima_home: String,
    pin: PathBuf,
    results: PathBuf,
    builder_stopped: bool,
}

fn lima_home_default() -> String {
    let home = env::var("HOME").unwrap_or_default();
    format!("{home}/.local/state/lima")
}

fn lima_sudo(config: &LiveConfig, instance: &str, args: &[String]) -> Result<Output, String> {
    let mut command = Command::new(&config.lima_vmctl);
    command
        .env("LIMA_HOME", &config.lima_home)
        .arg("shell")
        .arg(instance)
        .arg("sudo")
        .arg("-n")
        .args(args);
    command
        .output()
        .map_err(|error| format!("failed to run {}: {error}", config.lima_vmctl))
}

fn lima_sudo_timeout(
    config: &LiveConfig,
    seconds: &str,
    instance: &str,
    args: &[String],
) -> Result<Output, String> {
    let mut command = Command::new("timeout");
    command
        .arg(seconds)
        .arg("env")
        .arg(format!("LIMA_HOME={}", config.lima_home))
        .arg(&config.lima_vmctl)
        .arg("shell")
        .arg(instance)
        .arg("sudo")
        .arg("-n")
        .args(args);
    command
        .output()
        .map_err(|error| format!("failed to run timeout: {error}"))
}

fn append_evidence(config: &LiveConfig, line: &str) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&config.results)
        .map_err(|error| format!("cannot append evidence: {error}"))?;
    writeln!(file, "{line}").map_err(|error| format!("cannot append evidence: {error}"))
}

fn init_results(results: &Path) -> Result<(), String> {
    if let Some(parent) = results.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create results directory: {error}"))?;
    }
    if !results.exists() {
        fs::write(results, "# Task 7 Live Validation\n\n")
            .map_err(|error| format!("cannot write results file: {error}"))?;
    }
    Ok(())
}

fn unique_name(prefix: &str) -> String {
    let epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    format!("{prefix}-{epoch}-{}", std::process::id())
}

fn build_expression(system: &str, name: &str) -> String {
    format!(
        "derivation {{ name = \"{name}\"; system = \"{system}\"; builder = \"/bin/sh\"; args = [ \"-c\" \"echo {system} > $out\" ]; }}"
    )
}

fn check_tailnet(config: &LiveConfig) -> Result<(), String> {
    let output = lima_sudo(
        config,
        &config.builder_name,
        &[
            "tailscale".to_string(),
            "status".to_string(),
            "--json".to_string(),
        ],
    )?;
    if !output.status.success() {
        return Err(format!(
            "could not read Tailscale status from {}",
            config.builder_name
        ));
    }
    let status = String::from_utf8_lossy(&output.stdout).to_string();
    let checks = [
        (
            vec!["-e".to_string(), ".BackendState == \"Running\"".to_string()],
            format!(
                "the {} Tailscale backend is not Running",
                config.builder_name
            ),
        ),
        (
            vec![
                "-e".to_string(),
                ".Self.DNSName | startswith(\"linux-builder.\")".to_string(),
            ],
            format!(
                "the {} Tailscale identity is not the stable linux-builder MagicDNS name",
                config.builder_name
            ),
        ),
        (
            vec![
                "-e".to_string(),
                ".Self.Tags // [] | index(\"tag:linux-nix-remote-builder\") != null".to_string(),
            ],
            format!(
                "the {} Tailscale identity does not carry tag:linux-nix-remote-builder",
                config.builder_name
            ),
        ),
    ];
    for (args, message) in checks {
        let mut child = Command::new("jq")
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("failed to run jq: {error}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(status.as_bytes());
        }
        let result = child
            .wait()
            .map_err(|error| format!("failed to run jq: {error}"))?;
        if !result.success() {
            return Err(message);
        }
    }
    let mut dns_child = Command::new("jq")
        .args(["-r", ".Self.DNSName"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| format!("failed to run jq: {error}"))?;
    if let Some(mut stdin) = dns_child.stdin.take() {
        let _ = stdin.write_all(status.as_bytes());
    }
    let dns_output = dns_child
        .wait_with_output()
        .map_err(|error| format!("failed to run jq: {error}"))?;
    let dns_name = String::from_utf8_lossy(&dns_output.stdout)
        .trim()
        .to_string();
    append_evidence(
        config,
        &format!("- Builder tailnet: Running as {dns_name} with tag:linux-nix-remote-builder"),
    )
}

fn check_host_key(config: &LiveConfig) -> Result<(), String> {
    if let Err(_) = validate_pin(&config.pin, false) {
        return Err(format!(
            "the pinned builder host key is unavailable at {}; provision it from the guest (design's Operator Provisioning) before live validation",
            config.pin.display()
        ));
    }
    let output = lima_sudo(
        config,
        &config.builder_name,
        &[
            "cat".to_string(),
            "/var/lib/ssh/ssh_host_ed25519_key.pub".to_string(),
        ],
    )?;
    if !output.status.success() {
        return Err(format!(
            "could not read the persistent host public key from {}",
            config.builder_name
        ));
    }
    let (pin_type, pin_data) = pin_fields(&config.pin)?;
    let guest_pub = String::from_utf8_lossy(&output.stdout).to_string();
    let fields: Vec<&str> = guest_pub
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .split_whitespace()
        .collect();
    let guest_type = fields.first().copied().unwrap_or("");
    let guest_data = fields.get(1).copied().unwrap_or("");
    if pin_type != guest_type || pin_data != guest_data {
        return Err(format!(
            "the pinned host key at {} does not match {}:/var/lib/ssh/ssh_host_ed25519_key.pub",
            config.pin.display(),
            config.builder_name
        ));
    }
    let fingerprint = pin_fingerprint(&pin_data)?;
    append_evidence(
        config,
        &format!(
            "- Host-key pin: SHA256:{fingerprint} matches {}:/var/lib/ssh/ssh_host_ed25519_key.pub",
            config.builder_name
        ),
    )
}

fn check_machines(config: &LiveConfig) -> Result<(), String> {
    let output = lima_sudo(
        config,
        &config.fabro_guest,
        &["cat".to_string(), MACHINES_FILE.to_string()],
    )?;
    if !output.status.success() {
        return Err(format!(
            "could not read {}:{MACHINES_FILE}",
            config.fabro_guest
        ));
    }
    let machines = String::from_utf8_lossy(&output.stdout).to_string();
    let stat = lima_sudo(
        config,
        &config.fabro_guest,
        &[
            "stat".to_string(),
            "-c".to_string(),
            "%a %U %G".to_string(),
            MACHINES_FILE.to_string(),
        ],
    )?;
    if !stat.status.success() {
        return Err(format!(
            "could not stat {}:{MACHINES_FILE}",
            config.fabro_guest
        ));
    }
    let mode = String::from_utf8_lossy(&stat.stdout).trim().to_string();
    if mode != "600 root root" {
        return Err(format!(
            "{}:{MACHINES_FILE} must be mode 0600 root root; found: {mode}",
            config.fabro_guest
        ));
    }
    validate_machines_text(&machines, "fabro").map_err(|_| {
        format!(
            "{}:{MACHINES_FILE} does not contain the expected Darwin and Linux records",
            config.fabro_guest
        )
    })?;
    append_evidence(
        config,
        "- Fabro machines file: mode 0600 root root; Darwin and Linux records validated",
    )
}

fn assert_builder_output(config: &LiveConfig, output: &str, expected: &str) -> Result<(), String> {
    let test = lima_sudo(
        config,
        &config.builder_name,
        &["test".to_string(), "-e".to_string(), output.to_string()],
    )?;
    if !test.status.success() {
        return Err(format!(
            "the returned output {output} is absent from {}'s store",
            config.builder_name
        ));
    }
    let actual = lima_sudo(
        config,
        &config.builder_name,
        &["cat".to_string(), output.to_string()],
    )?;
    if !actual.status.success() {
        return Err(format!(
            "could not read the returned output {output} on {}",
            config.builder_name
        ));
    }
    let actual = String::from_utf8_lossy(&actual.stdout).trim().to_string();
    if actual != expected {
        return Err(format!(
            "the returned output {output} contains '{actual}' instead of '{expected}'"
        ));
    }
    Ok(())
}

fn run_linux_build(config: &LiveConfig, client: &str, name: &str) -> Result<(), String> {
    let expression = build_expression(LINUX_SYSTEM, name);
    let output = match client {
        "fabro" => {
            let output = lima_sudo(
                config,
                &config.fabro_guest,
                &[
                    "nix".to_string(),
                    "build".to_string(),
                    "--no-link".to_string(),
                    "--print-out-paths".to_string(),
                    "--impure".to_string(),
                    "--option".to_string(),
                    "substitute".to_string(),
                    "false".to_string(),
                    "--expr".to_string(),
                    expression,
                ],
            )?;
            if !output.status.success() {
                return Err(format!(
                    "the Fabro aarch64-linux build failed; expected it to dispatch to {BUILDER_HOST}"
                ));
            }
            output
        }
        "personal" => {
            let output = Command::new("nix")
                .args([
                    "build",
                    "--no-link",
                    "--print-out-paths",
                    "--impure",
                    "--option",
                    "substitute",
                    "false",
                    "--expr",
                    &expression,
                ])
                .output()
                .map_err(|error| format!("failed to run nix: {error}"))?;
            if !output.status.success() {
                return Err(format!(
                    "the personal Mac aarch64-linux build failed; expected it to dispatch to {BUILDER_HOST}"
                ));
            }
            output
        }
        other => return Err(format!("unknown client: {other}")),
    };
    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
    assert_store_path(&path, &format!("{client} Linux build"))?;
    assert_builder_output(config, &path, LINUX_SYSTEM)?;
    append_evidence(
        config,
        &format!("- {client} Linux build: PASS; {path} returned from {BUILDER_HOST}"),
    )
}

fn run_darwin_build(config: &LiveConfig) -> Result<(), String> {
    let expression = build_expression(
        DARWIN_SYSTEM,
        &unique_name("linux-builder-acceptance-darwin"),
    );
    let output = lima_sudo(
        config,
        &config.fabro_guest,
        &[
            "nix".to_string(),
            "build".to_string(),
            "--no-link".to_string(),
            "--print-out-paths".to_string(),
            "--impure".to_string(),
            "--option".to_string(),
            "substitute".to_string(),
            "false".to_string(),
            "--expr".to_string(),
            expression,
        ],
    )?;
    if !output.status.success() {
        return Err(
            "the Fabro aarch64-darwin build failed; the existing Darwin route is broken"
                .to_string(),
        );
    }
    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
    assert_store_path(&path, "Fabro Darwin build")?;
    append_evidence(
        config,
        &format!("- Darwin preservation: PASS; {path} returned through {DARWIN_ENDPOINT}"),
    )
}

fn run_unsupported(
    config: &LiveConfig,
    client: &str,
    expected_client_system: &str,
) -> Result<(), String> {
    let expression = build_expression(
        "x86_64-linux",
        &unique_name(&format!("linux-builder-unsupported-{client}")),
    );
    let args = [
        "nix",
        "build",
        "--no-link",
        "--impure",
        "--option",
        "substitute",
        "false",
        "--expr",
        &expression,
    ];
    let output = match client {
        "fabro" => lima_sudo(
            config,
            &config.fabro_guest,
            &args
                .iter()
                .map(|value| value.to_string())
                .collect::<Vec<_>>(),
        )?,
        "personal" => Command::new("nix")
            .args(args)
            .output()
            .map_err(|error| format!("failed to run nix: {error}"))?,
        other => return Err(format!("unknown client: {other}")),
    };
    if output.status.success() {
        return Err(format!(
            "the {client} x86_64-linux build unexpectedly succeeded"
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert_no_output_path(&stdout, &format!("{client} unsupported-platform build"))?;
    classify_unsupported_platform(expected_client_system, &stderr).map_err(|_| {
        format!("the {client} x86_64-linux failure was not a platform-mismatch rejection")
    })?;
    append_evidence(
        config,
        &format!("- Unsupported platform ({client}): PASS; x86_64-linux rejected on {expected_client_system}"),
    )
}

fn try_restart_builder(config: &LiveConfig) -> Result<(), String> {
    let owner_id = Command::new("id")
        .arg("-u")
        .output()
        .map_err(|error| format!("failed to run id: {error}"))?;
    let owner_id = String::from_utf8_lossy(&owner_id.stdout).trim().to_string();
    let label = format!("gui/{owner_id}/dev.dwsr.lima-linux-builder");
    let status = Command::new("launchctl")
        .args(["kickstart", &label])
        .status()
        .map_err(|error| format!("failed to run launchctl: {error}"))?;
    if !status.success() {
        eprintln!("ERROR: could not kickstart {label}");
        return Err("could not kickstart builder".to_string());
    }
    let mut elapsed = 0;
    while elapsed < 180 {
        let status = Command::new("timeout")
            .args([
                "15",
                &config.lima_vmctl,
                "shell",
                &config.builder_name,
                "true",
            ])
            .env("LIMA_HOME", &config.lima_home)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|error| format!("failed to run timeout: {error}"))?;
        if status.success() {
            return Ok(());
        }
        sleep(Duration::from_secs(5));
        elapsed += 5;
    }
    eprintln!(
        "ERROR: {} did not return to a usable state within 180 seconds",
        config.builder_name
    );
    Err("builder did not return".to_string())
}

fn run_no_fallback(config: &mut LiveConfig) -> Result<(), String> {
    let name = unique_name("linux-builder-outage");
    let expression = build_expression(LINUX_SYSTEM, &name);
    let eval = lima_sudo(
        config,
        &config.fabro_guest,
        &[
            "nix".to_string(),
            "eval".to_string(),
            "--raw".to_string(),
            "--impure".to_string(),
            "--expr".to_string(),
            expression.clone(),
        ],
    )?;
    if !eval.status.success() {
        return Err(format!(
            "could not evaluate the outage probe derivation on {}",
            config.fabro_guest
        ));
    }
    let out_path = String::from_utf8_lossy(&eval.stdout).trim().to_string();
    assert_store_path(&out_path, "outage probe")?;
    let exists = lima_sudo(
        config,
        &config.fabro_guest,
        &["test".to_string(), "-e".to_string(), out_path.clone()],
    )?;
    if exists.status.success() {
        return Err(format!(
            "the outage probe output {out_path} already exists on {}; use a fresh derivation name",
            config.fabro_guest
        ));
    }
    config.builder_stopped = true;
    let stop = Command::new(&config.lima_vmctl)
        .env("LIMA_HOME", &config.lima_home)
        .args(["stop", &config.builder_name])
        .status()
        .map_err(|error| format!("failed to run {}: {error}", config.lima_vmctl))?;
    if !stop.success() {
        return Err(format!(
            "could not stop the {} Lima instance for the no-fallback check",
            config.builder_name
        ));
    }
    let mut stopped = false;
    let mut elapsed = 0;
    while elapsed < 60 {
        let status = Command::new("timeout")
            .args([
                "10",
                &config.lima_vmctl,
                "shell",
                &config.builder_name,
                "true",
            ])
            .env("LIMA_HOME", &config.lima_home)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|error| format!("failed to run timeout: {error}"))?;
        if !status.success() {
            stopped = true;
            break;
        }
        sleep(Duration::from_secs(2));
        elapsed += 2;
    }
    if !stopped {
        return Err(format!(
            "the {} instance was still reachable 60 seconds after a clean stop",
            config.builder_name
        ));
    }
    let output = lima_sudo_timeout(
        config,
        "300",
        &config.fabro_guest,
        &[
            "nix".to_string(),
            "build".to_string(),
            "--no-link".to_string(),
            "--impure".to_string(),
            "--option".to_string(),
            "substitute".to_string(),
            "false".to_string(),
            "--expr".to_string(),
            expression,
        ],
    )?;
    if output.status.success() {
        return Err(format!(
            "the Fabro aarch64-linux build succeeded while {} was stopped",
            config.builder_name
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert_no_output_path(&stdout, "Fabro no-fallback build")?;
    classify_no_fallback(BUILDER_HOST, &stderr).map_err(|_| {
        "the Fabro outage build did not fail on the Linux builder transport with local builds disabled"
            .to_string()
    })?;
    let exists = lima_sudo(
        config,
        &config.fabro_guest,
        &["test".to_string(), "-e".to_string(), out_path.clone()],
    )?;
    if exists.status.success() {
        return Err(format!(
            "Fabro produced {out_path} locally while max-jobs = 0"
        ));
    }
    append_evidence(
        config,
        &format!("- No-fallback outage: PASS; {out_path} stayed absent on Fabro and the build failed naming {BUILDER_HOST}"),
    )?;
    try_restart_builder(config)?;
    config.builder_stopped = false;
    append_evidence(
        config,
        &format!(
            "- Builder recovery: PASS; {} returned to Running",
            config.builder_name
        ),
    )?;
    run_linux_build(config, "fabro", &unique_name("linux-builder-recovery"))
}

fn confirm_step(prompt: &str) -> bool {
    eprint!("{prompt} [y/N] ");
    let _ = io::stderr().flush();
    let mut input = String::new();
    let Ok(tty) = fs::File::open("/dev/tty") else {
        return false;
    };
    if io::BufReader::new(tty).read_line(&mut input).is_err() {
        return false;
    }
    matches!(input.trim().to_lowercase().as_str(), "y" | "yes")
}

fn run_live(
    builder_name: String,
    fabro_guest: String,
    lima_vmctl: String,
    repo: PathBuf,
    pin: String,
    results: String,
) -> Result<(), String> {
    let repo = fs::canonicalize(&repo)
        .map_err(|_| format!("repository checkout does not exist: {}", repo.display()))?;
    if !repo.join("flake.nix").is_file() || !repo.join("flake.lock").is_file() {
        return Err(format!("not a locked flake: {}", repo.display()));
    }
    env::set_current_dir(&repo)
        .map_err(|error| format!("cannot enter repository checkout: {error}"))?;
    let pin = if pin.is_empty() {
        repo.join("certificates/linux-builder/ssh_host_ed25519_key.pub")
    } else {
        PathBuf::from(pin)
    };
    let results = if results.is_empty() {
        repo.join(DEFAULT_RESULTS)
    } else {
        PathBuf::from(results)
    };
    init_results(&results)?;
    let mut config = LiveConfig {
        builder_name,
        fabro_guest,
        lima_vmctl,
        lima_home: lima_home_default(),
        pin,
        results,
        builder_stopped: false,
    };
    println!("Task 7 live validation for {BUILDER_HOST}");
    println!("Evidence file: {}", config.results.display());
    let outcome = (|| -> Result<(), String> {
        check_tailnet(&config)?;
        check_host_key(&config)?;
        check_machines(&config)?;
        run_linux_build(
            &config,
            "fabro",
            &unique_name("linux-builder-acceptance-fabro"),
        )?;
        run_linux_build(
            &config,
            "personal",
            &unique_name("linux-builder-acceptance-personal"),
        )?;
        run_darwin_build(&config)?;
        run_unsupported(&config, "fabro", "aarch64-linux")?;
        run_unsupported(&config, "personal", "aarch64-darwin")?;
        if !confirm_step(&format!(
            "Stop and restart the {} instance for the no-fallback check?",
            config.builder_name
        )) {
            return Err("operator declined the no-fallback live-state change".to_string());
        }
        run_no_fallback(&mut config)?;
        println!(
            "Task 7 live validation evidence recorded at {}",
            config.results.display()
        );
        Ok(())
    })();
    if config.builder_stopped {
        eprintln!(
            "Restoring the {} Lima instance after the no-fallback check...",
            config.builder_name
        );
        if try_restart_builder(&config).is_err() {
            let owner_id = Command::new("id")
                .arg("-u")
                .output()
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
                .unwrap_or_default();
            eprintln!(
                "MANUAL RECOVERY REQUIRED: start the builder with `launchctl kickstart gui/{owner_id}/dev.dwsr.lima-linux-builder` and confirm `lima-vmctl list {}` reports Running.",
                config.builder_name
            );
            return Err(String::new());
        }
    }
    outcome
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let builder_name =
        env::var("LINUX_BUILDER_LIMA_NAME").unwrap_or_else(|_| "linux-builder".to_string());
    let fabro_guest = env::var("FABRO_GUEST_LIMA_NAME").unwrap_or_else(|_| "fabro".to_string());
    let lima_vmctl = env::var("LIMA_VMCTL").unwrap_or_else(|_| "lima-vmctl".to_string());
    let mut repo = env::current_dir()
        .map(|path| path.to_string_lossy().to_string())
        .unwrap_or_else(|_| ".".to_string());
    let mut pin = String::new();
    let mut results = String::new();
    let mut machine_record_arg = String::new();
    let mut machine_record_profile = "fabro".to_string();
    let mut pin_arg = String::new();
    let mut client_system = String::new();
    let mut no_fallback_host = String::new();
    let mut confirm_live = false;

    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        let value = |index: usize, option: &str| -> Result<String, i32> {
            match args.get(index + 1) {
                Some(value) if !value.is_empty() && !value.starts_with("--") => Ok(value.clone()),
                _ => Err(usage_error_exit(&format!("{option} requires a value"))),
            }
        };
        match arg.as_str() {
            "--help" | "-h" => {
                usage_stdout();
                std::process::exit(0);
            }
            "--check-machine-record" => match value(index, arg) {
                Ok(value) => {
                    machine_record_arg = value;
                    index += 2;
                }
                Err(code) => std::process::exit(code),
            },
            "--profile" => match value(index, arg) {
                Ok(value) => {
                    machine_record_profile = value;
                    index += 2;
                }
                Err(code) => std::process::exit(code),
            },
            "--check-host-key-pin" => match value(index, arg) {
                Ok(value) => {
                    pin_arg = value;
                    index += 2;
                }
                Err(code) => std::process::exit(code),
            },
            "--classify-unsupported-platform" => match value(index, arg) {
                Ok(value) => {
                    client_system = value;
                    index += 2;
                }
                Err(code) => std::process::exit(code),
            },
            "--classify-no-fallback" => match value(index, arg) {
                Ok(value) => {
                    no_fallback_host = value;
                    index += 2;
                }
                Err(code) => std::process::exit(code),
            },
            "--repo" => match value(index, arg) {
                Ok(value) => {
                    repo = value;
                    index += 2;
                }
                Err(code) => std::process::exit(code),
            },
            "--pin" => match value(index, arg) {
                Ok(value) => {
                    pin = value;
                    index += 2;
                }
                Err(code) => std::process::exit(code),
            },
            "--results" => match value(index, arg) {
                Ok(value) => {
                    results = value;
                    index += 2;
                }
                Err(code) => std::process::exit(code),
            },
            "--confirm-live-state-changes" => {
                confirm_live = true;
                index += 1;
            }
            other => std::process::exit(usage_error_exit(&format!("unknown argument: {other}"))),
        }
    }

    if !machine_record_arg.is_empty() {
        match validate_machines_file(Path::new(&machine_record_arg), &machine_record_profile) {
            Ok(line) => {
                println!("{line}");
                std::process::exit(0);
            }
            Err(error) => std::process::exit(error_exit(&error)),
        }
    }
    if !pin_arg.is_empty() {
        match validate_pin(Path::new(&pin_arg), true) {
            Ok(()) => std::process::exit(0),
            Err(error) => std::process::exit(error_exit(&error)),
        }
    }
    if !client_system.is_empty() {
        let mut diagnostic = String::new();
        if io::stdin().read_to_string(&mut diagnostic).is_err() {
            std::process::exit(error_exit("could not read diagnostic from stdin"));
        }
        match classify_unsupported_platform(&client_system, &diagnostic) {
            Ok(()) => std::process::exit(0),
            Err(error) => std::process::exit(error_exit(&error)),
        }
    }
    if !no_fallback_host.is_empty() {
        let mut diagnostic = String::new();
        if io::stdin().read_to_string(&mut diagnostic).is_err() {
            std::process::exit(error_exit("could not read diagnostic from stdin"));
        }
        match classify_no_fallback(&no_fallback_host, &diagnostic) {
            Ok(()) => std::process::exit(0),
            Err(error) => std::process::exit(error_exit(&error)),
        }
    }

    if !confirm_live {
        std::process::exit(error_exit(
            "live validation changes live state; pass --confirm-live-state-changes",
        ));
    }
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        std::process::exit(error_exit(
            "live validation requires an interactive TTY (run it from a terminal on the personal Mac)",
        ));
    }
    let uname = Command::new("uname").arg("-s").output();
    let uname_ok = uname
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim() == "Darwin")
        .unwrap_or(false);
    if !uname_ok {
        std::process::exit(error_exit(
            "live validation must run on the personal Mac, the host that manages the Lima instances",
        ));
    }
    if !command_exists(&lima_vmctl) {
        std::process::exit(error_exit(
            "lima-vmctl is unavailable; use the personal host Home Manager environment that manages the Lima instances",
        ));
    }
    if !Path::new(&repo).is_dir() {
        std::process::exit(error_exit(&format!(
            "repository checkout does not exist: {repo}"
        )));
    }
    match run_live(
        builder_name,
        fabro_guest,
        lima_vmctl,
        PathBuf::from(repo),
        pin,
        results,
    ) {
        Ok(()) => std::process::exit(0),
        Err(error) => {
            if error.is_empty() {
                std::process::exit(1);
            }
            std::process::exit(error_exit(&error));
        }
    }
}
