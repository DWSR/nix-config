use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_mac-builder-sync-from-1password");
const KEY: &str =
    "-----BEGIN OPENSSH PRIVATE KEY-----\nfake-key\n-----END OPENSSH PRIVATE KEY-----\n";

fn executable(path: &Path, content: &str) {
    fs::write(path, content).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn setup() -> (std::path::PathBuf, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "mac-builder-sync-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("secrets")).unwrap();
    fs::write(root.join("secrets/mac-builder.yaml"), "old-builder\n").unwrap();
    fs::write(
        root.join("secrets/Brandons-MacBook-Pro.yaml"),
        "old-personal\n",
    )
    .unwrap();
    fs::write(root.join(".sops.yaml"), "creation_rules: []\n").unwrap();
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    let bin = root.join("bin");
    fs::create_dir(&bin).unwrap();
    executable(
        &bin.join("op"),
        &format!(
            "#!/bin/sh\n[ \"$1\" = vault ] && exit 0\ncase \"$3\" in\n  *sops-age-key-mac-builder*|*sops-age-key-personal*) printf 'AGE-SECRET-KEY-test';;\n  *'Client ID'*) printf 'client-id';;\n  *'Client Secret'*) printf 'client-secret';;\n  *authorized*) printf 'ssh-ed25519 AAAA test';;\n  *mpbezzwylhzlupl7epao2mp5za*) printf '%s' '{KEY}';;\n  *) exit 1;;\nesac\n"
        ),
    );
    executable(&bin.join("ssh-keygen"), "#!/bin/sh\nexit 0\n");
    (root, bin)
}

fn run(root: &Path, bin: &Path) -> Output {
    Command::new(BIN)
        .current_dir(root)
        .env(
            "PATH",
            format!(
                "{}:{}",
                bin.display(),
                std::env::var("PATH").unwrap_or_default()
            ),
        )
        .env("OP_BIN", bin.join("op"))
        .env("SOPS_BIN", bin.join("sops"))
        .output()
        .unwrap()
}

#[test]
fn help_and_invalid_argument_contract() {
    let help = Command::new(BIN).arg("--help").output().unwrap();
    assert_eq!(help.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&help.stdout).contains("refresh the mac-builder SOPS store"));
    let invalid = Command::new(BIN).arg("unexpected").output().unwrap();
    assert_eq!(invalid.status.code(), Some(1));
}

#[test]
fn successful_sync_writes_both_stores_without_printing_secrets() {
    let (root, bin) = setup();
    executable(
        &bin.join("sops"),
        "#!/bin/sh\ncase \"$5\" in set) printf 'updated-personal\\n' > \"$7\";; *) printf 'encrypted-builder\\n' > \"${11}\";; esac\n",
    );
    let output = run(&root, &bin);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read_to_string(root.join("secrets/mac-builder.yaml")).unwrap(),
        "encrypted-builder\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("secrets/Brandons-MacBook-Pro.yaml")).unwrap(),
        "updated-personal\n"
    );
    let captured = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!captured.contains(KEY));
    assert!(!captured.contains("client-secret"));
}

#[test]
fn personal_sops_failure_leaves_both_stores_unchanged() {
    let (root, bin) = setup();
    executable(
        &bin.join("sops"),
        "#!/bin/sh\ncase \"$5\" in set) exit 1;; *) printf 'encrypted-builder\\n' > \"${11}\";; esac\n",
    );
    let output = run(&root, &bin);
    assert_eq!(output.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("failed to update the personal host SOPS store"));
    assert_eq!(
        fs::read_to_string(root.join("secrets/mac-builder.yaml")).unwrap(),
        "old-builder\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("secrets/Brandons-MacBook-Pro.yaml")).unwrap(),
        "old-personal\n"
    );
    assert!(!String::from_utf8_lossy(&output.stdout).contains("client-secret"));
}
