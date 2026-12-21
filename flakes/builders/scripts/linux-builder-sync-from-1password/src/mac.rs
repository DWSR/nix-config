use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const NAME: &str = "mac-builder-sync-from-1password";
const BUILDER_AGE_URI: &str = "op://Private/sops-age-key-mac-builder/notesPlain";
const PERSONAL_AGE_URI: &str = "op://Private/sops-age-key-personal/notesPlain";
const CLIENT_ID_URI: &str = "op://Infrastructure/mac-builder Tailscale OAuth/Client ID";
const CLIENT_SECRET_URI: &str = "op://Infrastructure/mac-builder Tailscale OAuth/Client Secret";
const AUTHORIZED_KEYS_URI: &str = "op://Infrastructure/mac-builder authorized keys/notesPlain";
const SSH_KEY_URI: &str =
    "op://Infrastructure/mpbezzwylhzlupl7epao2mp5za/private key?ssh-format=openssh";
const USAGE: &str = "mac-builder-sync-from-1password - refresh the mac-builder SOPS store.\n\nReads the Tailscale OAuth Client ID and Client Secret, the authorized client keys, and the mac-builder SSH client key from 1Password. It replaces secrets/mac-builder.yaml and updates only mac-builder-ssh-private-key in secrets/Brandons-MacBook-Pro.yaml.\n\nRequires an authenticated `op` session and the mac-builder age key stored at op://Private/sops-age-key-mac-builder/notesPlain.";

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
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

fn validate_ssh_key(value: &str, path: &Path) -> Result<String, String> {
    let normalized = value.replace('\r', "");
    write_private(path, normalized.trim_end_matches('\n').as_bytes())?;
    let status = Command::new("ssh-keygen")
        .args(["-y", "-f", path.to_str().unwrap()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| "mac-builder SSH private key is not a valid OpenSSH key".to_string())?;
    if normalized.lines().next() != Some("-----BEGIN OPENSSH PRIVATE KEY-----") || !status.success()
    {
        return Err("mac-builder SSH private key is not a valid OpenSSH key".into());
    }
    Ok(normalized.trim_end_matches('\n').to_string() + "\n")
}

fn run() -> Result<(), (i32, String)> {
    match env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => {}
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
    let root = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .map_err(|_| (1, "not inside a git working tree".into()))?;
    if !root.status.success() {
        return Err((1, "not inside a git working tree".into()));
    }
    let root = PathBuf::from(String::from_utf8_lossy(&root.stdout).trim());
    let op = env::var("OP_BIN").unwrap_or_else(|_| "op".into());
    let auth = Command::new(&op)
        .arg("vault")
        .arg("list")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| (2, "1Password CLI not authenticated; run op signin".into()))?;
    if !auth.success() {
        return Err((2, "1Password CLI not authenticated; run op signin".into()));
    }

    let dest_rel = "secrets/mac-builder.yaml";
    let personal_rel = "secrets/Brandons-MacBook-Pro.yaml";
    let personal_dest = root.join(personal_rel);
    if !fs::metadata(&personal_dest)
        .map(|m| m.len() > 0)
        .unwrap_or(false)
    {
        return Err((
            4,
            format!("personal host SOPS store is missing or empty at {personal_rel}"),
        ));
    }
    let temp_path = root.join("secrets").join(format!(
        ".mac-builder-sync-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut builder = fs::DirBuilder::new();
    builder.mode(0o700);
    builder.create(&temp_path).map_err(|e| (4, e.to_string()))?;
    let temp = TempDir(temp_path);
    let file = |name: &str| temp.0.join(name);
    let gather = |uri, name, label| read_secret(&op, uri, &file(name), label).map_err(|e| (3, e));

    let builder_age = gather(BUILDER_AGE_URI, "age.key", "the mac-builder age key")?;
    if !String::from_utf8_lossy(&builder_age).starts_with("AGE-SECRET-KEY-") {
        return Err((3, format!("invalid age key at {BUILDER_AGE_URI}")));
    }
    let personal_age = gather(PERSONAL_AGE_URI, "personal-age.key", "the personal age key")?;
    if !String::from_utf8_lossy(&personal_age).starts_with("AGE-SECRET-KEY-") {
        return Err((3, format!("invalid personal age key at {PERSONAL_AGE_URI}")));
    }
    let client_id = String::from_utf8_lossy(&gather(
        CLIENT_ID_URI,
        "client-id",
        "Tailscale OAuth Client ID",
    )?)
    .into_owned();
    let client_secret = String::from_utf8_lossy(&gather(
        CLIENT_SECRET_URI,
        "client-secret",
        "Tailscale OAuth Client Secret",
    )?)
    .into_owned();
    let authorized = String::from_utf8_lossy(&gather(
        AUTHORIZED_KEYS_URI,
        "authorized-keys",
        "builder-authorized-keys",
    )?)
    .into_owned();
    let ssh_key = String::from_utf8_lossy(&gather(
        SSH_KEY_URI,
        "ssh-private-key",
        "mac-builder SSH private key",
    )?)
    .into_owned();
    if client_id.is_empty()
        || client_secret.is_empty()
        || authorized.is_empty()
        || ssh_key.is_empty()
    {
        return Err((
            3,
            "OAuth credentials, authorized keys, and SSH private key must be non-empty".into(),
        ));
    }
    if authorized.trim().is_empty() {
        return Err((
            3,
            format!("builder-authorized-keys contains no public keys; URI: {AUTHORIZED_KEYS_URI}"),
        ));
    }
    let ssh_key = validate_ssh_key(&ssh_key, &file("ssh-key.check")).map_err(|e| (3, format!("{e}\n  Ensure the 1Password reference includes ?ssh-format=openssh\n  URI: {SSH_KEY_URI}")))?;

    let builder_plain = file("mac-builder.yaml");
    let builder_yaml = format!(
        "builder-tailscale-oauth-client-id: {}\nbuilder-tailscale-oauth-secret: {}\nbuilder-authorized-keys: {}\n",
        json(&client_id), json(&client_secret), json(authorized.trim_end_matches('\n'))
    );
    write_private(&builder_plain, builder_yaml.as_bytes()).map_err(|e| (4, e))?;
    let personal_value = file("ssh-private-key.json");
    write_private(&personal_value, json(&ssh_key).as_bytes()).map_err(|e| (4, e))?;
    let personal_tmp = file("Brandons-MacBook-Pro.yaml");
    fs::copy(&personal_dest, &personal_tmp).map_err(|e| (4, e.to_string()))?;
    fs::set_permissions(&personal_tmp, fs::Permissions::from_mode(0o600))
        .map_err(|e| (4, e.to_string()))?;

    let sops = env::var("SOPS_BIN").unwrap_or_else(|_| "sops".into());
    let status = Command::new(&sops)
        .env("SOPS_AGE_KEY_FILE", file("age.key"))
        .args([
            "--config",
            root.join(".sops.yaml").to_str().unwrap(),
            "--filename-override",
            dest_rel,
            "--input-type",
            "yaml",
            "--output-type",
            "yaml",
            "--encrypt",
            "--in-place",
        ])
        .arg(&builder_plain)
        .status()
        .map_err(|_| (4, "SOPS encryption failed".into()))?;
    if !status.success() {
        return Err((4, "SOPS encryption failed".into()));
    }
    let status = Command::new(&sops)
        .env("SOPS_AGE_KEY_FILE", file("personal-age.key"))
        .args([
            "--config",
            root.join(".sops.yaml").to_str().unwrap(),
            "--filename-override",
            personal_rel,
            "set",
            "--value-file",
        ])
        .arg(&personal_tmp)
        .args(["[\"mac-builder-ssh-private-key\"]"])
        .arg(&personal_value)
        .status()
        .map_err(|_| (4, "failed to update the personal host SOPS store".into()))?;
    if !status.success() {
        return Err((4, "failed to update the personal host SOPS store".into()));
    }

    fs::rename(&builder_plain, root.join(dest_rel)).map_err(|e| (4, e.to_string()))?;
    fs::rename(&personal_tmp, &personal_dest).map_err(|e| (4, e.to_string()))?;
    println!("{NAME}: refreshed builder credentials in {dest_rel} and {personal_rel}");
    Ok(())
}

fn main() {
    if let Err((code, message)) = run() {
        eprintln!("{NAME}: error: {message}");
        std::process::exit(code);
    }
}
