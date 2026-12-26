use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::Path;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_sync-sops-nix-from-1password");

fn stdout(command: &mut Command) -> Vec<u8> {
    let result = command.output().unwrap();
    assert!(result.status.success(), "{command:?}: {result:?}");
    result.stdout
}

fn executable(path: &Path, script: &str) {
    let shell = option_env!("SOPS_SYNC_TEST_SHELL").unwrap_or("/bin/sh");
    fs::write(path, format!("#!{shell}\n{script}")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn selects_stores_and_fails_closed_before_replacing_any() {
    let root = std::env::temp_dir().join(format!("sops-sync-test-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
    struct Cleanup<'a>(&'a Path);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(self.0);
        }
    }
    let _cleanup = Cleanup(&root);
    fs::create_dir(root.join("secrets")).unwrap();
    fs::create_dir(root.join("bin")).unwrap();
    stdout(Command::new("git").args(["init", "-q"]).current_dir(&root));
    for name in ["age.key", "wrong.key"] {
        stdout(
            Command::new("age-keygen")
                .args(["-o", name])
                .current_dir(&root),
        );
    }
    let recipient = String::from_utf8(stdout(
        Command::new("age-keygen")
            .args(["-y", "age.key"])
            .current_dir(&root),
    ))
    .unwrap();
    fs::write(root.join(".sops.yaml"), format!("creation_rules:\n  - path_regex: secrets/other\\.yaml$\n    key_groups:\n      - age: []\n  - age: {}\n", recipient.trim())).unwrap();
    let manifest = json!({
        "Brandons-MacBook-Pro": {"file":"personal.yaml", "ageKey":"personal", "sources":{"token":"op://test/token"}, "carry":["data"]},
        "other": {"file":"other.yaml", "ageKey":"other", "sources":{"pem":"op://test/pem"}, "deriveRecipient":true, "preserveExisting":true}
    });
    // Fixtures stand in for Nix and 1Password only; encryption and age use the
    // real CLIs against disposable keys and never touch the repository stores.
    fs::write(root.join("manifest.json"), manifest.to_string()).unwrap();
    let personal = root.join("secrets/personal.yaml");
    let other = root.join("secrets/other.yaml");
    fs::write(
        root.join("prior.json"),
        r#"{"data":"preserved\nPEM\n","obsolete":"drop"}"#,
    )
    .unwrap();
    fs::write(
        &personal,
        stdout(
            Command::new("sops")
                .args([
                    "encrypt",
                    "--filename-override",
                    "secrets/personal.yaml",
                    "--input-type",
                    "json",
                    "--output-type",
                    "yaml",
                    "prior.json",
                ])
                .current_dir(&root),
        ),
    )
    .unwrap();
    let prior_other = fs::read(&personal).unwrap();
    fs::write(&other, &prior_other).unwrap();
    executable(
        &root.join("bin/nix"),
        "case \"$*\" in\n  *broken*) printf 'private evaluator diagnostic\\n' >&2; exit 1;;\n  *unknown*) printf '{}';;\n  *Brandons-MacBook-Pro*other*|*other*Brandons-MacBook-Pro*) exec cat manifest.json;;\n  *Brandons-MacBook-Pro*) printf '%s' \"$PERSONAL_MANIFEST\";;\n  *) exec cat manifest.json;;\nesac\n",
    );
    executable(
        &root.join("bin/op"),
        "[ \"$1\" = whoami ] && exit 0\ncase \"$3\" in\n  */personal/*) exec cat \"$PERSONAL_AGE\";;\n  */other/*) exec cat \"$FIXTURE_ROOT/age.key\";;\n  */token) printf '%s' synced;;\n  */pem) [ -z \"$FAIL_PEM\" ] || exit 1; printf 'line 1\\nline 2\\n';;\n  *) exit 1;;\nesac\n",
    );
    let path = std::env::join_paths(
        std::iter::once(root.join("bin"))
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let run = |args: &[&str], age: &str, fail_pem: &str| -> Output {
        Command::new(BIN)
            .args(args)
            .current_dir(root.join("secrets"))
            .env("PATH", &path)
            .env("OP_BIN", root.join("bin/op"))
            .env("SOPS_BIN", "sops")
            .env(
                "PERSONAL_MANIFEST",
                json!({"Brandons-MacBook-Pro": manifest["Brandons-MacBook-Pro"]}).to_string(),
            )
            .env("FIXTURE_ROOT", &root)
            .env("PERSONAL_AGE", root.join(age))
            .env("FAIL_PEM", fail_pem)
            .output()
            .unwrap()
    };
    let decode = |path: &Path| -> Value {
        serde_json::from_slice(&stdout(
            Command::new("sops")
                .args(["decrypt", "--output-type", "json"])
                .arg(path)
                .env("SOPS_AGE_KEY_FILE", root.join("age.key")),
        ))
        .unwrap()
    };
    let original = fs::read(&personal).unwrap();
    for (failure, message) in [
        (
            run(&["personal", "unknown"], "age.key", ""),
            "unknown configuration",
        ),
        (
            run(&["broken"], "age.key", ""),
            "could not evaluate the sync configurations",
        ),
        (run(&[], "age.key", "yes"), "could not read pem"),
        (
            run(&["personal"], "wrong.key", ""),
            "could not decrypt prior store",
        ),
    ] {
        assert!(!failure.status.success());
        assert!(
            String::from_utf8_lossy(&failure.stderr).contains(message),
            "{failure:?}"
        );
        assert!(!String::from_utf8_lossy(&failure.stderr).contains("private evaluator diagnostic"));
        assert_eq!(fs::read(&personal).unwrap(), original);
        assert_eq!(fs::read(&other).unwrap(), prior_other);
    }
    let selected = run(&["personal", "Brandons-MacBook-Pro"], "age.key", "");
    assert!(selected.status.success(), "{selected:?}");
    assert_eq!(
        String::from_utf8(selected.stdout).unwrap().lines().count(),
        1
    );
    assert_eq!(
        decode(&personal),
        json!({"token":"synced", "data":"preserved\nPEM\n"})
    );
    assert_eq!(fs::read(&other).unwrap(), prior_other);

    for args in [&[][..], &["Brandons-MacBook-Pro", "other"][..]] {
        let result = run(args, "age.key", "");
        assert!(result.status.success(), "{result:?}");
        assert_eq!(String::from_utf8(result.stdout).unwrap().lines().count(), 2);
        assert_eq!(
            decode(&other),
            json!({"pem":"line 1\nline 2\n", "data":"preserved\nPEM\n", "obsolete":"drop"})
        );
    }
    assert_eq!(fs::read_dir(root.join("secrets")).unwrap().count(), 2);
}
