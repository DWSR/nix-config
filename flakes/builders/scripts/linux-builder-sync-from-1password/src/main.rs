use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const NAME: &str = "linux-builder-sync-from-1password";
const BUILDER_URI: &str = "op://Private/sops-age-key-linux-builder/notesPlain";
const HOST_URI: &str = "op://Infrastructure/Linux-Builder Host Key/private key?ssh-format=openssh";
const PERSONAL_AGE_URI: &str = "op://Private/sops-age-key-personal/notesPlain";
const AUTH_URI: &str = "op://Infrastructure/mac-builder authorized keys/notesPlain";
const TAILSCALE_URI: &str = "op://Infrastructure/mac-builder Tailscale OAuth/Client Secret";
const CLIENT_URI: &str =
    "op://Infrastructure/mpbezzwylhzlupl7epao2mp5za/private key?ssh-format=openssh";
const USAGE: &str = "linux-builder-sync-from-1password - refresh the Linux builder's encrypted
secret stores from 1Password.

Usage:
  linux-builder-sync-from-1password   (no arguments; --help/-h for this text)

Writes:
  secrets/linux-builder.yaml
  secrets/Brandons-MacBook-Pro.yaml (updates linux-builder-client-key)

It reads the operator-provisioned values named in the design's
`## Operator Provisioning` section, validates them, and encrypts each
store atomically. It does not generate, mint, rotate, or print secrets.

Exit codes:
  0    success
  1    not inside a git working tree / invalid invocation
  2    1Password CLI not authenticated (run `op signin`)
  3    1Password URI not resolvable or a supplied value is invalid
  4    sops encryption failed";

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fail(code: i32, text: impl AsRef<str>) -> i32 {
    eprintln!("{NAME}: error: {}", text.as_ref());
    code
}
fn command(program: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(format!("{program} failed"))
    }
}
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| e.to_string())?;
    file.write_all(bytes).map_err(|e| e.to_string())
}
fn read_secret(op: &str, uri: &str, path: &Path, label: &str) -> Result<Vec<u8>, String> {
    let output = Command::new(op)
        .args(["read", "--no-newline", uri])
        .output()
        .map_err(|_| format!("failed to resolve {label}; URI: {uri}"))?;
    if !output.status.success() {
        return Err(format!("failed to resolve {label}; URI: {uri}"));
    }
    write_private(path, &output.stdout)?;
    Ok(output.stdout)
}
fn json(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
fn validate_key(value: &str, path: &Path, label: &str) -> Result<(String, Vec<u8>), String> {
    let normalized = value.replace('\r', "");
    let check = path.with_extension("check");
    write_private(&check, normalized.trim_end_matches('\n').as_bytes())
        .map_err(|e| e.to_string())?;
    let result = command("ssh-keygen", &["-y", "-f", check.to_str().unwrap()]);
    let _ = fs::remove_file(check);
    if normalized.lines().next() != Some("-----BEGIN OPENSSH PRIVATE KEY-----") {
        return Err(format!("{label} is not a valid OpenSSH private key"));
    }
    let public_key = result.map_err(|_| format!("{label} is not a valid OpenSSH private key"))?;
    Ok((normalized, public_key))
}
fn run() -> Result<(), (i32, String)> {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.as_slice() {
        [] => (),
        [arg] if arg == "--help" || arg == "-h" => {
            println!("{USAGE}");
            return Ok(());
        }
        [arg] => {
            return Err((
                1,
                format!("takes no arguments (got \"{arg}\")\n  run --help for usage"),
            ))
        }
        _ => return Err((1, "takes no arguments\n  run --help for usage".into())),
    }
    let root = String::from_utf8(
        command("git", &["rev-parse", "--show-toplevel"])
            .map_err(|_| (1, "not inside a git working tree".into()))?,
    )
    .map_err(|_| (1, "invalid repository path".into()))?
    .trim()
    .to_string();
    let root = PathBuf::from(root);
    let op = env::var("OP_BIN").unwrap_or_else(|_| "op".into());
    let auth = Command::new(&op)
        .arg("whoami")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| (1, format!("1Password CLI not found (OP_BIN={op})")))?;
    if !auth.success() {
        return Err((
            2,
            "1Password CLI not authenticated\n  run \"op signin\" and retry".into(),
        ));
    }
    let builder_dest = root.join("secrets/linux-builder.yaml");
    let personal_dest = root.join("secrets/Brandons-MacBook-Pro.yaml");
    if !fs::metadata(&personal_dest)
        .map(|m| m.len() > 0)
        .unwrap_or(false)
    {
        return Err((
            4,
            "personal host SOPS store is missing or empty at secrets/Brandons-MacBook-Pro.yaml"
                .into(),
        ));
    }
    let temp_path = root.join("secrets").join(format!(
        ".linux-builder-sync-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut temp_builder = fs::DirBuilder::new();
    temp_builder.mode(0o700);
    temp_builder
        .create(&temp_path)
        .map_err(|e| (4, e.to_string()))?;
    let temp = TempDir(temp_path);
    let file = |name: &str| temp.0.join(name);
    let gather = |uri, name, label| read_secret(&op, uri, &file(name), label).map_err(|e| (3, e));
    let builder_age = gather(BUILDER_URI, "builder-age.key", "the Linux builder age key")?;
    if !String::from_utf8_lossy(&builder_age).starts_with("AGE-SECRET-KEY-") {
        return Err((
            3,
            format!("{BUILDER_URI} is not a well-formed age key file"),
        ));
    }
    let recipient = command(
        "age-keygen",
        &["-y", file("builder-age.key").to_str().unwrap()],
    )
    .map_err(|_| {
        (
            3,
            format!("cannot derive the builder recipient from {BUILDER_URI}"),
        )
    })?;
    let recipient = String::from_utf8_lossy(&recipient).trim().to_string();
    let config = fs::read_to_string(root.join(".sops.yaml")).unwrap_or_default();
    if let Some(configured) = config.lines().find_map(|line| {
        let line = line.trim();
        line.split_once("&host_linux_builder ")
            .map(|(_, recipient)| recipient)
            .and_then(|v| v.strip_prefix("age1"))
            .map(|v| {
                format!("age1{v}")
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_string()
            })
    }) {
        if configured != recipient {
            return Err((3, "the derived builder recipient does not match the host_linux_builder recipient in .sops.yaml".into()));
        }
    }
    let personal_age = gather(
        PERSONAL_AGE_URI,
        "personal-age.key",
        "the personal host age key",
    )?;
    if !String::from_utf8_lossy(&personal_age).starts_with("AGE-SECRET-KEY-") {
        return Err((
            3,
            format!("{PERSONAL_AGE_URI} is not a well-formed age key file"),
        ));
    }
    let host = gather(HOST_URI, "host-key", "builder-ssh-host-key")?;
    let authorized =
        String::from_utf8_lossy(&gather(AUTH_URI, "authorized", "builder-authorized-keys")?)
            .replace('\r', "");
    let tailscale = String::from_utf8_lossy(&gather(
        TAILSCALE_URI,
        "tailscale",
        "builder-tailscale-oauth-secret",
    )?)
    .into_owned();
    let client = String::from_utf8_lossy(&gather(
        CLIENT_URI,
        "client-key",
        "the personal Linux builder client key",
    )?)
    .into_owned();
    let (host, host_pub) = validate_key(
        &String::from_utf8_lossy(&host),
        &file("host-key"),
        "the Linux builder host key",
    )
    .map_err(|e| (3, e))?;
    let host_pub = String::from_utf8_lossy(&host_pub);
    let fields: Vec<_> = host_pub.split_whitespace().collect();
    let pin_path = root.join("certificates/linux-builder/ssh_host_ed25519_key.pub");
    let pin = fs::read_to_string(&pin_path)
        .map_err(|_| {
            (
                3,
                "the checked-in Linux builder host-key pin is missing".into(),
            )
        })?
        .replace('\r', "");
    if pin.trim_end_matches('\n').contains('\n') {
        return Err((
            3,
            "the checked-in Linux builder host-key pin must be one line".into(),
        ));
    }
    let pin_fields: Vec<_> = pin.split_whitespace().collect();
    if fields.len() < 2
        || pin_fields.len() < 2
        || fields[0] != "ssh-ed25519"
        || pin_fields[0] != "ssh-ed25519"
        || fields[1] != pin_fields[1]
    {
        return Err((
            3,
            "the 1Password host key does not match the checked-in Linux builder pin".into(),
        ));
    }
    let authorized = authorized.trim_end_matches('\n');
    if authorized.trim().is_empty() {
        return Err((3, "builder-authorized-keys contains no public keys".into()));
    }
    if authorized.contains("PRIVATE KEY") {
        return Err((
            3,
            "builder-authorized-keys contains private key material".into(),
        ));
    }
    let mut count = 0;
    for line in authorized.lines().filter(|l| !l.trim().is_empty()) {
        let f: Vec<_> = line.split_whitespace().collect();
        if f.len() < 2
            || !(f[0].starts_with("ssh-") || f[0].starts_with("ecdsa-") || f[0].starts_with("sk-"))
        {
            return Err((3, "builder-authorized-keys has an invalid public key line\n  expected one public key per line".into()));
        }
        count += 1;
    }
    if tailscale.is_empty() || tailscale.chars().any(char::is_whitespace) {
        return Err((
            3,
            "builder-tailscale-oauth-secret is empty or contains whitespace".into(),
        ));
    }
    let (client, _) = validate_key(
        &client,
        &file("client-key"),
        "the personal Linux builder client key",
    )
    .map_err(|_| {
        (
            3,
            "the personal Linux builder client key is not a valid OpenSSH private key".into(),
        )
    })?;
    let builder_plain = file("linux-builder.yaml");
    let content = format!("builder-ssh-host-key: {}\nbuilder-authorized-keys: {}\nbuilder-tailscale-oauth-secret: {}\n", json(&format!("{}\n", host.trim_end_matches('\n'))), json(authorized), json(&tailscale));
    write_private(&builder_plain, content.as_bytes()).map_err(|e| (4, e))?;
    let personal_plain = file("client.json");
    write_private(
        &personal_plain,
        json(&format!("{}\n", client.trim_end_matches('\n'))).as_bytes(),
    )
    .map_err(|e| (4, e))?;
    let personal_tmp = file("Brandons-MacBook-Pro.yaml");
    fs::copy(&personal_dest, &personal_tmp).map_err(|e| (4, e.to_string()))?;
    fs::set_permissions(&personal_tmp, fs::Permissions::from_mode(0o600))
        .map_err(|e| (4, e.to_string()))?;
    let sops = env::var("SOPS_BIN").unwrap_or_else(|_| "sops".into());
    let status = Command::new(&sops)
        .env("SOPS_AGE_KEY_FILE", file("builder-age.key"))
        .args([
            "--config",
            root.join(".sops.yaml").to_str().unwrap(),
            "--filename-override",
            "secrets/linux-builder.yaml",
            "--age",
            &recipient,
            "--input-type",
            "yaml",
            "--output-type",
            "yaml",
            "--encrypt",
            "--in-place",
        ])
        .arg(&builder_plain)
        .status()
        .map_err(|_| {
            (
                4,
                "sops encryption failed for secrets/linux-builder.yaml".into(),
            )
        })?;
    if !status.success() {
        return Err((
            4,
            "sops encryption failed for secrets/linux-builder.yaml".into(),
        ));
    }
    let status = Command::new(&sops)
        .env("SOPS_AGE_KEY_FILE", file("personal-age.key"))
        .args([
            "--config",
            root.join(".sops.yaml").to_str().unwrap(),
            "--filename-override",
            "secrets/Brandons-MacBook-Pro.yaml",
            "set",
            "--value-file",
        ])
        .arg(&personal_tmp)
        .args(["[\"linux-builder-client-key\"]"])
        .arg(&personal_plain)
        .status()
        .map_err(|_| (4, "failed to update the personal host SOPS store".into()))?;
    if !status.success() {
        return Err((4, "failed to update the personal host SOPS store".into()));
    }
    fs::rename(&builder_plain, &builder_dest).map_err(|e| (4, e.to_string()))?;
    fs::rename(&personal_tmp, &personal_dest).map_err(|e| (4, e.to_string()))?;
    println!("{NAME}: wrote secrets/linux-builder.yaml and secrets/Brandons-MacBook-Pro.yaml\n  (builder authorized keys: {count})");
    Ok(())
}
fn main() {
    if let Err((code, message)) = run() {
        let _ = fail(code, message);
        std::process::exit(code);
    }
}
