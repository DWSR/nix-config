use std::fs;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn spoofed_path_environment_cannot_redirect_production_run() {
    let id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("mcp-activation-spoof-{id}"));
    let secrets = root.join("secrets");
    fs::create_dir_all(&secrets).unwrap();
    fs::write(secrets.join("token"), "spoofed-token").unwrap();
    let manifest = root.join("manifest.json");
    fs::write(
        &manifest,
        r#"{"keychainSecrets":["token"],"ghAuthToken":false,"nixAccessTokenSecret":null}"#,
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_mcp-secrets-activate"))
        .args(["fixture-user", manifest.to_str().unwrap()])
        .env("MCP_ACTIVATE_SECRETS_DIR", &secrets)
        .env("MCP_ACTIVATE_REGISTRY_DIR", root.join("registry"))
        .env("MCP_ACTIVATE_NIX_CONF_D", root.join("nix-conf"))
        .env("MCP_ACTIVATE_KEYCHAIN", "spoofed-keychain")
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("declared secret is missing"),
        "stderr: {stderr}"
    );
    assert!(!stderr.contains("/run/secrets/token"));
    assert!(!root.join("registry").exists());
    let _ = fs::remove_dir_all(root);
}
