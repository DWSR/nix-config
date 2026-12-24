use serde_json::Value;
use std::collections::BTreeSet;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

const USAGE: &str = "mcp-secrets-activate - bridge sops-decrypted MCP secrets into macOS Keychain.\n\nUsage:\n  mcp-secrets-activate <username> <manifest-path>\n\nManifest schema:\n  {\"keychainSecrets\": [\"mcp-github-token\", \"sqlite-backup-*\", ...],\n   \"ghAuthToken\": true|false,\n   \"nixAccessTokenSecret\": \"mcp-github-token\"|null}\n";

#[derive(Debug)]
struct Manifest {
    secrets: Vec<String>,
    gh_auth_token: bool,
    nix_token: Option<String>,
}

fn parse_manifest(path: &Path) -> Result<Manifest, String> {
    let bytes = fs::read(path).map_err(|_| format!("manifest not found at {}", path.display()))?;
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| format!("failed to parse manifest at {}", path.display()))?;
    let object = value
        .as_object()
        .ok_or_else(|| "manifest must be an object".to_owned())?;
    let gh_auth_token = object
        .get("ghAuthToken")
        .and_then(Value::as_bool)
        .ok_or_else(|| {
            format!(
                ".ghAuthToken must be boolean, got \"{}\"",
                object
                    .get("ghAuthToken")
                    .map_or("null".into(), Value::to_string)
            )
        })?;
    let secrets = object
        .get("keychainSecrets")
        .and_then(Value::as_array)
        .ok_or_else(|| ".keychainSecrets must be an array".to_owned())?
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or_else(|| ".keychainSecrets entries must be strings".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let nix_token = match object.get("nixAccessTokenSecret") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(_) => return Err(".nixAccessTokenSecret must be a string or null".into()),
    };
    Ok(Manifest {
        secrets,
        gh_auth_token,
        nix_token,
    })
}

fn route(name: &str) -> &'static str {
    if name.starts_with("sqlite-backup-") {
        "nix-config-secrets"
    } else {
        "mcpproxy"
    }
}

trait Commands {
    fn run(&mut self, program: &str, args: &[&str], input: Option<&[u8]>) -> bool;
    fn sha256(&mut self, bytes: &[u8]) -> Option<String>;
}

struct SystemCommands;

impl Commands for SystemCommands {
    fn run(&mut self, program: &str, args: &[&str], input: Option<&[u8]>) -> bool {
        run_command(program, args, input)
    }

    fn sha256(&mut self, bytes: &[u8]) -> Option<String> {
        sha256(bytes)
    }
}

fn run_command(program: &str, args: &[&str], input: Option<&[u8]>) -> bool {
    let mut cmd = Command::new(program);
    cmd.args(args).stdout(Stdio::null()).stderr(Stdio::null());
    if input.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    match cmd.spawn() {
        Ok(mut child) => {
            if let Some(bytes) = input
                && child
                    .stdin
                    .take()
                    .is_some_and(|mut stdin| stdin.write_all(bytes).is_err())
            {
                return false;
            }
            child.wait().is_ok_and(|s| s.success())
        }
        Err(_) => false,
    }
}

fn sudo(commands: &mut impl Commands, username: &str, args: &[&str], input: Option<&[u8]>) -> bool {
    let mut full = vec!["-u", username, "-H"];
    full.extend_from_slice(args);
    commands.run("sudo", &full, input)
}

fn atomic_write(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("missing parent"))?;
    let tmp = parent.join(format!(
        ".mcp-activate-{}-{}",
        std::process::id(),
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&tmp, path)?;
    Ok(())
}

fn sha256(bytes: &[u8]) -> Option<String> {
    let mut child = Command::new("sha256sum")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    child.stdin.take()?.write_all(bytes).ok()?;
    let output = child.wait_with_output().ok()?;
    output.status.success().then(|| {
        String::from_utf8_lossy(&output.stdout)
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_owned()
    })
}

fn read_registry(path: &Path) -> BTreeSet<String> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

struct ActivationPaths<'a> {
    secrets_root: &'a Path,
    registry_dir: &'a Path,
    keychain: &'a str,
    nix_dir: &'a Path,
}

fn execute(
    commands: &mut impl Commands,
    username: &str,
    manifest: &Manifest,
    paths: &ActivationPaths<'_>,
    retry_delay: Duration,
) -> i32 {
    let ActivationPaths {
        secrets_root,
        registry_dir,
        keychain,
        nix_dir,
    } = *paths;
    // This complete preflight is intentionally before all filesystem or subprocess mutations.
    for name in &manifest.secrets {
        if !secrets_root.join(name).exists() {
            eprintln!(
                "mcp-secrets-activate: error: {}/{} does not exist",
                secrets_root.display(),
                name
            );
            eprintln!(
                "  this usually means sops-nix did not run before this script;\n  check activation log for sops decryption errors."
            );
            return 1;
        }
    }
    if manifest.gh_auth_token && !secrets_root.join("gh-token").exists() {
        eprintln!(
            "mcp-secrets-activate: error: {}/gh-token does not exist (manifest declares ghAuthToken=true)",
            secrets_root.display()
        );
        eprintln!(
            "  this usually means sops-nix did not run before this script;\n  check activation log for sops decryption errors."
        );
        return 1;
    }
    if let Some(name) = &manifest.nix_token
        && !secrets_root.join(name).exists()
    {
        eprintln!(
            "mcp-secrets-activate: error: {}/{} does not exist (manifest declares nixAccessTokenSecret)",
            secrets_root.display(),
            name
        );
        return 1;
    }

    let registry = registry_dir.join("installed-services");
    let gh_flag = registry_dir.join("gh-token-installed");
    let gh_hash = registry_dir.join("gh-token-hash");
    if fs::create_dir_all(registry_dir).is_err()
        || fs::set_permissions(registry_dir, fs::Permissions::from_mode(0o700)).is_err()
    {
        return 4;
    }

    for name in &manifest.secrets {
        let mut value = Vec::new();
        if fs::File::open(secrets_root.join(name))
            .and_then(|mut f| f.read_to_end(&mut value))
            .is_err()
        {
            return 2;
        }
        while value.last() == Some(&b'\n') {
            value.pop();
        }
        let service = route(name);
        let mut ok = false;
        for attempt in 0..15 {
            if sudo(
                commands,
                username,
                &[
                    "/usr/bin/security",
                    "add-generic-password",
                    "-U",
                    "-s",
                    service,
                    "-a",
                    name,
                    "-w",
                    keychain,
                ],
                Some(&value),
            ) {
                ok = true;
                break;
            }
            if attempt < 14 {
                thread::sleep(retry_delay);
            }
        }
        if !ok {
            eprintln!(
                "mcp-secrets-activate: error: failed to add Keychain entry {service}/{name}\n  unlock the login keychain in the target GUI session and rerun darwin-rebuild switch."
            );
            return 2;
        }
        eprintln!("mcp-secrets: add-or-update {service}/{name}");
    }

    if manifest.gh_auth_token {
        let mut token = Vec::new();
        if fs::File::open(secrets_root.join("gh-token"))
            .and_then(|mut f| f.read_to_end(&mut token))
            .is_err()
        {
            return 3;
        }
        let Some(current_hash) = commands.sha256(&token) else {
            return 3;
        };
        let previous_hash = fs::read_to_string(&gh_hash).unwrap_or_default();
        if current_hash == previous_hash.trim_end()
            && sudo(
                commands,
                username,
                &["gh", "auth", "status", "--hostname", "github.com"],
                None,
            )
        {
            eprintln!("mcp-secrets: skip gh-login no work needed");
        } else {
            if !sudo(
                commands,
                username,
                &[
                    "gh",
                    "auth",
                    "login",
                    "--with-token",
                    "--hostname",
                    "github.com",
                ],
                Some(&token),
            ) {
                eprintln!("mcp-secrets-activate: error: gh auth login failed");
                return 3;
            }
            if atomic_write(&gh_hash, format!("{current_hash}\n").as_bytes(), 0o600).is_err() {
                eprintln!(
                    "mcp-secrets-activate: error: failed to update gh-token hash at {}",
                    gh_hash.display()
                );
                return 4;
            }
            let _ = fs::set_permissions(&gh_hash, fs::Permissions::from_mode(0o600));
            if OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&gh_flag)
                .is_err()
            {
                return 4;
            }
            eprintln!("mcp-secrets: gh login");
        }
    } else if gh_flag.is_file() {
        if !sudo(
            commands,
            username,
            &["gh", "auth", "logout", "--hostname", "github.com"],
            None,
        ) {
            eprintln!("mcp-secrets-activate: warning: gh auth logout failed (proceeding)");
        }
        let _ = fs::remove_file(&gh_flag);
        let _ = fs::remove_file(&gh_hash);
        eprintln!("mcp-secrets: gh logout");
    }

    if let Some(name) = &manifest.nix_token {
        let token = match fs::read(secrets_root.join(name)) {
            Ok(v) => v,
            Err(_) => return 2,
        };
        let path = nix_dir.join("github-access-token.conf");
        if fs::create_dir_all(nix_dir).is_err() {
            eprintln!(
                "mcp-secrets-activate: error: failed to create {}",
                nix_dir.display()
            );
            return 2;
        }
        let mut content = format!(
            "# Managed by mcp-secrets-activate (nix-config sops bridge). Do not edit.\n# Rendered from sops secret '{name}' on each darwin-rebuild switch.\naccess-tokens = github.com="
        );
        let mut token = token;
        while token.last() == Some(&b'\n') {
            token.pop();
        }
        content.push_str(&String::from_utf8_lossy(&token));
        if !content.ends_with('\n') {
            content.push('\n');
        }
        let tmp = nix_dir.join(format!(".github-access-token.{}", std::process::id()));
        let written = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
            .and_then(|mut file| file.write_all(content.as_bytes()));
        if written.is_err()
            || !commands.run(
                "chown",
                &[&format!("{username}:staff"), tmp.to_str().unwrap_or("")],
                None,
            )
            || fs::rename(&tmp, &path).is_err()
        {
            let _ = fs::remove_file(tmp);
            eprintln!(
                "mcp-secrets-activate: error: failed to install {}",
                path.display()
            );
            return 2;
        }
        eprintln!("mcp-secrets: nix-access-token {}", path.display());
    }

    let current: BTreeSet<String> = manifest.secrets.iter().cloned().collect();
    let previous = read_registry(&registry);
    for name in &previous {
        if sudo(
            commands,
            username,
            &[
                "/usr/bin/security",
                "delete-generic-password",
                "-s",
                name,
                "-a",
                "mcp-hub",
                keychain,
            ],
            None,
        ) {
            eprintln!("mcp-secrets: remove-legacy {name}/mcp-hub");
        }
    }
    for name in previous.difference(&current) {
        let service = route(name);
        let _ = sudo(
            commands,
            username,
            &[
                "/usr/bin/security",
                "delete-generic-password",
                "-s",
                service,
                "-a",
                name,
                keychain,
            ],
            None,
        );
        eprintln!("mcp-secrets: remove {service}/{name}");
    }
    let mut contents = current.iter().cloned().collect::<Vec<_>>().join("\n");
    contents.push('\n');
    if atomic_write(&registry, contents.as_bytes(), 0o600).is_err() {
        eprintln!(
            "mcp-secrets-activate: error: failed to update registry at {}",
            registry.display()
        );
        return 4;
    }
    let _ = fs::set_permissions(&registry, fs::Permissions::from_mode(0o600));
    0
}

fn run(args: &[String]) -> i32 {
    if args.first().is_some_and(|a| a == "--help" || a == "-h") {
        print!("{USAGE}");
        return 0;
    }
    if args.len() != 2 {
        eprintln!(
            "mcp-secrets-activate: error: expected 2 arguments (username, manifest-path), got {}\n  run --help for usage",
            args.len()
        );
        return 1;
    }
    let path = Path::new(&args[1]);
    let manifest = match parse_manifest(path) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("mcp-secrets-activate: error: {e}");
            return 1;
        }
    };
    execute(
        &mut SystemCommands,
        &args[0],
        &manifest,
        &ActivationPaths {
            secrets_root: Path::new("/run/secrets"),
            registry_dir: Path::new("/var/lib/mcp-keychain-sync"),
            keychain: &format!("/Users/{}/Library/Keychains/login.keychain-db", args[0]),
            nix_dir: Path::new("/etc/nix/nix.conf.d"),
        },
        Duration::from_millis(1000),
    )
}

fn main() {
    std::process::exit(run(&env::args().skip(1).collect::<Vec<_>>()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    #[derive(Default)]
    struct FakeCommands {
        calls: Vec<(String, Vec<String>, Option<Vec<u8>>)>,
        results: Vec<bool>,
    }

    impl Commands for FakeCommands {
        fn run(&mut self, program: &str, args: &[&str], input: Option<&[u8]>) -> bool {
            self.calls.push((
                program.into(),
                args.iter().map(|s| (*s).into()).collect(),
                input.map(<[u8]>::to_vec),
            ));
            if self.results.is_empty() {
                true
            } else {
                self.results.remove(0)
            }
        }

        fn sha256(&mut self, bytes: &[u8]) -> Option<String> {
            Some(format!(
                "hash:{}",
                String::from_utf8_lossy(bytes).trim_end_matches('\n')
            ))
        }
    }

    struct Fixture {
        root: std::path::PathBuf,
    }
    impl Fixture {
        fn new() -> Self {
            let root = env::temp_dir().join(format!(
                "mcp-activate-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(root.join("secrets")).unwrap();
            Self { root }
        }
        fn secret(&self, name: &str, value: &[u8]) {
            fs::write(self.root.join("secrets").join(name), value).unwrap();
        }
        fn execute(&self, commands: &mut impl Commands, manifest: &Manifest) -> i32 {
            execute(
                commands,
                "fixture-user",
                manifest,
                &ActivationPaths {
                    secrets_root: &self.root.join("secrets"),
                    registry_dir: &self.root.join("registry"),
                    keychain: "fixture-keychain",
                    nix_dir: &self.root.join("nix-conf"),
                },
                Duration::ZERO,
            )
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn manifest(secrets: &[&str], gh_auth_token: bool, nix_token: Option<&str>) -> Manifest {
        Manifest {
            secrets: secrets.iter().map(|s| (*s).into()).collect(),
            gh_auth_token,
            nix_token: nix_token.map(str::to_owned),
        }
    }

    #[test]
    fn manifest_validation_and_routing() {
        let fixture = Fixture::new();
        let path = fixture.root.join("manifest.json");
        fs::write(&path, r#"{"keychainSecrets":["api","sqlite-backup-db"],"ghAuthToken":false,"nixAccessTokenSecret":null}"#).unwrap();
        let parsed = parse_manifest(&path).unwrap();
        assert_eq!(parsed.secrets.len(), 2);
        assert!(!parsed.gh_auth_token);
        assert_eq!(route("sqlite-backup-db"), "nix-config-secrets");
        assert_eq!(route("api"), "mcpproxy");
        fs::write(&path, r#"{"keychainSecrets":[],"ghAuthToken":"false"}"#).unwrap();
        assert!(parse_manifest(&path).is_err());
    }

    #[test]
    fn missing_secret_preflight_performs_no_mutations_or_commands() {
        let fixture = Fixture::new();
        let mut commands = FakeCommands::default();
        assert_eq!(
            fixture.execute(&mut commands, &manifest(&["missing"], false, None)),
            1
        );
        assert!(commands.calls.is_empty());
        assert!(!fixture.root.join("registry").exists());
    }

    #[test]
    fn keychain_routes_secret_through_stdin_and_cleans_only_registered_entries() {
        let fixture = Fixture::new();
        fixture.secret("api", b"secret-value\n");
        fs::create_dir_all(fixture.root.join("registry")).unwrap();
        fs::write(
            fixture.root.join("registry/installed-services"),
            "api\nstale\n",
        )
        .unwrap();
        let mut commands = FakeCommands::default();
        assert_eq!(
            fixture.execute(&mut commands, &manifest(&["api"], false, None)),
            0
        );
        let add = commands
            .calls
            .iter()
            .find(|(p, a, _)| p == "sudo" && a.contains(&"add-generic-password".into()))
            .unwrap();
        assert_eq!(add.1.last().map(String::as_str), Some("fixture-keychain"));
        assert!(add.1.contains(&"mcpproxy".into()));
        assert!(add.1.contains(&"api".into()));
        assert_eq!(add.2.as_deref(), Some(b"secret-value".as_slice()));
        assert!(!format!("{:?}", add.1).contains("secret-value"));
        assert!(
            commands
                .calls
                .iter()
                .any(|(_, a, _)| a.contains(&"stale".into()))
        );
        assert!(
            !commands
                .calls
                .iter()
                .any(|(_, a, _)| a.contains(&"unmanaged".into()))
        );
        assert_eq!(
            fs::read_to_string(fixture.root.join("registry/installed-services")).unwrap(),
            "api\n"
        );
    }

    #[test]
    fn gh_token_login_hash_skip_logout_and_failure() {
        let fixture = Fixture::new();
        fixture.secret("gh-token", b"gh-secret\n");
        let mut commands = FakeCommands::default();
        assert_eq!(
            fixture.execute(&mut commands, &manifest(&[], true, None)),
            0
        );
        let login = commands
            .calls
            .iter()
            .find(|(_, a, _)| a.contains(&"login".into()))
            .unwrap();
        assert_eq!(login.2.as_deref(), Some(b"gh-secret\n".as_slice()));
        assert!(!format!("{:?}", login.1).contains("gh-secret"));
        assert_eq!(
            fs::read_to_string(fixture.root.join("registry/gh-token-hash")).unwrap(),
            "hash:gh-secret\n"
        );
        commands.calls.clear();
        assert_eq!(
            fixture.execute(&mut commands, &manifest(&[], true, None)),
            0
        );
        assert!(
            commands
                .calls
                .iter()
                .any(|(_, a, _)| a.contains(&"status".into()))
        );
        assert!(
            !commands
                .calls
                .iter()
                .any(|(_, a, _)| a.contains(&"login".into()))
        );
        assert_eq!(
            fixture.execute(&mut commands, &manifest(&[], false, None)),
            0
        );
        assert!(
            commands
                .calls
                .iter()
                .any(|(_, a, _)| a.contains(&"logout".into()))
        );

        let failed = Fixture::new();
        failed.secret("gh-token", b"failure");
        let mut commands = FakeCommands {
            results: vec![false],
            ..Default::default()
        };
        assert_eq!(failed.execute(&mut commands, &manifest(&[], true, None)), 3);
        assert!(!failed.root.join("registry/gh-token-hash").exists());
    }

    #[test]
    fn nix_token_is_private_and_chowned() {
        let fixture = Fixture::new();
        fixture.secret("nix-token", b"nix-secret\n");
        let mut commands = FakeCommands::default();
        assert_eq!(
            fixture.execute(&mut commands, &manifest(&[], false, Some("nix-token"))),
            0
        );
        let path = fixture.root.join("nix-conf/github-access-token.conf");
        let content = fs::read_to_string(&path).unwrap();
        assert!(content.ends_with("access-tokens = github.com=nix-secret\n"));
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(
            commands
                .calls
                .iter()
                .any(|(p, a, _)| p == "chown" && a[0] == "fixture-user:staff")
        );
    }
}
