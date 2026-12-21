use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_linux-builder-sync-from-1password");
const PIN: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZm pin\n";
const KEY: &str = "-----BEGIN OPENSSH PRIVATE KEY-----\nfake-private-key-value\n-----END OPENSSH PRIVATE KEY-----\n";
const BUILDER_SECRET: &str = "fake-builder-secret-value";

fn setup(scenario: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "builder-sync-test-{}-{}",
        std::process::id(),
        scenario
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("secrets")).unwrap();
    fs::create_dir_all(root.join("certificates/linux-builder")).unwrap();
    fs::write(
        root.join("secrets/Brandons-MacBook-Pro.yaml"),
        "old-personal\n",
    )
    .unwrap();
    fs::write(root.join("secrets/linux-builder.yaml"), "old-builder\n").unwrap();
    fs::write(root.join(".sops.yaml"), "creation_rules: []\n").unwrap();
    fs::write(
        root.join("certificates/linux-builder/ssh_host_ed25519_key.pub"),
        PIN,
    )
    .unwrap();
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    let bin = root.join("mock-bin");
    fs::create_dir(&bin).unwrap();
    let authorized = if scenario == "invalid-authorized" {
        "printf 'not-a-public-key\\n'"
    } else {
        "printf 'ssh-ed25519 AAAA test'"
    };
    executable(
        &bin.join("op"),
        &format!(
            "#!/bin/sh\nif [ \"$1\" = whoami ]; then exit 0; fi\ncase \"$3\" in\n  *sops-age-key-linux-builder*) printf 'AGE-SECRET-KEY-1TEST' ;;\n  *Linux-Builder*) printf '%s' '{KEY}' ;;\n  *sops-age-key-personal*) printf 'AGE-SECRET-KEY-1TEST' ;;\n  *authorized\\ keys*) {authorized} ;;\n  *Tailscale*) printf '{BUILDER_SECRET}' ;;\n  *mpbezzwylhzlupl7epao2mp5za*) printf '%s' '{KEY}' ;;\n  *) exit 1 ;;\nesac\n"
        ),
    );
    executable(
        &bin.join("age-keygen"),
        "#!/bin/sh\nprintf 'age1aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'\n",
    );
    executable(&bin.join("ssh-keygen"), "#!/bin/sh\nprintf 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZm pin\\n'\n");
    executable(&bin.join("sops"), "#!/bin/sh\nexit 1\n");
    (root, bin)
}
fn executable(path: &Path, content: &str) {
    fs::write(path, content).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}
fn run(root: &Path, bin: &Path, op: &str) -> Output {
    let path = std::env::var("PATH").unwrap_or_default();
    Command::new(BIN)
        .current_dir(root)
        .env("PATH", format!("{}:{path}", bin.display()))
        .env("OP_BIN", bin.join(op))
        .output()
        .unwrap()
}
fn unchanged(root: &Path) {
    assert_eq!(
        fs::read_to_string(root.join("secrets/linux-builder.yaml")).unwrap(),
        "old-builder\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("secrets/Brandons-MacBook-Pro.yaml")).unwrap(),
        "old-personal\n"
    );
}
fn assert_no_secrets(output: &Output) {
    let captured = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    for secret in [KEY, "AGE-SECRET-KEY-1TEST", BUILDER_SECRET] {
        assert!(!captured.contains(secret), "output leaked a fake secret");
    }
}
fn successful_sops(bin: &Path) {
    executable(
        &bin.join("sops"),
        "#!/bin/sh\nif [ \"$5\" = set ]; then printf 'updated-personal\\n' > \"$7\"; else printf 'encrypted-builder\\n' > \"${13}\"; fi\n",
    );
}

#[test]
fn cli_contract_and_auth_failure() {
    let root = std::env::temp_dir();
    let output = Command::new(BIN).arg("--help").output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).contains("Usage:"));
    let output = Command::new(BIN).arg("unexpected").output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let (repo, bin) = setup("auth");
    executable(
        &bin.join("no-auth"),
        "#!/bin/sh\nif [ \"$1\" = whoami ]; then exit 1; fi\nexit 0\n",
    );
    let output = run(&repo, &bin, "no-auth");
    assert_eq!(output.status.code(), Some(2));
    unchanged(&repo);
    let _ = fs::remove_dir_all(root.join("unused"));
}

#[test]
fn missing_or_invalid_values_leave_both_stores_untouched() {
    let (root, bin) = setup("missing");
    executable(&bin.join("op"), "#!/bin/sh\n[ \"$1\" = whoami ] && exit 0\ncase \"$3\" in *Tailscale*) exit 1;; esac\nexit 1\n");
    let output = run(&root, &bin, "op");
    assert_eq!(output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&output.stderr).contains("failed to resolve"));
    unchanged(&root);
    let (root, bin) = setup("invalid");
    executable(&bin.join("op"), "#!/bin/sh\n[ \"$1\" = whoami ] && exit 0\ncase \"$3\" in *sops-age-key-linux-builder*) printf 'not-an-age-key';; *) exit 1;; esac\n");
    let output = run(&root, &bin, "op");
    assert_eq!(output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&output.stderr).contains("not a well-formed age key"));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("not-an-age-key"));
    unchanged(&root);
}

#[test]
fn successful_sync_updates_both_stores_without_printing_secrets() {
    let (root, bin) = setup("success");
    successful_sops(&bin);
    let output = run(&root, &bin, "op");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read_to_string(root.join("secrets/linux-builder.yaml")).unwrap(),
        "encrypted-builder\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("secrets/Brandons-MacBook-Pro.yaml")).unwrap(),
        "updated-personal\n"
    );
    assert_no_secrets(&output);
}

#[test]
fn second_sops_failure_keeps_both_stores_unchanged() {
    let (root, bin) = setup("second-sops-failure");
    executable(
        &bin.join("sops"),
        "#!/bin/sh\nif [ \"$5\" = set ]; then exit 1; fi\nprintf 'encrypted-builder\\n' > \"${13}\"\n",
    );
    let output = run(&root, &bin, "op");
    assert_eq!(output.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("failed to update the personal host SOPS store"));
    unchanged(&root);
    assert_no_secrets(&output);
}

#[test]
fn invalid_pin_or_authorized_keys_keeps_both_stores_unchanged() {
    let (root, bin) = setup("invalid-pin");
    fs::write(
        root.join("certificates/linux-builder/ssh_host_ed25519_key.pub"),
        "ssh-ed25519 AAAA-different pin\n",
    )
    .unwrap();
    let output = run(&root, &bin, "op");
    assert_eq!(output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&output.stderr).contains("does not match"));
    unchanged(&root);

    let (root, bin) = setup("invalid-authorized");
    let output = run(&root, &bin, "op");
    assert_eq!(output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&output.stderr).contains("invalid public key line"));
    unchanged(&root);
}
