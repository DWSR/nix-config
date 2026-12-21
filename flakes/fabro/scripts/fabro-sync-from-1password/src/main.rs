use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const PREFIX: &str = "fabro-sync-from-1password";
const OPENSSH_PRIVATE_KEY_HEADER: &str = concat!("-----BEGIN ", "OPENSSH PRIVATE KEY-----");
const DEST_REL: &str = "secrets/fabro-vm.yaml";
const KEY_URI: &str = "op://Private/sops-age-key-fabro/notesPlain";
const SOPS_BIN: &str = match option_env!("FABRO_SYNC_SOPS_BIN") {
    Some(path) => path,
    None => "sops",
};
const USAGE: &str = "fabro-sync-from-1password - refresh the fabro host's encrypted secret store (secrets/fabro-vm.yaml) from 1Password.\n\nUsage:\n  fabro-sync-from-1password   (no arguments; --help/-h for this text)\n\nExit codes:\n  0 success; 1 usage/git/Nix evaluation; 2 1Password authentication;\n  3 unresolved or invalid 1Password URI; 4 SOPS failure; 5 dropped declared key.\n";

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn tempdir(parent: &Path) -> std::io::Result<TempDir> {
    for n in 0..1000 {
        let path = parent.join(format!(".sync-{}-{n}", std::process::id()));
        match fs::DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => return Ok(TempDir(path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("could not create secrets tempdir"))
}

fn output(program: &str, args: &[&str]) -> Result<Vec<u8>, ()> {
    Command::new(program)
        .args(args)
        .stderr(Stdio::null())
        .output()
        .map_err(|_| ())
        .and_then(|o| {
            if o.status.success() {
                Ok(o.stdout)
            } else {
                Err(())
            }
        })
}

fn eval(root: &Path, expression: &str, err: &Path) -> Result<Value, String> {
    let target = format!("{}#{expression}", root.display());
    let result = Command::new("nix")
        .args(["eval", "--json", &target])
        .stderr(Stdio::from(
            fs::File::create(err).map_err(|_| "evaluation setup failed")?,
        ))
        .output();
    match result {
        Ok(o) if o.status.success() => serde_json::from_slice(&o.stdout)
            .map_err(|_| format!("{PREFIX}: error: invalid JSON evaluating {expression}")),
        _ => {
            let detail = fs::read_to_string(err).unwrap_or_default();
            Err(format!(
                "{PREFIX}: error: failed to evaluate {expression}{}",
                if detail.is_empty() {
                    String::new()
                } else {
                    format!(
                        "\n{}",
                        detail
                            .lines()
                            .map(|l| format!("  {l}"))
                            .collect::<Vec<_>>()
                            .join("\n")
                    )
                }
            ))
        }
    }
}

fn read_uri(uri: &str, key: &str) -> Result<String, String> {
    let bytes = Command::new("op").args(["read", "--no-newline", uri]).stderr(Stdio::null()).output()
        .map_err(|_| ())
        .and_then(|o| if o.status.success() { Ok(o.stdout) } else { Err(()) })
        .map_err(|_| format!("{PREFIX}: error: failed to resolve 1Password URI for \"{key}\"\n  URI: {uri}\n  (item may be missing, field renamed, or vault inaccessible)"))?;
    String::from_utf8(bytes).map_err(|_| format!("{PREFIX}: error: failed to resolve 1Password URI for \"{key}\"\n  URI: {uri}\n  (item may be missing, field renamed, or vault inaccessible)"))
}

fn yaml_value(v: &str) -> String {
    if v.contains('\n') {
        let escaped = v
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n");
        format!("\"{escaped}\\n\"")
    } else {
        format!("'{}'", v.replace('\'', "''"))
    }
}

fn run(args: &[String]) -> i32 {
    if args == ["--help"] || args == ["-h"] {
        print!("{USAGE}");
        return 0;
    }
    if !args.is_empty() {
        eprintln!(
            "{PREFIX}: error: takes no arguments (got \"{}\")\n  run --help for usage",
            args[0]
        );
        return 1;
    }
    let root = match output("git", &["rev-parse", "--show-toplevel"]) {
        Ok(v) => PathBuf::from(String::from_utf8_lossy(&v).trim()),
        Err(()) => {
            eprintln!(
                "{PREFIX}: error: not inside a git working tree\n  invoke from within the fabro-lima-vm repository"
            );
            return 1;
        }
    };
    let dest = root.join(DEST_REL);
    let secrets = root.join("secrets");
    if !secrets.is_dir() {
        eprintln!("{PREFIX}: error: secrets directory unavailable");
        return 1;
    }
    if output("op", &["vault", "list", "--format", "json"]).is_err() {
        eprintln!(
            "{PREFIX}: error: 1Password CLI not authenticated\n  run \"op signin\" and retry"
        );
        return 2;
    }
    let temp = match tempdir(&secrets) {
        Ok(t) => t,
        Err(_) => {
            eprintln!("{PREFIX}: error: could not create secrets tempdir");
            return 1;
        }
    };
    let age_key = temp.0.join("age.key");
    match read_uri(KEY_URI, "host age key") {
        Ok(k) => {
            if fs::write(&age_key, k).is_err()
                || fs::set_permissions(&age_key, fs::Permissions::from_mode(0o600)).is_err()
            {
                eprintln!("{PREFIX}: error: could not securely write host age key");
                return 3;
            }
        }
        Err(_) => {
            eprintln!(
                "{PREFIX}: error: failed to resolve the host age key\n  URI: {KEY_URI}\n  (item missing, vault renamed, or note emptied)"
            );
            return 3;
        }
    }
    let age = fs::read_to_string(&age_key).unwrap_or_default();
    if !age.lines().any(|l| l.starts_with("AGE-SECRET-KEY-")) {
        eprintln!(
            "{PREFIX}: error: the 1Password element under\n  {KEY_URI} is not a well-formed age key file"
        );
        return 3;
    }
    let eval_err = temp.0.join("eval-err");
    let manifest = match eval(
        &root,
        "nixosConfigurations.fabro-vm.config.fabro.onePasswordSecrets",
        &eval_err,
    ) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let declarations = match eval(
        &root,
        "nixosConfigurations.fabro-vm.config.sops.secrets",
        &eval_err,
    ) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let Some(map) = manifest.as_object() else {
        eprintln!("{PREFIX}: error: invalid manifest mapping");
        return 1;
    };
    let mut values = BTreeMap::new();
    let mut uri_values: BTreeMap<String, String> = BTreeMap::new();
    for (key, uri) in map {
        let Some(uri) = uri.as_str() else {
            eprintln!("{PREFIX}: error: invalid URI for \"{key}\"");
            return 1;
        };
        let value = if let Some(v) = uri_values.get(uri) {
            v.clone()
        } else {
            match read_uri(uri, key) {
                Ok(v) => {
                    uri_values.insert(uri.to_owned(), v.clone());
                    v
                }
                Err(e) => {
                    eprintln!("{e}");
                    return 3;
                }
            }
        };
        values.insert(key.clone(), value);
    }
    for (key, value) in &values {
        if value.contains('\0') {
            eprintln!(
                "{PREFIX}: error: 1Password value for \"{key}\" contains unsupported NUL bytes"
            );
            return 3;
        }
    }
    for (index, key) in values
        .keys()
        .cloned()
        .collect::<Vec<_>>()
        .iter()
        .enumerate()
    {
        if !values[key].contains('\n') {
            continue;
        }
        let uri = map[key].as_str().unwrap_or_default();
        let mut value = values[key].replace('\r', "");
        if !value.contains(OPENSSH_PRIVATE_KEY_HEADER) {
            let separator = if uri.contains('?') { "&" } else { "?" };
            if let Ok(converted) = read_uri(&format!("{uri}{separator}ssh-format=openssh"), key)
                && converted.contains(OPENSSH_PRIVATE_KEY_HEADER)
            {
                value = converted.replace('\r', "");
            }
        }
        let key_file = temp.0.join(format!("ssh-{index}.key"));
        if fs::write(&key_file, format!("{value}\n")).is_err()
            || fs::set_permissions(&key_file, fs::Permissions::from_mode(0o600)).is_err()
        {
            eprintln!("{PREFIX}: error: could not securely validate SSH key");
            return 3;
        }
        let valid = value.lines().next() == Some(OPENSSH_PRIVATE_KEY_HEADER)
            && Command::new("ssh-keygen")
                .args(["-y", "-f"])
                .arg(&key_file)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
        let _ = fs::remove_file(&key_file);
        if !valid {
            eprintln!(
                "{PREFIX}: error: {key} is not a valid OpenSSH private key\n  Ensure its 1Password reference includes ?ssh-format=openssh"
            );
            return 3;
        }
        values.insert(key.clone(), value);
    }
    let declarations = declarations.as_object().cloned().unwrap_or_default();
    let mut declared = BTreeSet::new();
    for (key, item) in &declarations {
        if item
            .get("sopsFile")
            .and_then(Value::as_str)
            .and_then(|p| Path::new(p).file_name())
            .is_some_and(|n| n == "fabro-vm.yaml")
        {
            declared.insert(key.clone());
        }
    }
    let carry: Vec<_> = declared
        .iter()
        .filter(|k| !values.contains_key(*k))
        .cloned()
        .collect();
    let mut carried = BTreeMap::new();
    if !carry.is_empty() && dest.is_file() {
        let result = Command::new(SOPS_BIN)
            .args(["-d", "--output-type", "yaml"])
            .arg(&dest)
            .env("SOPS_AGE_KEY_FILE", &age_key)
            .stderr(Stdio::null())
            .output();
        let Ok(o) = result else {
            eprintln!("{PREFIX}: error: could not decrypt prior {DEST_REL}");
            return 4;
        };
        if !o.status.success() {
            eprintln!("{PREFIX}: error: could not decrypt prior {DEST_REL}");
            return 4;
        }
        let text = String::from_utf8_lossy(&o.stdout);
        for line in text.lines() {
            if line.starts_with("sops:") {
                break;
            }
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once(": ")
                && carry.iter().any(|c| c == k)
            {
                carried.insert(k.to_owned(), v.to_owned());
            }
        }
    }
    let missing: Vec<_> = declared
        .iter()
        .filter(|k| !values.contains_key(*k) && !carried.contains_key(*k))
        .cloned()
        .collect();
    if !missing.is_empty() {
        eprintln!(
            "{PREFIX}: error: this sync would drop declared secret(s): {}",
            missing.join(", ")
        );
        return 5;
    }
    let mut plain = String::new();
    for (key, value) in &values {
        plain.push_str(&format!("{key}: {}\n", yaml_value(value)));
    }
    for (key, value) in &carried {
        plain.push_str(&format!("{key}: {value}\n"));
    }
    let tmpfile = temp.0.join("fabro-vm.yaml");
    let write = (|| -> std::io::Result<()> {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmpfile)?;
        f.write_all(plain.as_bytes())
    })();
    if write.is_err() {
        eprintln!("{PREFIX}: error: could not write temporary store");
        return 4;
    }
    let status = Command::new(SOPS_BIN)
        .args(["--config"])
        .arg(root.join(".sops.yaml"))
        .args([
            "--filename-override",
            DEST_REL,
            "--input-type",
            "yaml",
            "--output-type",
            "yaml",
            "--encrypt",
            "--in-place",
        ])
        .arg(&tmpfile)
        .env("SOPS_AGE_KEY_FILE", &age_key)
        .status();
    if !status.is_ok_and(|s| s.success()) {
        eprintln!("{PREFIX}: error: sops encryption failed");
        return 4;
    }
    if fs::rename(&tmpfile, &dest).is_err() {
        eprintln!("{PREFIX}: error: could not atomically replace {DEST_REL}");
        return 4;
    }
    println!(
        "{PREFIX}: wrote {} entries to {DEST_REL}\n  (synced from 1Password: {}, carried from prior store: {})",
        values.len() + carried.len(),
        values.len(),
        carried.len()
    );
    0
}

fn main() {
    std::process::exit(run(&env::args().skip(1).collect::<Vec<_>>()));
}
