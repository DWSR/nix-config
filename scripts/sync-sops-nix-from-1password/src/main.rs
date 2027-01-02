use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const NAME: &str = "sync-sops-nix-from-1password";
const USAGE: &str = "Usage: sync-sops-nix-from-1password [CONFIGURATION ...]\n\nRefresh the named SOPS stores from 1Password (all stores if none are named).\nConfigurations: Brandons-MacBook-Pro (alias: personal), fabro-vm, hephaestus,\n                Talos, linux-builder, mac-builder.\nRun from the nix-config checkout with 1Password item-read access.";
const OPENSSH_HEADER: &str = concat!("-----BEGIN ", "OPENSSH PRIVATE KEY-----");

type Result<T> = std::result::Result<T, String>;
type Values = BTreeMap<String, Value>;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Store {
    file: String,
    age_key: String,
    sources: BTreeMap<String, String>,
    #[serde(default)]
    carry: Vec<String>,
    #[serde(default)]
    preserve_existing: bool,
    #[serde(default)]
    ssh_host_key_pin: Option<PathBuf>,
    #[serde(default)]
    derive_recipient: bool,
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(parent: &Path) -> std::io::Result<Self> {
        for n in 0..1000 {
            let path = parent.join(format!(".sync-{}-{n}", std::process::id()));
            match fs::DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(std::io::Error::other(
            "could not create a temporary directory",
        ))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn private_file(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

fn output(command: &mut Command, error: &str) -> Result<Vec<u8>> {
    let out = command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| error.to_owned())?;
    if !out.status.success() {
        return Err(error.to_owned());
    }
    Ok(out.stdout)
}

fn load_manifest(root: &Path, configs: &[String]) -> Result<BTreeMap<String, Store>> {
    let mut cmd = Command::new("nix");
    cmd.current_dir(root)
        .args(["eval", "--json", ".#sopsSyncConfigurations"]);
    if !configs.is_empty() {
        // Names have already been restricted to ASCII letters, digits and hyphens.
        let keys: String = configs
            .iter()
            .map(|name| format!("\"{name}\" = null; "))
            .collect();
        cmd.args([
            "--apply",
            &format!("inventory: builtins.intersectAttrs {{ {keys} }} inventory"),
        ]);
    }
    // Nix tracebacks can expose secret references and home directory paths.
    let bytes = output(&mut cmd, "could not evaluate the sync configurations")?;
    let stores: BTreeMap<String, Store> =
        serde_json::from_slice(&bytes).map_err(|_| "invalid sync configuration manifest")?;
    for name in configs {
        if !stores.contains_key(name) {
            return Err(format!("unknown configuration: {name}"));
        }
    }
    if stores.is_empty() {
        return Err("no sync configurations found".into());
    }
    Ok(stores)
}

fn read_secret(
    op: &str,
    cache: &mut BTreeMap<String, String>,
    uri: &str,
    key: &str,
) -> Result<String> {
    if !uri.starts_with("op://") {
        return Err(format!("invalid 1Password reference for {key}"));
    }
    if let Some(value) = cache.get(uri) {
        return Ok(value.clone());
    }
    let error = format!("could not read {key} from 1Password ({uri})");
    let bytes = output(Command::new(op).args(["read", "--no-newline", uri]), &error)?;
    let value = String::from_utf8(bytes).map_err(|_| error)?;
    if value.trim().is_empty() || value.contains('\0') {
        return Err(format!(
            "1Password supplied an empty or invalid value for {key}"
        ));
    }
    cache.insert(uri.into(), value.clone());
    Ok(value)
}

fn validate_ssh(value: &str, dir: &Path, key: &str, pin: Option<&Path>) -> Result<String> {
    let error = format!("{key} is not a valid OpenSSH private key; check the 1Password reference");
    let value = value.replace('\r', "");
    if value.lines().next() != Some(OPENSSH_HEADER) {
        return Err(error);
    }
    let value = format!("{}\n", value.trim_end_matches('\n'));
    let path = dir.join("ssh.key");
    private_file(&path)
        .and_then(|mut f| f.write_all(value.as_bytes()))
        .map_err(|_| "could not create private SSH validation file")?;
    let public = output(
        Command::new("ssh-keygen")
            .args(["-y", "-P", "", "-f"])
            .arg(&path),
        &error,
    )?;
    fs::remove_file(path).map_err(|_| "could not remove private SSH validation file")?;
    if let Some(pin) = pin {
        let expected = fs::read_to_string(pin)
            .map_err(|_| "could not read the checked-in SSH host key pin")?;
        let actual = String::from_utf8_lossy(&public);
        let expected_fields: Vec<_> = expected.split_whitespace().take(2).collect();
        if expected.trim().lines().count() != 1
            || expected_fields.len() != 2
            || expected_fields[0] != "ssh-ed25519"
            || !actual.split_whitespace().take(2).eq(expected_fields)
        {
            return Err(format!(
                "the supplied SSH host key does not match {}",
                pin.display()
            ));
        }
    }
    Ok(value)
}

fn validate_value(key: &str, value: String) -> Result<String> {
    if key == "sysupdate-rsync-credential" {
        if value.chars().any(char::is_whitespace) {
            return Err(format!("{key} must contain a single token"));
        }
        return Ok(format!("sysupdate-rsync:{value}"));
    }
    match key {
        "builder-authorized-keys" => {
            let value = value.replace('\r', "");
            if value.contains("PRIVATE KEY")
                || value
                    .lines()
                    .filter(|line| !line.trim().is_empty())
                    .any(|line| {
                        let mut fields = line.split_whitespace();
                        !fields.next().is_some_and(|kind| {
                            ["ssh-", "ecdsa-", "sk-"]
                                .iter()
                                .any(|prefix| kind.starts_with(prefix))
                        }) || fields.next().is_none()
                    })
            {
                return Err(format!("{key} must contain one public SSH key per line"));
            }
            Ok(value.trim_end_matches('\n').into())
        }
        "builder-tailscale-oauth-secret"
        | "builder-tailscale-oauth-client-id"
        | "grafana-cloud-otel-username"
        | "grafana-cloud-otel-password"
            if value.chars().any(char::is_whitespace) =>
        {
            Err(format!("{key} must contain a single token"))
        }
        _ => Ok(value),
    }
}

#[cfg(test)]
#[test]
fn grafana_credentials_must_be_single_tokens() {
    for key in ["grafana-cloud-otel-username", "grafana-cloud-otel-password"] {
        assert!(validate_value(key, "fixture-token".into()).is_ok());
        assert!(validate_value(key, "fixture token".into()).is_err());
    }
}

#[cfg(test)]
#[test]
fn rsync_password_becomes_daemon_credential() {
    assert_eq!(
        validate_value("sysupdate-rsync-credential", "secret".into()).unwrap(),
        "sysupdate-rsync:secret"
    );
    assert!(validate_value("sysupdate-rsync-credential", "bad password".into()).is_err());
}

fn decrypt(sops: &str, dir: &Path, path: &Path, error: &str) -> Result<Values> {
    let bytes = output(
        Command::new(sops)
            .env("SOPS_AGE_KEY_FILE", dir.join("age.key"))
            // Verify with only the fetched identity, not the operator's ambient keys.
            .env("HOME", dir)
            .env("XDG_CONFIG_HOME", dir)
            .env_remove("SOPS_AGE_KEY")
            .env_remove("SOPS_AGE_KEY_CMD")
            .env_remove("SOPS_AGE_SSH_PRIVATE_KEY_FILE")
            .env_remove("SOPS_AGE_SSH_PRIVATE_KEY_CMD")
            .args(["decrypt", "--input-type", "yaml", "--output-type", "json"])
            .arg(path),
        error,
    )?;
    serde_json::from_slice(&bytes).map_err(|_| error.to_owned())
}

fn prepare_store(
    root: &Path,
    temp: &Path,
    store: Store,
    op: &str,
    sops: &str,
    cache: &mut BTreeMap<String, String>,
) -> Result<(PathBuf, PathBuf)> {
    let file = Path::new(&store.file);
    if file.file_name() != Some(file.as_os_str())
        || file.extension().is_none_or(|ext| ext != "yaml")
        || store.sources.is_empty()
    {
        return Err("invalid SOPS store manifest".into());
    }
    let relative = Path::new("secrets").join(file);
    let dest = root.join(&relative);
    let stage = temp.join(file);
    fs::create_dir(&stage).map_err(|_| "could not create store staging directory")?;
    let age_path = stage.join("age.key");
    let age = read_secret(
        op,
        cache,
        &format!("op://Private/{}/notesPlain", store.age_key),
        "host age identity",
    )?;
    private_file(&age_path)
        .and_then(|mut f| f.write_all(age.as_bytes()))
        .map_err(|_| "could not write temporary host age identity")?;

    let mut values = Values::new();
    for (key, uri) in store.sources {
        let mut value = read_secret(op, cache, &uri, &key)?;
        if uri.contains("ssh-format=openssh") {
            let pin = if key == "builder-ssh-host-key" {
                Some(
                    root.join(
                        store
                            .ssh_host_key_pin
                            .as_ref()
                            .ok_or("missing SSH host key pin")?,
                    ),
                )
            } else {
                None
            };
            value = validate_ssh(&value, &stage, &key, pin.as_deref())?;
        }
        values.insert(key.clone(), Value::String(validate_value(&key, value)?));
    }
    if !store.carry.is_empty()
        || (store.preserve_existing && dest.try_exists().map_err(|e| e.to_string())?)
    {
        let mut previous = decrypt(
            sops,
            &stage,
            &dest,
            "could not decrypt prior store; refusing to drop unmanaged secrets",
        )?;
        for key in store.carry {
            let value = previous
                .remove(&key)
                .ok_or_else(|| format!("prior store is missing required secret {key}"))?;
            values.entry(key).or_insert(value);
        }
        if store.preserve_existing {
            previous.extend(values);
            values = previous;
        }
    }

    let encrypted = stage.join("encrypted.yaml");
    let mut command = Command::new(sops);
    command
        .current_dir(root)
        .args(["--config", ".sops.yaml", "encrypt", "--filename-override"])
        .arg(&relative);
    if store.derive_recipient {
        let error = "could not derive the operator-provisioned age recipient";
        let recipient = output(Command::new("age-keygen").arg("-y").arg(&age_path), error)?;
        command.args([
            "--age",
            std::str::from_utf8(&recipient).map_err(|_| error)?.trim(),
        ]);
    }
    let out = private_file(&encrypted).map_err(|_| "could not create temporary ciphertext file")?;
    let mut child = command
        .args([
            "--input-type",
            "json",
            "--output-type",
            "yaml",
            "/dev/stdin",
        ])
        .stdin(Stdio::piped())
        .stdout(out)
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "could not run SOPS encryption")?;
    let written = serde_json::to_writer(child.stdin.take().expect("piped stdin"), &values);
    let status = child.wait();
    if written.is_err() || !status.is_ok_and(|status| status.success()) {
        return Err("SOPS encryption failed; check .sops.yaml".into());
    }
    if decrypt(
        sops,
        &stage,
        &encrypted,
        "new ciphertext could not be verified with the host's 1Password age key; check .sops.yaml and the age key item",
    )? != values
    {
        return Err("new ciphertext did not round-trip the selected secrets".into());
    }
    Ok((encrypted, dest))
}

fn run(configs: &[String]) -> Result<()> {
    let mut configs: Vec<_> = configs
        .iter()
        .map(|name| {
            if name == "personal" {
                "Brandons-MacBook-Pro".to_owned()
            } else {
                name.clone()
            }
        })
        .collect();
    for name in &configs {
        if name.is_empty()
            || !name
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == b'-')
        {
            return Err(format!("invalid configuration name: {name}"));
        }
    }
    configs.sort();
    configs.dedup();
    let root = output(
        Command::new("git").args(["rev-parse", "--show-toplevel"]),
        "run from the nix-config working tree",
    )?;
    let root = Path::new(
        std::str::from_utf8(&root)
            .map_err(|_| "invalid working tree path")?
            .trim_end_matches('\n'),
    );
    let stores = load_manifest(root, &configs)?;
    let op = env::var("OP_BIN").unwrap_or_else(|_| "op".into());
    let sops = env::var("SOPS_BIN").unwrap_or_else(|_| "sops".into());
    let temp = TempDir::new(&root.join("secrets"))
        .map_err(|e| format!("could not stage the stores: {e}"))?;
    let mut cache = BTreeMap::new();
    let mut staged = Vec::new();
    for (name, store) in stores {
        staged.push(
            prepare_store(root, &temp.0, store, &op, &sops, &mut cache)
                .map_err(|error| format!("{name}: {error}"))?,
        );
    }
    // All selected stores are ready; each replacement is atomic on its own.
    for (source, dest) in staged {
        let relative = dest.strip_prefix(root).unwrap_or(&dest).display();
        fs::rename(source, &dest).map_err(|e| format!("could not replace {relative}: {e}"))?;
        println!("{NAME}: wrote {relative}");
    }
    Ok(())
}

fn main() {
    let configs: Vec<String> = env::args().skip(1).collect();
    if configs == ["--help"] || configs == ["-h"] {
        println!("{USAGE}");
    } else if let Err(error) = run(&configs) {
        eprintln!("{NAME}: {error}");
        std::process::exit(1);
    }
}
