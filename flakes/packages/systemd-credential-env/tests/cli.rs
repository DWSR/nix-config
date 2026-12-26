use std::fs;
use std::process::{Command, Stdio};

const WRAPPER: &str = env!("CARGO_BIN_EXE_systemd-credential-env");

#[test]
fn injects_credentials_and_replaces_itself() {
    let directory = std::env::temp_dir().join(format!(
        "systemd-credential-env-test-{}",
        std::process::id()
    ));
    fs::create_dir(&directory).unwrap();
    fs::write(directory.join("token"), b"token = \xff\n").unwrap();
    fs::write(directory.join("password"), b"secret").unwrap();
    fs::write(directory.join("binary"), b"has\0nul").unwrap();

    let child = Command::new(WRAPPER)
        .env("CREDENTIALS_DIRECTORY", &directory)
        .env("TOKEN", "old")
        .stdout(Stdio::piped())
        .args([
            "token=TOKEN",
            "password=_password2",
            "--",
            "/bin/sh",
            "-c",
            r#"printf '%s|%s|%s|%s|%s' "$$" "$TOKEN" "$_password2" "$1" "$2"; exit 42"#,
            "sh",
            "--",
            "arg=with spaces",
        ])
        .spawn()
        .unwrap();
    let pid = child.id();
    let output = child.wait_with_output().unwrap();

    for (mapping, diagnostic) in [
        ("../token=TOKEN", "expected a credential filename"),
        ("/token=TOKEN", "expected a credential filename"),
        ("token=1TOKEN", "invalid environment variable name"),
        ("token=API-TOKEN", "invalid environment variable name"),
        ("token=API TOKEN", "invalid environment variable name"),
        ("token=TOKEN\n", "invalid environment variable name"),
        ("token=TÖKEN", "invalid environment variable name"),
        ("token=", "invalid environment variable name"),
        ("token=X=Y", "invalid environment variable name"),
        ("missing=TOKEN", "cannot read credential"),
        ("binary=TOKEN", "contains a NUL byte"),
    ] {
        let rejected = Command::new(WRAPPER)
            .env("CREDENTIALS_DIRECTORY", &directory)
            .args([mapping, "--", "/bin/sh", "-c", "exit 0"])
            .output()
            .unwrap();
        assert_eq!(rejected.status.code(), Some(1), "{mapping}");
        assert!(
            String::from_utf8(rejected.stderr)
                .unwrap()
                .contains(diagnostic)
        );
    }

    fs::remove_dir_all(directory).unwrap();
    assert_eq!(output.status.code(), Some(42));
    assert_eq!(
        output.stdout,
        [
            format!("{pid}|").as_bytes(),
            b"token = \xff\n|secret|--|arg=with spaces"
        ]
        .concat()
    );
}

#[test]
fn requires_mappings_separator_command_and_credentials_directory() {
    for (args, diagnostic) in [
        (&["--", "/bin/sh"][..], "usage:"),
        (&["token=TOKEN", "/bin/sh"][..], "usage:"),
        (&["token=TOKEN", "--"][..], "usage:"),
        (
            &["token=TOKEN", "--", "/bin/sh"][..],
            "CREDENTIALS_DIRECTORY is not set or is empty",
        ),
    ] {
        let output = Command::new(WRAPPER)
            .env_remove("CREDENTIALS_DIRECTORY")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert!(
            String::from_utf8(output.stderr)
                .unwrap()
                .contains(diagnostic)
        );
    }
}
