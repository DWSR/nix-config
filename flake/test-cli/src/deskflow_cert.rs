use regex::Regex;
use std::env;
use std::fs::{self, DirBuilder, File};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const KEY_BITS: &str = "4096";
const CERT_DAYS: &str = "3650";
const CERT_CN: &str = "Deskflow";

const USAGE: &str = "usage: nix-config deskflow-generate-cert <host-role> [--force]

  <host-role>  the sops-nix host role this cert belongs to (personal). Must match an
               `&host_<role>` age recipient anchor in
               .sops.yaml and the per-host darwinConfiguration. Run this on
               that host from a nix-config checkout.
  --force      ROTATE an existing identity: changes the fingerprint and breaks
               trust on every peer until each one is updated.";

fn usage() {
    eprintln!("{USAGE}");
}

pub fn main(args: &[String]) -> i32 {
    let mut host_role: Option<String> = None;
    let mut force = false;
    for arg in args {
        match arg.as_str() {
            "--force" => force = true,
            "-h" | "--help" => {
                usage();
                return 0;
            }
            value if value.starts_with('-') => {
                usage();
                eprintln!("error: unknown flag: {value}");
                return 1;
            }
            value => {
                if host_role.is_some() {
                    usage();
                    eprintln!("error: unexpected extra argument: {value}");
                    return 1;
                }
                host_role = Some(value.to_string());
            }
        }
    }
    let Some(host_role) = host_role else {
        usage();
        eprintln!("error: missing required <host-role> argument");
        return 1;
    };
    match execute(&host_role, force) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
    }
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path)
        .map(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

fn command_exists(name: &str) -> bool {
    env::var_os("PATH")
        .map(|path| env::split_paths(&path).any(|dir| is_executable(&dir.join(name))))
        .unwrap_or(false)
}

fn require_command(name: &str, hint: &str) -> Result<(), String> {
    if command_exists(name) {
        return Ok(());
    }
    if hint.is_empty() {
        Err(format!("{name} not found"))
    } else {
        Err(format!("{name} not found (try: {hint})"))
    }
}

fn capture(program: &str, args: &[&str], cwd: &Path) -> Result<Output, String> {
    Command::new(program)
        .args(args)
        .current_dir(cwd)
        .output()
        .map_err(|error| format!("failed to run {program}: {error}"))
}

fn capture_checked(program: &str, args: &[&str], cwd: &Path) -> Result<Output, String> {
    let output = capture(program, args, cwd)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("{program} exited with {}", output.status)
        };
        return Err(detail);
    }
    Ok(output)
}

struct Cleanup {
    tmp: PathBuf,
    target: PathBuf,
    backup: Option<PathBuf>,
    encrypted: bool,
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        if !self.encrypted {
            if let Some(backup) = &self.backup {
                let _ = fs::rename(backup, &self.target)
                    .or_else(|_| fs::copy(backup, &self.target).map(|_| ()));
            } else {
                let _ = fs::remove_file(&self.target);
            }
        }
        let _ = fs::remove_dir_all(&self.tmp);
    }
}

fn temp_dir() -> Result<PathBuf, String> {
    let base = env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let path = base.join(format!(
        "deskflow-generate-cert.{}.{nanos}",
        std::process::id()
    ));
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&path)
        .map_err(|_| "could not create private temporary directory".to_string())?;
    Ok(path)
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = File::create(path)
        .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
    file.write_all(bytes)
        .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("failed to set permissions on {}: {error}", path.display()))?;
    Ok(())
}

fn parse_fingerprint(output: &str) -> Result<String, String> {
    let raw = output
        .lines()
        .next()
        .unwrap_or("")
        .split_once('=')
        .map(|(_, value)| value)
        .unwrap_or(output);
    let fingerprint: String = raw
        .chars()
        .filter(|character| *character != ':')
        .flat_map(char::to_lowercase)
        .collect();
    let fingerprint = fingerprint.trim().to_string();
    if fingerprint.len() != 64 {
        return Err(format!(
            "unexpected fingerprint length ({}); expected 64 hex chars",
            fingerprint.len()
        ));
    }
    Ok(fingerprint)
}

fn execute(host_role: &str, force: bool) -> Result<(), String> {
    require_command("openssl", "nix shell nixpkgs#openssl")?;
    require_command("sops", "nix shell nixpkgs#sops")?;
    require_command("git", "")?;

    let current =
        env::current_dir().map_err(|error| format!("cannot read current directory: {error}"))?;
    let repo_output = capture("git", &["rev-parse", "--show-toplevel"], &current)
        .map_err(|_| "not inside a git work tree".to_string())?;
    if !repo_output.status.success() {
        return Err("not inside a git work tree".to_string());
    }
    let repo_root = PathBuf::from(
        String::from_utf8_lossy(&repo_output.stdout)
            .trim()
            .to_string(),
    );
    let sops_config = repo_root.join(".sops.yaml");
    if !sops_config.is_file() {
        return Err(format!(
            ".sops.yaml not found at repo root ({})",
            repo_root.display()
        ));
    }
    let relative_path = format!("secrets/deskflow-cert.{host_role}.yaml");
    let target_path = repo_root.join(&relative_path);
    if target_path.exists() && !force {
        return Err(format!(
            "{relative_path} already exists. Re-run with --force to ROTATE -- this changes the fingerprint and breaks trust on every peer until they are updated."
        ));
    }

    let sops_text = fs::read_to_string(&sops_config)
        .map_err(|error| format!("cannot read .sops.yaml: {error}"))?;
    let anchor = Regex::new(&format!(r"&host_{}(?:\s|$)", regex::escape(host_role)))
        .map_err(|error| error.to_string())?;
    if !sops_text.lines().any(|line| anchor.is_match(line)) {
        return Err(format!("no '&host_{host_role}' age anchor in .sops.yaml"));
    }

    println!("Host role:       {host_role}");
    println!("Secret file:     {relative_path}");
    println!("Key / validity:  {KEY_BITS}-bit RSA, {CERT_DAYS} days\n");

    let tmp = temp_dir()?;
    let mut cleanup = Cleanup {
        tmp: tmp.clone(),
        target: target_path.clone(),
        backup: None,
        encrypted: false,
    };
    let key_pem = tmp.join("key.pem");
    let cert_pem = tmp.join("cert.pem");
    let deskflow_pem = tmp.join("deskflow.pem");
    let encrypted_pem = tmp.join("secret.enc");

    let openssl = capture_checked(
        "openssl",
        &[
            "req",
            "-x509",
            "-newkey",
            &format!("rsa:{KEY_BITS}"),
            "-nodes",
            "-sha256",
            "-days",
            CERT_DAYS,
            "-subj",
            &format!("/CN={CERT_CN}"),
            "-keyout",
            key_pem.to_str().unwrap_or(""),
            "-out",
            cert_pem.to_str().unwrap_or(""),
        ],
        &repo_root,
    );
    if let Err(error) = openssl {
        return Err(error);
    }

    let mut combined =
        fs::read(&cert_pem).map_err(|error| format!("cannot read certificate: {error}"))?;
    combined
        .extend(fs::read(&key_pem).map_err(|error| format!("cannot read private key: {error}"))?);
    write_private(&deskflow_pem, &combined)?;

    let fingerprint_output = capture_checked(
        "openssl",
        &[
            "x509",
            "-in",
            cert_pem.to_str().unwrap_or(""),
            "-noout",
            "-fingerprint",
            "-sha256",
        ],
        &repo_root,
    )?;
    let fingerprint = parse_fingerprint(&String::from_utf8_lossy(&fingerprint_output.stdout))?;

    if !sops_text.contains(&format!("deskflow-cert.{host_role}.yaml"))
        && !sops_text.contains(&format!("deskflow-cert\\.{host_role}\\.yaml"))
    {
        let mut updated = sops_text.into_bytes();
        if !updated.ends_with(b"\n") {
            updated.push(b'\n');
        }
        let rule = format!(
            "  - path_regex: secrets/deskflow-cert\\.{host_role}\\.yaml$\n    key_groups:\n      - age:\n          - *host_{host_role}\n"
        );
        updated.extend_from_slice(rule.as_bytes());
        fs::write(&sops_config, updated)
            .map_err(|error| format!("cannot update .sops.yaml: {error}"))?;
        println!("Added .sops.yaml creation rule for {relative_path}");
    }

    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    if target_path.exists() {
        let backup = tmp.join("secret.bak");
        fs::copy(&target_path, &backup)
            .map_err(|error| format!("cannot back up existing secret: {error}"))?;
        cleanup.backup = Some(backup);
    }
    write_private(
        &target_path,
        &fs::read(&deskflow_pem).map_err(|error| error.to_string())?,
    )?;

    let sops_output = Command::new("sops")
        .args([
            "--encrypt",
            "--input-type",
            "binary",
            "--output-type",
            "yaml",
        ])
        .arg(&target_path)
        .current_dir(&repo_root)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| format!("failed to run sops: {error}"))?;
    if !sops_output.status.success() {
        let stderr = String::from_utf8_lossy(&sops_output.stderr)
            .trim()
            .to_string();
        return Err(if stderr.is_empty() {
            "sops failed".to_string()
        } else {
            stderr
        });
    }
    fs::write(&encrypted_pem, &sops_output.stdout)
        .map_err(|error| format!("cannot write encrypted secret: {error}"))?;
    fs::rename(&encrypted_pem, &target_path)
        .or_else(|_| fs::copy(&encrypted_pem, &target_path).map(|_| ()))
        .map_err(|error| format!("cannot install encrypted secret: {error}"))?;
    fs::set_permissions(&target_path, fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("cannot set secret permissions: {error}"))?;
    cleanup.encrypted = true;

    capture_checked("git", &["add", &relative_path, ".sops.yaml"], &repo_root)?;
    let message = format!(
        "chore(deskflow): add sops-encrypted {KEY_BITS}-bit TLS cert ({host_role})\n\nSelf-signed Deskflow identity certificate for the {host_role} host, encrypted\nto its age recipient. Certificate SHA-256 fingerprint:\n  {fingerprint}"
    );
    capture_checked("git", &["commit", "-m", &message], &repo_root)?;
    let branch_output = capture_checked("git", &["rev-parse", "--abbrev-ref", "HEAD"], &repo_root)?;
    let branch = String::from_utf8_lossy(&branch_output.stdout)
        .trim()
        .to_string();

    println!("\nCommitted {relative_path} (encrypted) on branch {branch}.");
    println!("Push so the {host_role} host and reviewers can pull it:  git push\n");
    println!("==============================================================================");
    println!("Certificate SHA-256 fingerprint");
    println!("==============================================================================");
    println!("  {fingerprint}\n");
    println!("Add this to EVERY OTHER host that must trust this one (its Deskflow config):\n");
    println!("  home.deskflow.tls.trustedFingerprints = [ \"{fingerprint}\" ];\n");
    println!(
        "(Deskflow records it as  v2:sha256:{fingerprint}  in tls/trusted-{{servers,clients}}.)"
    );
    println!("Sanity check: confirm it matches Deskflow's GUI \"Local Fingerprint (SHA256)\".\n");
    println!("------------------------------------------------------------------------------");
    println!("Wiring for THIS ({host_role}) host -- apply once the deskflow-config module is");
    println!("implemented. The secret is declared at the SYSTEM level because sops-nix's");
    println!("home-manager module is broken on darwin:\n");
    println!("  # configurations/{host_role}/default.nix  (nix-darwin system module)");
    println!("  sops.secrets.\"deskflow-cert\" = {{");
    println!("    sopsFile = ../../{relative_path};");
    println!("    # The PEM is the 'data' key of a sops YAML envelope (see --output-type yaml");
    println!("    # below). Read it as YAML and extract that key. Do NOT use format=\"binary\":");
    println!("    # sops-nix's binary store expects a JSON envelope and fails to parse the YAML.");
    println!("    format   = \"yaml\";");
    println!("    key      = \"data\";");
    println!("    owner    = username;   # so the user-run Deskflow process can read it");
    println!("    mode     = \"0400\";");
    println!("  }};\n");
    println!("  # the host's home-manager deskflow enablement (osConfig bridges system -> HM)");
    println!("  home.deskflow.tls = {{");
    println!("    certificateFile = osConfig.sops.secrets.\"deskflow-cert\".path;");
    println!("    keySize         = {KEY_BITS};");
    println!("  }};");
    println!("==============================================================================");
    Ok(())
}
