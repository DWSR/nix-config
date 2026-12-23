use std::env;
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode, Stdio};

fn main() -> ExitCode {
    let mut args = env::args_os();
    let _program = args.next();
    let Some(name) = args.next() else {
        eprintln!("lima-supervisor: expected INSTANCE CONFIG");
        return ExitCode::from(2);
    };
    let Some(config) = args.next() else {
        eprintln!("lima-supervisor: expected INSTANCE CONFIG");
        return ExitCode::from(2);
    };
    if args.next().is_some() {
        eprintln!("lima-supervisor: unexpected argument");
        return ExitCode::from(2);
    }

    let exists = Command::new("limactl")
        .args(["list", "--json"])
        .arg(&name)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !exists {
        let status = match Command::new("limactl")
            .args(["--tty=false", "create"])
            .arg(format!("--name={}", name.to_string_lossy()))
            .arg(config)
            .status()
        {
            Ok(status) => status,
            Err(error) => {
                eprintln!("lima-supervisor: cannot create Lima instance: {error}");
                return ExitCode::from(1);
            }
        };
        if !status.success() {
            return ExitCode::from(status.code().unwrap_or(1) as u8);
        }
    }

    let error = Command::new("limactl")
        .args(["--tty=false", "start", "--foreground"])
        .arg(name)
        .exec();
    eprintln!("lima-supervisor: cannot start Lima instance: {error}");
    ExitCode::from(1)
}
