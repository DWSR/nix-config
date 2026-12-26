use std::env;
use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

const USAGE: &str = "usage: systemd-credential-env credential=ENV_VAR [...] -- command [args...]";
const INVALID_MAPPING: &str = "expected a credential filename in credential=ENV_VAR";
const INVALID_VARIABLE: &str = "invalid environment variable name: expected [A-Za-z_][A-Za-z0-9_]*";

fn exec() -> Result<(), String> {
    let mut args = env::args_os().skip(1);
    let mappings: Vec<_> = args.by_ref().take_while(|arg| arg != "--").collect();
    let program = args
        .next()
        .filter(|program| !program.is_empty() && !mappings.is_empty())
        .ok_or(USAGE)?;

    let directory = env::var_os("CREDENTIALS_DIRECTORY")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .ok_or("CREDENTIALS_DIRECTORY is not set or is empty")?;

    let mut command = Command::new(&program);
    command.args(args);

    for mapping in &mappings {
        let (credential, variable) = mapping
            .to_str()
            .and_then(|mapping| mapping.split_once('='))
            .ok_or(INVALID_MAPPING)?;
        if credential.is_empty() || matches!(credential, "." | "..") || credential.contains('/') {
            return Err(INVALID_MAPPING.into());
        }
        let mut bytes = variable.bytes();
        if !matches!(bytes.next(), Some(b'A'..=b'Z' | b'a'..=b'z' | b'_'))
            || !bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            return Err(INVALID_VARIABLE.into());
        }

        let value = fs::read(directory.join(credential))
            .map_err(|err| format!("cannot read credential {credential:?}: {err}"))?;
        if value.contains(&0) {
            return Err(format!("credential {credential:?} contains a NUL byte"));
        }
        command.env(variable, OsString::from_vec(value));
    }

    let err = command.exec();
    Err(format!("cannot exec {program:?}: {err}"))
}

fn main() -> ExitCode {
    match exec() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("systemd-credential-env: {err}");
            ExitCode::FAILURE
        }
    }
}
