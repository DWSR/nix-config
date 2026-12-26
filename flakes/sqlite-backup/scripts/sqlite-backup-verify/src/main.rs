use serde::Deserialize;
use std::env;
use std::path::Path;
use std::process::{Command, Output};

const PREFIX: &str = "sqlite-backup-verify-rclone-config";

#[derive(Deserialize)]
struct Manifest {
    #[serde(rename = "rcloneConfigPath")]
    rclone_config_path: String,
    #[serde(rename = "rcloneConfigPassphraseSecret")]
    rclone_passphrase_secret: String,
    #[serde(rename = "archivePassphraseSecret")]
    archive_passphrase_secret: String,
    #[serde(rename = "keychainService")]
    keychain_service: String,
    #[serde(rename = "rcloneConfigDestinations")]
    destinations: std::collections::BTreeMap<String, Destination>,
    databases: Vec<Database>,
}

#[derive(Deserialize)]
struct Destination {
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct Database {
    name: String,
    remote: String,
}

struct Commands<'a> {
    security: &'a str,
    rclone: &'a str,
}

fn execute(path: &str, args: &[&str], password_command: Option<&str>) -> std::io::Result<Output> {
    let mut command = Command::new(path);
    command.args(args);
    if let Some(value) = password_command {
        command.env("RCLONE_PASSWORD_COMMAND", value);
    }
    command.output()
}

fn verify(manifest_path: &str, commands: &Commands<'_>) -> Result<(), (i32, String)> {
    let data = std::fs::read_to_string(manifest_path).map_err(|_| {
        (
            64,
            format!("{PREFIX}: error: manifest not found at {manifest_path}\n"),
        )
    })?;
    let manifest: Manifest = serde_json::from_str(&data)
        .map_err(|error| (1, format!("{PREFIX}: error: invalid manifest: {error}\n")))?;

    for secret in [
        &manifest.archive_passphrase_secret,
        &manifest.rclone_passphrase_secret,
    ] {
        let result = execute(
            commands.security,
            &[
                "find-generic-password",
                "-s",
                &manifest.keychain_service,
                "-a",
                secret,
                "-w",
            ],
            None,
        );
        if !result.is_ok_and(|output| output.status.success()) {
            return Err((
                11,
                format!(
                    "{PREFIX}: missing passphrase in Keychain\n  ensure the secret is present in the host configuration's SOPS store and declared in 'home.mcp.keychainSecrets',\n  then re-run 'darwin-rebuild switch' so the mcp-secrets bridge populates the Keychain entry.\n"
                ),
            ));
        }
    }

    if !Path::new(&manifest.rclone_config_path).is_file() {
        let declared = manifest
            .destinations
            .keys()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        return Err((
            12,
            format!(
                "{PREFIX}: rclone config not found at {}\n  run 'rclone config' as the operator to create it and add destinations: {}\n  then encrypt with 'rclone config encryption set' using the passphrase stored in Keychain.\n",
                manifest.rclone_config_path,
                if declared.is_empty() { "<none declared>" } else { &declared }
            ),
        ));
    }

    let password_command = format!(
        "/usr/bin/security find-generic-password -s {} -a {} -w",
        manifest.keychain_service, manifest.rclone_passphrase_secret
    );
    let encryption = execute(
        commands.rclone,
        &["config", "encryption", "check"],
        Some(&password_command),
    )
    .map_err(|error| (1, format!("{PREFIX}: failed to run rclone: {error}\n")))?;
    if !encryption.status.success() {
        let output = String::from_utf8_lossy(&encryption.stdout).to_string()
            + &String::from_utf8_lossy(&encryption.stderr);
        let lower = output.to_lowercase();
        if [
            "config is not encrypted",
            "no encryption",
            "not encrypted",
            "unencrypted",
            "no obscured password",
        ]
        .iter()
        .any(|needle| lower.contains(needle))
        {
            return Err((
                13,
                format!("{PREFIX}: rclone config is plaintext at {}\n  run 'rclone config encryption set' and use the passphrase stored in Keychain.\n", manifest.rclone_config_path),
            ));
        }
        return Err((
            14,
            format!("{PREFIX}: rclone config encrypted but Keychain passphrase does not match (rclone exit {})\n  either re-encrypt with the Keychain value (rclone config encryption remove; rclone config encryption set)\n  or update the 1Password passphrase entry to match the passphrase rclone was encrypted with.\n", encryption.status.code().unwrap_or(1)),
        ));
    }

    let remotes = execute(
        commands.rclone,
        &["listremotes", "--long", "--json"],
        Some(&password_command),
    )
    .map_err(|error| (1, format!("{PREFIX}: failed to run rclone: {error}\n")))?;
    if !remotes.status.success() {
        return Err((1, format!("{PREFIX}: rclone listremotes failed\n")));
    }
    let remotes: Vec<Remote> = serde_json::from_slice(&remotes.stdout).map_err(|error| {
        (
            1,
            format!("{PREFIX}: invalid rclone listremotes output: {error}\n"),
        )
    })?;
    let mut errors = String::new();
    for (name, expected) in &manifest.destinations {
        let actual = remotes
            .iter()
            .find(|remote| remote.name == *name)
            .map(|remote| remote.kind.as_str())
            .unwrap_or("");
        if actual.is_empty() {
            let databases = manifest
                .databases
                .iter()
                .filter(|database| database.remote == *name)
                .map(|database| database.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            errors.push_str(&format!(
                "{PREFIX}: destination '{name}' is not in the rclone config\n"
            ));
            if !databases.is_empty() {
                errors.push_str(&format!("  referenced by database(s): {databases}\n"));
            }
            errors.push_str(&format!(
                "  run 'rclone config' to add it as type '{}'.\n",
                expected.kind
            ));
        } else if actual != expected.kind {
            errors.push_str(&format!("{PREFIX}: destination '{name}' is type '{actual}' in rclone but declared as '{}' in home.sqliteBackup.rcloneDestinations\n", expected.kind));
            errors.push_str("  reconcile by editing either side (run 'rclone config' to change the rclone backend, or update the Nix declaration to match).\n");
        }
    }
    if !errors.is_empty() {
        Err((15, errors))
    } else {
        Ok(())
    }
}

#[derive(Deserialize)]
struct Remote {
    name: String,
    #[serde(rename = "type")]
    kind: String,
}

fn main() {
    let manifest_path = env::args().nth(1).unwrap_or_default();
    if manifest_path.is_empty() {
        eprintln!(
            "{PREFIX}: error: manifest path argument required\n  usage: {PREFIX} <manifest.json>"
        );
        std::process::exit(64);
    }
    let result = verify(
        &manifest_path,
        &Commands {
            security: "/usr/bin/security",
            rclone: "rclone",
        },
    );
    match result {
        Ok(()) => {}
        Err((code, message)) => {
            eprint!("{message}");
            std::process::exit(code);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    struct Fixture(std::path::PathBuf);
    impl Fixture {
        fn new(
            mode: &str,
            missing_secret: bool,
            config_exists: bool,
            destinations: &str,
        ) -> (Self, String, Commands<'static>) {
            let dir = std::env::temp_dir().join(format!(
                "sqlite-backup-verify-{}-{}",
                std::process::id(),
                mode
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let security = dir.join("security");
            let script = if missing_secret { "exit 1" } else { "exit 0" };
            std::fs::write(&security, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&security, std::fs::Permissions::from_mode(0o755)).unwrap();
            let rclone = dir.join("rclone");
            let (check, remotes) = match mode {
                "plaintext" => ("echo 'config is not encrypted' >&2; exit 1", "[]"),
                "wrong" => ("echo 'bad password' >&2; exit 7", "[]"),
                _ => (
                    "exit 0",
                    "[{\"name\":\"present\",\"type\":\"s3\"},{\"name\":\"wrong\",\"type\":\"s3\"}]",
                ),
            };
            std::fs::write(&rclone, format!("#!/bin/sh\nif [ \"$1 $2 $3\" = 'config encryption check' ]; then {check}; fi\nprintf '%s' '{remotes}'\n")).unwrap();
            std::fs::set_permissions(&rclone, std::fs::Permissions::from_mode(0o755)).unwrap();
            let config = dir.join("rclone.conf");
            if config_exists {
                std::fs::write(&config, "config").unwrap();
            }
            let manifest = dir.join("manifest.json");
            std::fs::write(&manifest, format!(r#"{{"rcloneConfigPath":"{}","rcloneConfigPassphraseSecret":"sentinel-account","archivePassphraseSecret":"archive","keychainService":"svc","rcloneConfigDestinations":{},"databases":[{{"name":"db-a","remote":"missing"}},{{"name":"db-b","remote":"wrong"}}]}}"#, config.display(), destinations)).unwrap();
            let security = Box::leak(security.to_string_lossy().into_owned().into_boxed_str());
            let rclone = Box::leak(rclone.to_string_lossy().into_owned().into_boxed_str());
            (
                Self(dir),
                manifest.to_string_lossy().into_owned(),
                Commands { security, rclone },
            )
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn verifies_success_and_failure_categories_without_external_services() {
        let (fixture, path, commands) =
            Fixture::new("success", false, true, r#"{"present":{"type":"s3"}}"#);
        assert!(verify(&path, &commands).is_ok());
        drop(fixture);

        let (fixture, path, commands) = Fixture::new("success", true, true, "{}");
        let error = verify(&path, &commands).unwrap_err();
        assert_eq!(error.0, 11);
        assert!(!error.1.contains("sentinel-account"));
        drop(fixture);
        let (fixture, path, commands) = Fixture::new("success", false, false, "{}");
        let error = verify(&path, &commands).unwrap_err();
        assert_eq!(error.0, 12);
        assert!(!error.1.contains("sentinel-account"));
        drop(fixture);
        let (fixture, path, commands) = Fixture::new("plaintext", false, true, "{}");
        let error = verify(&path, &commands).unwrap_err();
        assert_eq!(error.0, 13);
        assert!(!error.1.contains("sentinel-account"));
        drop(fixture);
        let (fixture, path, commands) = Fixture::new("wrong", false, true, "{}");
        let error = verify(&path, &commands).unwrap_err();
        assert_eq!(error.0, 14);
        assert!(!error.1.contains("sentinel-account"));
        assert!(!error.1.contains("bad password"));
        drop(fixture);
        let (fixture, path, commands) = Fixture::new(
            "success",
            false,
            true,
            r#"{"missing":{"type":"drive"},"wrong":{"type":"local"}}"#,
        );
        let error = verify(&path, &commands).unwrap_err();
        assert_eq!(error.0, 15);
        assert!(error.1.contains("referenced by database(s): db-a"));
        assert!(error.1.contains("destination 'wrong' is type 's3'"));
        drop(fixture);
    }
}
