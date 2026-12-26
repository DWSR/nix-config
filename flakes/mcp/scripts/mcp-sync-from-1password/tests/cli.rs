use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

struct Fixture {
    root: std::path::PathBuf,
    bin: std::path::PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "mcp-sync-test-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap_or("t")
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("secrets")).unwrap();
        let bin = root.join("bin");
        fs::create_dir(&bin).unwrap();
        Self { root, bin }
    }
    fn script(&self, name: &str, body: &str) {
        let path = self.bin.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fn setup(&self) {
        self.script("git", "printf '%s\\n' \"$TEST_ROOT\"");
        self.script("id", "echo testuser");
        self.script("op", "[ \"$1\" = whoami ] && exit \"${AUTH_STATUS:-0}\"; [ \"$3\" != \"bad-uri\" ] || exit 1; case \"$3\" in uri1) printf \"one'quote\";; ghuri) printf gh-secret;; esac");
        self.script("nix", "case \"$3\" in *.keychainSecrets) echo '{\"alpha\":\"uri1\"}';; *.ghAuthToken) echo '\"ghuri\"';; *.sops.secrets) echo '{}';; *) exit 1;; esac");
        self.script("sops", "printf 'config=%s filename=%s\\n' \"$2\" \"$4\" >> \"$TEST_LOG\"; [ \"${SOPS_FAIL:-0}\" = 0 ] || exit 1; echo encrypted > \"${11}\"");
    }
    fn run(&self, args: &[&str]) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_mcp-sync-from-1password"))
            .args(args)
            .env("PATH", format!("{}:/usr/bin:/bin", self.bin.display()))
            .env("TEST_ROOT", &self.root)
            .env("TEST_LOG", self.root.join("log"))
            .env("MCP_SYNC_USERNAME", "testuser")
            .current_dir(&self.root)
            .output()
            .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn write(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
}

#[test]
fn usage_invalid_host_and_auth_failure_leave_destination_untouched() {
    let f = Fixture::new();
    f.setup();
    let dest = f.root.join("secrets/Brandons-MacBook-Pro.yaml");
    write(&dest, "old");
    assert_eq!(f.run(&[]).status.code(), Some(1));
    assert_eq!(f.run(&["other"]).status.code(), Some(1));
    assert!(f.run(&["--help"]).status.success());
    let out = Command::new(env!("CARGO_BIN_EXE_mcp-sync-from-1password"))
        .arg("personal")
        .env("PATH", format!("{}:/usr/bin:/bin", f.bin.display()))
        .env("TEST_ROOT", &f.root)
        .env("AUTH_STATUS", "1")
        .current_dir(&f.root)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(fs::read_to_string(dest).unwrap(), "old");
}

#[test]
fn eval_failures_do_not_log_the_username_or_nix_stderr() {
    let f = Fixture::new();
    f.setup();
    f.script("nix", "printf 'sensitive user: %s\\n' \"$3\" >&2; exit 1");
    let result = f.run(&["personal"]);
    assert_eq!(result.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("failed to evaluate keychainSecrets"));
    assert!(!stderr.contains("testuser"));
    assert!(!stderr.contains("sensitive user"));
}

#[test]
fn uri_failure_and_success_are_atomic_deterministic_and_secret_quiet() {
    let f = Fixture::new();
    f.setup();
    let dest = f.root.join("secrets/Brandons-MacBook-Pro.yaml");
    write(&dest, "old");
    f.script("nix", "case \"$3\" in *.keychainSecrets) echo '{\"alpha\":\"bad-uri\"}';; *.ghAuthToken) echo null;; *.sops.secrets) echo '{}';; esac");
    let failed = f.run(&["personal"]);
    assert_eq!(failed.status.code(), Some(3));
    assert_eq!(fs::read_to_string(&dest).unwrap(), "old");
    f.setup();
    f.script("sops", "exit 1");
    let encrypt_failed = f.run(&["personal"]);
    assert_eq!(encrypt_failed.status.code(), Some(4));
    assert_eq!(fs::read_to_string(&dest).unwrap(), "old");
    f.setup();
    let first = f.run(&["personal"]);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let content = fs::read_to_string(&dest).unwrap();
    assert_eq!(content, "encrypted\n");
    assert!(!f.root.join("--config1").exists());
    assert!(!String::from_utf8_lossy(&first.stdout).contains("gh-secret"));
    assert!(!String::from_utf8_lossy(&first.stderr).contains("gh-secret"));
    assert!(
        fs::read_to_string(f.root.join("log"))
            .unwrap()
            .contains("filename=secrets/Brandons-MacBook-Pro.yaml")
    );
    let second = f.run(&["personal"]);
    assert!(second.status.success());
    assert_eq!(fs::read_to_string(&dest).unwrap(), content);
}

#[test]
fn carry_forward_missing_and_decrypt_failures_preserve_destination() {
    let f = Fixture::new();
    f.setup();
    let dest = f.root.join("secrets/Brandons-MacBook-Pro.yaml");
    write(&dest, "old");
    f.script("nix", "case \"$3\" in *.keychainSecrets) echo '{}';; *.ghAuthToken) echo null;; *.sops.secrets) echo '{\"system-key\":{\"sopsFile\":\"/store/Brandons-MacBook-Pro.yaml\"}}';; esac");
    f.script("sudo", "exit 1");
    let failed = f.run(&["personal"]);
    assert_eq!(failed.status.code(), Some(4));
    assert_eq!(fs::read_to_string(&dest).unwrap(), "old");
    let _ = fs::remove_file(f.bin.join("sudo"));
    f.script("sudo", "printf '{\"other\":\"x\"}'");
    let missing = f.run(&["personal"]);
    assert_eq!(missing.status.code(), Some(4));
    assert_eq!(fs::read_to_string(&dest).unwrap(), "old");
    f.script("sudo", "printf '{\"system-key\":\"carried-secret\"}'");
    let success = f.run(&["personal"]);
    assert!(success.status.success());
    assert_eq!(fs::read_to_string(dest).unwrap(), "encrypted\n");
    assert!(!String::from_utf8_lossy(&success.stdout).contains("carried-secret"));
    assert!(!String::from_utf8_lossy(&success.stderr).contains("carried-secret"));
}

#[test]
fn carry_forward_preserves_null_and_false_values() {
    let f = Fixture::new();
    f.setup();
    let dest = f.root.join("secrets/Brandons-MacBook-Pro.yaml");
    write(&dest, "old");
    f.script("nix", "case \"$3\" in *.keychainSecrets) echo '{}';; *.ghAuthToken) echo null;; *.sops.secrets) echo '{\"null-key\":{\"sopsFile\":\"/store/Brandons-MacBook-Pro.yaml\"},\"false-key\":{\"sopsFile\":\"/store/Brandons-MacBook-Pro.yaml\"}}';; esac");
    f.script("sudo", "printf '{\"null-key\":null,\"false-key\":false}'");
    f.script(
        "sops",
        "cp \"${11}\" \"$TEST_ROOT/output\"; cp \"$TEST_ROOT/output\" \"${11}\"",
    );

    let result = f.run(&["personal"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        fs::read_to_string(dest).unwrap(),
        "false-key: false\nnull-key: null\n"
    );
    assert_eq!(
        fs::read_to_string(f.root.join("output")).unwrap(),
        "false-key: false\nnull-key: null\n"
    );
}
