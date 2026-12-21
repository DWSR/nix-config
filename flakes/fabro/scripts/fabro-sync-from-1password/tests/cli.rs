use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

struct Fixture {
    root: std::path::PathBuf,
    bin: std::path::PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "fabro-sync-test-{}-{}",
            std::process::id(),
            unique()
        ));
        let bin = root.join("bin");
        fs::create_dir_all(root.join("secrets")).unwrap();
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir(root.join(".git")).unwrap();
        let git = bin.join("git");
        fs::write(&git, "#!/bin/sh\\npwd\\n").unwrap();
        fs::set_permissions(git, fs::Permissions::from_mode(0o755)).unwrap();
        Self { root, bin }
    }
    fn script(&self, name: &str, body: &str) {
        let path = self.bin.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fn run(&self, args: &[&str]) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_fabro-sync-from-1password"))
            .args(args)
            .current_dir(&self.root)
            .env(
                "PATH",
                format!("{}:{}", self.bin.display(), std::env::var("PATH").unwrap()),
            )
            .env("OBSERVED", self.root.join("observed.yaml"))
            .output()
            .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn unique() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}
fn base(f: &Fixture) {
    f.script(
        "op",
        r#"if [ "$1" = vault ]; then exit 0; fi
case "$3" in
  op://Private/sops-age-key-fabro/notesPlain) printf 'AGE-SECRET-KEY-test\n' ;;
  op://vault/token) printf "secret'value" ;;
  *) exit 1 ;;
esac"#,
    );
    f.script(
        "nix",
        r#"case "$3" in
  *onePasswordSecrets) printf '{"token":"op://vault/token"}' ;;
  *sops.secrets) printf '{"token":{"sopsFile":"secrets/fabro-vm.yaml"}}' ;;
  *) exit 1 ;;
esac"#,
    );
    f.script(
        "sops",
        r#"if [ "$1" = --config ]; then exit 0; fi
exit 1"#,
    );
}

#[test]
fn usage_auth_uri_failure_and_redaction() {
    let f = Fixture::new();
    assert_eq!(f.run(&["--help"]).status.code(), Some(0));
    assert_eq!(f.run(&["bad"]).status.code(), Some(1));
    f.script("op", "exit 1");
    assert_eq!(f.run(&[]).status.code(), Some(2));
    base(&f);
    f.script("op", r#"if [ "$1" = vault ]; then exit 0; fi
if [ "$3" = op://Private/sops-age-key-fabro/notesPlain ]; then printf 'AGE-SECRET-KEY-test\n'; else printf 'LEAK_SECRET'; exit 1; fi"#);
    fs::write(
        f.root.join("secrets/fabro-vm.yaml"),
        "old encrypted contents",
    )
    .unwrap();
    let out = f.run(&[]);
    assert_eq!(out.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&out.stderr).contains("token"));
    assert!(!String::from_utf8_lossy(&out.stderr).contains("LEAK_SECRET"));
    assert_eq!(
        fs::read_to_string(f.root.join("secrets/fabro-vm.yaml")).unwrap(),
        "old encrypted contents"
    );
}

#[test]
fn sops_failure_preserves_old_store_and_tempfiles_are_cleaned() {
    let f = Fixture::new();
    base(&f);
    f.script("sops", "exit 1");
    fs::write(
        f.root.join("secrets/fabro-vm.yaml"),
        "old encrypted contents",
    )
    .unwrap();
    let out = f.run(&[]);
    assert_eq!(out.status.code(), Some(4));
    assert!(!String::from_utf8_lossy(&out.stdout).contains("secret'value"));
    assert_eq!(
        fs::read_to_string(f.root.join("secrets/fabro-vm.yaml")).unwrap(),
        "old encrypted contents"
    );
    assert_eq!(fs::read_dir(f.root.join("secrets")).unwrap().count(), 1);
}

#[test]
fn successful_write_quotes_values_without_logging_them() {
    let f = Fixture::new();
    base(&f);
    f.script("sops", r#"if [ "$1" = --config ]; then for arg do file="$arg"; done; cp "$file" "$OBSERVED"; printf 'encrypted-output' > "$file"; exit 0; fi
exit 1"#);
    let out = f.run(&[]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!String::from_utf8_lossy(&out.stdout).contains("secret'value"));
    assert_eq!(
        fs::read_to_string(f.root.join("observed.yaml")).unwrap(),
        "token: 'secret''value'\n"
    );
    assert_eq!(
        fs::read_to_string(f.root.join("secrets/fabro-vm.yaml")).unwrap(),
        "encrypted-output"
    );
}

#[test]
fn ssh_key_retries_openssh_format_and_validates_before_encrypting() {
    let f = Fixture::new();
    base(&f);
    f.script("op", r#"if [ "$1" = vault ]; then exit 0; fi
case "$3" in
  op://Private/sops-age-key-fabro/notesPlain) printf 'AGE-SECRET-KEY-test\n' ;;
  op://vault/ssh) printf '%s\n' '-----BEGIN '"PRIVATE KEY-----" 'PKCS8' '-----END '"PRIVATE KEY-----" ;;
  'op://vault/ssh?ssh-format=openssh') printf '%s\n' '-----BEGIN '"OPENSSH PRIVATE KEY-----" 'secret-key-material' '-----END '"OPENSSH PRIVATE KEY-----" ;;
  *) exit 1 ;;
esac"#);
    f.script(
        "nix",
        r#"case "$3" in
  *onePasswordSecrets) printf '{"ssh":"op://vault/ssh"}' ;;
  *sops.secrets) printf '{"ssh":{"sopsFile":"secrets/fabro-vm.yaml"}}' ;;
  *) exit 1 ;;
esac"#,
    );
    f.script("ssh-keygen", "exit 0");
    f.script("sops", r#"if [ "$1" = --config ]; then for arg do file="$arg"; done; cp "$file" "$OBSERVED"; printf encrypted > "$file"; exit 0; fi
exit 1"#);
    let out = f.run(&[]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let yaml = fs::read_to_string(f.root.join("observed.yaml")).unwrap();
    assert!(yaml.contains(concat!("-----BEGIN ", "OPENSSH PRIVATE KEY-----")));
    assert!(yaml.contains("\\n"));
    assert!(!String::from_utf8_lossy(&out.stdout).contains("secret-key-material"));
}

#[test]
fn declared_secret_is_carried_from_prior_store() {
    let f = Fixture::new();
    base(&f);
    f.script("nix", r#"case "$3" in
  *onePasswordSecrets) printf '{"token":"op://vault/token"}' ;;
  *sops.secrets) printf '{"token":{"sopsFile":"secrets/fabro-vm.yaml"},"carry":{"sopsFile":"secrets/fabro-vm.yaml"}}' ;;
  *) exit 1 ;;
esac"#);
    f.script("sops", r#"if [ "$1" = -d ]; then printf "carry: 'prior-value'\\nsops:\\n  version: 3\\n"; exit 0; fi
if [ "$1" = --config ]; then for arg do file="$arg"; done; cp "$file" "$OBSERVED"; printf encrypted > "$file"; exit 0; fi
exit 1"#);
    fs::write(f.root.join("secrets/fabro-vm.yaml"), "previous").unwrap();
    let out = f.run(&[]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        fs::read_to_string(f.root.join("observed.yaml"))
            .unwrap()
            .contains("carry: 'prior-value'")
    );
}

#[test]
fn dropped_declared_secret_aborts_before_encryption_or_replacement() {
    let f = Fixture::new();
    base(&f);
    f.script("nix", r#"case "$3" in
  *onePasswordSecrets) printf '{"token":"op://vault/token"}' ;;
  *sops.secrets) printf '{"token":{"sopsFile":"secrets/fabro-vm.yaml"},"dropped":{"sopsFile":"secrets/fabro-vm.yaml"}}' ;;
  *) exit 1 ;;
esac"#);
    f.script("sops", "printf \"token: 'old'\\\\n\"");
    fs::write(f.root.join("secrets/fabro-vm.yaml"), "previous").unwrap();
    let out = f.run(&[]);
    assert_eq!(out.status.code(), Some(5));
    assert!(String::from_utf8_lossy(&out.stderr).contains("dropped"));
    assert_eq!(
        fs::read_to_string(f.root.join("secrets/fabro-vm.yaml")).unwrap(),
        "previous"
    );
    assert!(!f.root.join("observed.yaml").exists());
}
