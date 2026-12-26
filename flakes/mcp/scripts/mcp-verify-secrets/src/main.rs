use serde_json::Value;
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

const USAGE: &str = "mcp-verify-secrets - verify per-host MCP Keychain entries match the encrypted store.\n\nUsage:\n  mcp-verify-secrets <host>\n\nArguments:\n  host    personal\n\nOutput (per-key, one line each):\n  MATCH    <service>    Keychain value equals decrypted yaml value\n  MISMATCH <service>    Keychain present but value differs\n  MISSING  <service>    Keychain entry not present (or gh not logged in)\n\nExit codes:\n  0    every key MATCH (R8.1 verification gate satisfied)\n  1    invalid host name (or invocation outside a git working tree)\n  2    secrets/Brandons-MacBook-Pro.yaml missing or undecryptable on this host\n  3    one or more keys MISMATCH or MISSING\n";

const SOPS_BIN: &str = match option_env!("MCP_VERIFY_SOPS_BIN") {
    Some(path) => path,
    None => "sops",
};

trait Checks {
    fn decrypt(&mut self, path: &Path) -> Result<Vec<u8>, ()>;
    fn keychain(&mut self, service: &str, name: &str) -> Result<String, ()>;
    fn gh_authenticated(&mut self) -> bool;
}

struct SystemChecks {
    sops: PathBuf,
}

impl Checks for SystemChecks {
    fn decrypt(&mut self, path: &Path) -> Result<Vec<u8>, ()> {
        let output = Command::new("sudo")
            .arg("SOPS_AGE_KEY_FILE=/var/lib/sops-nix/key.txt")
            .arg(&self.sops)
            .args(["-d", "--output-type", "json"])
            .arg(path)
            .output()
            .map_err(|_| ())?;
        if output.status.success() {
            Ok(output.stdout)
        } else {
            Err(())
        }
    }

    fn keychain(&mut self, service: &str, name: &str) -> Result<String, ()> {
        let output = Command::new("/usr/bin/security")
            .args(["find-generic-password", "-s", service, "-a", name, "-w"])
            .output()
            .map_err(|_| ())?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout)
                .trim_end_matches('\n')
                .to_owned())
        } else {
            Err(())
        }
    }

    fn gh_authenticated(&mut self) -> bool {
        Command::new("gh")
            .args(["auth", "status", "--hostname", "github.com"])
            .output()
            .is_ok_and(|output| output.status.success())
    }
}

fn route(name: &str) -> &'static str {
    if name.starts_with("sqlite-backup-") {
        "nix-config-secrets"
    } else {
        "mcpproxy"
    }
}

fn verify(checks: &mut impl Checks, path: &Path) -> Result<(String, usize, usize), String> {
    let plaintext = checks.decrypt(path).map_err(|_| {
        format!("mcp-verify-secrets: error: failed to decrypt {}\n  is /var/lib/sops-nix/key.txt present and valid for this host?\n  (sudo may have been required and not granted)", path.display())
    })?;
    let data: Value = serde_json::from_slice(&plaintext).map_err(|_| {
        format!("mcp-verify-secrets: error: failed to decrypt {}\n  is /var/lib/sops-nix/key.txt present and valid for this host?\n  (sudo may have been required and not granted)", path.display())
    })?;
    let entries = data.as_object().ok_or_else(|| {
        format!(
            "mcp-verify-secrets: error: {} decrypted to an empty mapping",
            path.display()
        )
    })?;
    let entries: Vec<_> = entries
        .iter()
        .filter(|(name, _)| name.as_str() != "sops")
        .collect();
    if entries.is_empty() {
        return Err(format!(
            "mcp-verify-secrets: error: {} decrypted to an empty mapping",
            path.display()
        ));
    }

    let mut output = String::new();
    let (mut mismatches, mut missing) = (0, 0);
    let mut gh_declared = false;
    for (name, expected) in entries {
        let expected = expected
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| expected.to_string());
        if name == "gh-token" {
            gh_declared = true;
        } else {
            match checks.keychain(route(name), name) {
                Ok(actual) if actual == expected => output.push_str(&format!("MATCH    {name}\n")),
                Ok(_) => {
                    output.push_str(&format!("MISMATCH {name}\n"));
                    mismatches += 1;
                }
                Err(()) => {
                    output.push_str(&format!("MISSING  {name}\n"));
                    missing += 1;
                }
            }
        }
    }
    if gh_declared {
        if checks.gh_authenticated() {
            output.push_str("MATCH    gh-token\n");
        } else {
            output.push_str("MISSING  gh-token\n");
            missing += 1;
        }
    }
    Ok((output, mismatches, missing))
}

fn repository_root() -> Result<PathBuf, ()> {
    let output = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .stderr(std::process::Stdio::null())
        .output()
        .map_err(|_| ())?;
    if !output.status.success() {
        return Err(());
    }
    Ok(PathBuf::from(
        String::from_utf8_lossy(&output.stdout).trim(),
    ))
}

fn run(args: &[String]) -> i32 {
    let host = args.first().map(String::as_str).unwrap_or("");
    if matches!(host, "--help" | "-h") {
        print!("{USAGE}");
        return 0;
    }
    if host != "personal" || args.len() != 1 {
        eprintln!("mcp-verify-secrets: error: expected host \"personal\", got \"{host}\"");
        eprintln!("  run --help for usage");
        return 1;
    }
    let root = match repository_root() {
        Ok(root) => root,
        Err(()) => {
            eprintln!(
                "mcp-verify-secrets: error: not inside a git working tree\n  invoke from within the nix-config repository"
            );
            return 1;
        }
    };
    let path = root.join("secrets/Brandons-MacBook-Pro.yaml");
    if !path.is_file() {
        eprintln!(
            "mcp-verify-secrets: error: {} not found\n  run \"nix run .#sync-sops-nix-from-1password -- Brandons-MacBook-Pro\" first",
            path.display()
        );
        return 2;
    }
    match verify(
        &mut SystemChecks {
            sops: PathBuf::from(SOPS_BIN),
        },
        &path,
    ) {
        Ok((output, mismatches, missing)) => {
            print!("{output}");
            if mismatches != 0 || missing != 0 {
                eprintln!(
                    "mcp-verify-secrets: {mismatches} mismatch(es), {missing} missing - verification FAILED"
                );
                3
            } else {
                0
            }
        }
        Err(message) => {
            eprintln!("{message}");
            2
        }
    }
}

fn main() {
    std::process::exit(run(&env::args().skip(1).collect::<Vec<_>>()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct FakeChecks {
        plaintext: Vec<u8>,
        keychain: HashMap<String, Result<String, ()>>,
        authenticated: bool,
        routes: Vec<(String, String)>,
    }

    impl Checks for FakeChecks {
        fn decrypt(&mut self, _: &Path) -> Result<Vec<u8>, ()> {
            Ok(self.plaintext.clone())
        }
        fn keychain(&mut self, service: &str, name: &str) -> Result<String, ()> {
            self.routes.push((service.to_owned(), name.to_owned()));
            self.keychain.get(name).cloned().unwrap_or(Err(()))
        }
        fn gh_authenticated(&mut self) -> bool {
            self.authenticated
        }
    }

    fn fake(json: &str) -> FakeChecks {
        FakeChecks {
            plaintext: json.as_bytes().to_vec(),
            keychain: HashMap::new(),
            authenticated: false,
            routes: vec![],
        }
    }

    #[test]
    fn success_routes_entries_and_never_prints_values() {
        let mut checks = fake(
            r#"{"api":"SECRET_TEST_VALUE","sqlite-backup-pass":"OTHER_TEST_VALUE","gh-token":"GH_TEST_VALUE"}"#,
        );
        checks
            .keychain
            .insert("api".into(), Ok("SECRET_TEST_VALUE".into()));
        checks
            .keychain
            .insert("sqlite-backup-pass".into(), Ok("OTHER_TEST_VALUE".into()));
        checks.authenticated = true;
        let (output, mismatches, missing) = verify(&mut checks, Path::new("fixture")).unwrap();
        assert_eq!(
            output,
            "MATCH    api\nMATCH    sqlite-backup-pass\nMATCH    gh-token\n"
        );
        assert!(!output.contains("TEST_VALUE"));
        assert_eq!((mismatches, missing), (0, 0));
        assert_eq!(
            checks.routes,
            [
                ("mcpproxy".into(), "api".into()),
                ("nix-config-secrets".into(), "sqlite-backup-pass".into())
            ]
        );
    }

    #[test]
    fn mismatch_and_missing_fail_with_counts_without_values() {
        let mut checks = fake(r#"{"mismatch":"MISMATCH_SECRET","missing":"MISSING_SECRET"}"#);
        checks
            .keychain
            .insert("mismatch".into(), Ok("ACTUAL_SECRET".into()));
        let (output, mismatches, missing) = verify(&mut checks, Path::new("fixture")).unwrap();
        assert_eq!(output, "MISMATCH mismatch\nMISSING  missing\n");
        assert!(!output.contains("SECRET"));
        assert_eq!((mismatches, missing), (1, 1));
    }

    #[test]
    fn gh_auth_failure_reports_missing_and_does_not_query_keychain() {
        let mut checks = fake(r#"{"gh-token":"GH_TEST_VALUE"}"#);
        let (output, mismatches, missing) = verify(&mut checks, Path::new("fixture")).unwrap();
        assert_eq!(output, "MISSING  gh-token\n");
        assert_eq!((mismatches, missing), (0, 1));
        assert!(checks.routes.is_empty());
        assert!(!output.contains("TEST_VALUE"));
    }
}
