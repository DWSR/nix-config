use serde_json::Value;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SOPS_BIN: &str = match option_env!("MCP_SYNC_SOPS_BIN") {
    Some(path) => path,
    None => "sops",
};
const USAGE: &str = "mcp-sync-from-1password - refresh per-host encrypted MCP secrets from 1Password.\n\nUsage:\n  mcp-sync-from-1password <host>\n\nArguments:\n  host    personal\n\nEnvironment:\n  MCP_SYNC_USERNAME    Override `id -un` for home-manager user lookup.\n\nExit codes:\n  0    success\n  1    invalid host name (or invocation outside a git working tree)\n  2    1Password CLI not authenticated (run `op signin`)\n  3    1Password URI not resolvable (item missing or field renamed)\n  4    sops encryption failed\n\nBehavior:\n  Replaces secrets/Brandons-MacBook-Pro.yaml with the 1Password-backed entries\n  (home.mcp.keychainSecrets + gh-token) plus every SYSTEM-declared\n  sops entry in that file the sync does not manage. Those values are\n  carried from the prior store; missing or undecryptable prior stores\n  fail closed rather than dropping them.\n  Entries removed from keychainSecrets stay dropped — carry-forward\n  only preserves keys the sync never manages.\n";
const DEST_REL: &str = "secrets/Brandons-MacBook-Pro.yaml";

fn command(program: &str, args: &[&str]) -> Result<Vec<u8>, ()> {
    let output = Command::new(program).args(args).output().map_err(|_| ())?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(())
    }
}

fn eval(expr: &str, err_path: &Path, context: &str) -> Result<Value, String> {
    let output = Command::new("nix")
        .args(["eval", "--json", expr])
        .stderr(Stdio::from(
            fs::File::create(err_path).map_err(|e| e.to_string())?,
        ))
        .output()
        .map_err(|_| format!("mcp-sync-from-1password: error: failed to evaluate {context}"))?;
    if !output.status.success() {
        let detail = fs::read_to_string(err_path).unwrap_or_default();
        return Err(format!(
            "mcp-sync-from-1password: error: failed to evaluate {context}{}",
            if detail.is_empty() {
                String::new()
            } else {
                format!(
                    "\n{}",
                    detail
                        .lines()
                        .map(|line| format!("  {line}"))
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            }
        ));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|_| format!("mcp-sync-from-1password: error: invalid JSON evaluating {context}"))
}

fn read_uri(uri: &str, key: &str) -> Result<String, String> {
    let output = Command::new("op")
        .args(["read", "--no-newline", uri])
        .stderr(Stdio::null())
        .output()
        .map_err(|_| ())
        .and_then(|out| if out.status.success() { Ok(out.stdout) } else { Err(()) })
        .map_err(|_| format!("mcp-sync-from-1password: error: failed to resolve 1Password URI for \"{key}\"\n  URI: {uri}\n  (item may be missing, field renamed, or vault inaccessible)"))?;
    String::from_utf8(output).map_err(|_| format!("mcp-sync-from-1password: error: failed to resolve 1Password URI for \"{key}\"\n  URI: {uri}\n  (item may be missing, field renamed, or vault inaccessible)"))
}

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn tempdir(parent: &Path) -> Result<TempDir, String> {
    for n in 0..1000 {
        let path = parent.join(format!(".sync-{}-{n}", std::process::id()));
        match fs::DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => return Ok(TempDir(path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("could not create secrets tempdir".into())
}

fn yaml_quote(value: &str) -> Result<String, String> {
    if value.contains('\n') || value.contains('\r') || value.contains('\0') {
        return Err("1Password values must be single-line printable strings".into());
    }
    Ok(format!("'{}'", value.replace('\'', "''")))
}

fn run(args: &[String]) -> i32 {
    let host = args.first().map(String::as_str).unwrap_or("");
    if matches!(host, "--help" | "-h") {
        print!("{USAGE}");
        return 0;
    }
    if host != "personal" || args.len() != 1 {
        eprintln!("mcp-sync-from-1password: error: expected host \"personal\", got \"{host}\"");
        eprintln!("  run --help for usage");
        return 1;
    }
    if command("op", &["whoami"]).is_err() {
        eprintln!(
            "mcp-sync-from-1password: error: 1Password CLI not authenticated\n  1Password authentication required; run \"op signin\""
        );
        return 2;
    }
    let root = match command("git", &["rev-parse", "--show-toplevel"]) {
        Ok(bytes) => PathBuf::from(String::from_utf8_lossy(&bytes).trim()),
        Err(()) => {
            eprintln!(
                "mcp-sync-from-1password: error: not inside a git working tree\n  invoke from within the nix-config repository"
            );
            return 1;
        }
    };
    let secrets_dir = root.join("secrets");
    if !secrets_dir.is_dir() {
        eprintln!(
            "mcp-sync-from-1password: error: {} does not exist",
            secrets_dir.display()
        );
        return 1;
    }
    let dest = root.join(DEST_REL);
    let username = env::var("MCP_SYNC_USERNAME")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            command("id", &["-un"])
                .map(|b| String::from_utf8_lossy(&b).trim().to_owned())
                .unwrap_or_default()
        });
    let hm = format!(
        ".#darwinConfigurations.Brandons-MacBook-Pro.config.home-manager.users.{username}.home.mcp"
    );
    let sys = ".#darwinConfigurations.Brandons-MacBook-Pro.config";
    let temp = match tempdir(&secrets_dir) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("mcp-sync-from-1password: error: {e}");
            return 1;
        }
    };
    let eval_err = temp.0.join("eval-err");
    let keys_json = match eval(
        &format!("{hm}.keychainSecrets"),
        &eval_err,
        &format!("{hm}.keychainSecrets"),
    ) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let Some(key_map) = keys_json.as_object() else {
        eprintln!("mcp-sync-from-1password: error: invalid keychainSecrets mapping");
        return 1;
    };
    let gh_json = match eval(
        &format!("{hm}.ghAuthToken"),
        &eval_err,
        &format!("{hm}.ghAuthToken"),
    ) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let mut values = BTreeMap::new();
    for (key, uri) in key_map {
        let Some(uri) = uri.as_str() else {
            eprintln!("mcp-sync-from-1password: error: invalid URI for \"{key}\"");
            return 1;
        };
        match read_uri(uri, key) {
            Ok(value) => {
                values.insert(key.clone(), value);
            }
            Err(e) => {
                eprintln!("{e}");
                return 3;
            }
        }
    }
    let gh = if gh_json.is_null() {
        None
    } else if let Some(uri) = gh_json.as_str() {
        match read_uri(uri, "gh-token") {
            Ok(v) => Some(v),
            Err(e) => {
                eprintln!("{e}");
                return 3;
            }
        }
    } else {
        eprintln!("mcp-sync-from-1password: error: invalid ghAuthToken URI");
        return 1;
    };
    let sops_json = match eval(
        &format!("{sys}.sops.secrets"),
        &eval_err,
        &format!("{sys}.sops.secrets"),
    ) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let mut carry = Vec::new();
    if let Some(map) = sops_json.as_object() {
        for (key, entry) in map {
            if key == "gh-token" || values.contains_key(key) {
                continue;
            }
            if entry
                .get("sopsFile")
                .and_then(Value::as_str)
                .and_then(|p| Path::new(p).file_name())
                .is_some_and(|n| n == "Brandons-MacBook-Pro.yaml")
            {
                carry.push(key.clone());
            }
        }
    }
    carry.sort();
    let mut carried = BTreeMap::new();
    if !carry.is_empty() {
        if !fs::metadata(&dest).map(|m| m.len() > 0).unwrap_or(false) {
            eprintln!(
                "mcp-sync-from-1password: error: prior host SOPS store is missing or empty at {DEST_REL}; refusing to drop declared entries"
            );
            return 4;
        }
        let result = Command::new("sudo")
            .arg("SOPS_AGE_KEY_FILE=/var/lib/sops-nix/key.txt")
            .arg(SOPS_BIN)
            .args(["-d", "--output-type", "json"])
            .arg(&dest)
            .stderr(Stdio::null())
            .output();
        let prior = match result {
            Ok(o) if o.status.success() && !o.stdout.is_empty() => {
                match serde_json::from_slice::<Value>(&o.stdout) {
                    Ok(v) => v,
                    Err(_) => {
                        eprintln!(
                            "mcp-sync-from-1password: error: could not decrypt prior {DEST_REL}; refusing to drop declared entries\n  The decrypt runs via sudo with SOPS_AGE_KEY_FILE=/var/lib/sops-nix/key.txt\n  (same pattern as mcp-verify-secrets). Accept the sudo prompt and retry."
                        );
                        return 4;
                    }
                }
            }
            _ => {
                eprintln!(
                    "mcp-sync-from-1password: error: could not decrypt prior {DEST_REL}; refusing to drop declared entries\n  The decrypt runs via sudo with SOPS_AGE_KEY_FILE=/var/lib/sops-nix/key.txt\n  (same pattern as mcp-verify-secrets). Accept the sudo prompt and retry."
                );
                return 4;
            }
        };
        let Some(prior) = prior.as_object() else {
            eprintln!(
                "mcp-sync-from-1password: error: prior {DEST_REL} decrypted empty; refusing to drop declared entries"
            );
            return 4;
        };
        let missing: Vec<_> = carry
            .iter()
            .filter(|k| prior.get(*k).is_none())
            .cloned()
            .collect();
        if !missing.is_empty() {
            eprintln!(
                "mcp-sync-from-1password: error: prior {DEST_REL} is missing declared entries: {}\n  refusing to write a host store with missing system secrets",
                missing.join(",")
            );
            return 4;
        }
        for key in carry {
            carried.insert(key.clone(), prior[&key].clone());
        }
        if !carried.is_empty() {
            eprintln!(
                "mcp-sync-from-1password: carried {} entry {} from prior {DEST_REL}",
                carried.len(),
                carried.keys().cloned().collect::<Vec<_>>().join(",")
            );
        }
    }
    let mut plaintext = String::new();
    for (key, value) in &values {
        match yaml_quote(value) {
            Ok(v) => plaintext.push_str(&format!("{key}: {v}\n")),
            Err(e) => {
                eprintln!("mcp-sync-from-1password: error: {e}");
                return 1;
            }
        }
    }
    if let Some(value) = &gh {
        match yaml_quote(value) {
            Ok(v) => plaintext.push_str(&format!("gh-token: {v}\n")),
            Err(e) => {
                eprintln!("mcp-sync-from-1password: error: {e}");
                return 1;
            }
        }
    }
    for (key, value) in &carried {
        plaintext.push_str(&format!("{key}: {}\n", value));
    }
    let tmpfile = temp.0.join("Brandons-MacBook-Pro.yaml");
    let write_result = (|| {
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmpfile)?;
        file.write_all(plaintext.as_bytes())
    })();
    if let Err(e) = write_result {
        eprintln!("mcp-sync-from-1password: error: {e}");
        return 4;
    }
    let encrypted = Command::new("sops")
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
        .status();
    if !encrypted.is_ok_and(|s| s.success()) {
        eprintln!("mcp-sync-from-1password: error: sops encryption failed");
        return 4;
    }
    if let Err(e) = fs::rename(&tmpfile, &dest) {
        eprintln!("mcp-sync-from-1password: error: {e}");
        return 4;
    }
    println!(
        "mcp-sync-from-1password: wrote {} entries to {DEST_REL}",
        values.len() + usize::from(gh.is_some()) + carried.len()
    );
    0
}

fn main() {
    std::process::exit(run(&env::args().skip(1).collect::<Vec<_>>()));
}
