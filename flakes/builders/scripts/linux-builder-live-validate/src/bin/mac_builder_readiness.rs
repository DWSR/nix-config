use std::process::{self, Command, Stdio};

struct Options {
    user: String,
    host: String,
    port: String,
    identity: Option<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            user: "nix-builder".to_owned(),
            host: "127.0.0.1".to_owned(),
            port: "2222".to_owned(),
            identity: None,
        }
    }
}

fn usage() -> &'static str {
    "mac-builder-readiness — check whether a mac-builder endpoint accepts aarch64-darwin builds\n\n\
Usage:\n  \
  mac-builder-readiness [--user USER] [--host HOST] [--port PORT] [--identity PATH]\n\n\
Options:\n  \
  --user USER        SSH user (default: nix-builder)\n  \
  --host HOST        Builder host/address (default: 127.0.0.1)\n  \
  --port PORT        SSH port (default: 2222)\n  \
  --identity PATH    Operator SSH private key (default: SSH agent)\n  \
  --help, -h         Show this help\n  \
  --version          Show version\n"
}

fn require_value<'a>(args: &'a [String], index: usize, option: &str) -> Result<&'a str, i32> {
    match args
        .get(index + 1)
        .map(String::as_str)
        .filter(|value| !value.is_empty() && !value.starts_with("--"))
    {
        Some(value) => Ok(value),
        None => {
            eprintln!("mac-builder-readiness: {option} requires a value");
            Err(2)
        }
    }
}

fn parse(args: &[String]) -> Result<Option<Options>, i32> {
    let mut options = Options::default();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--user" => {
                options.user = require_value(args, index, "--user")?.to_owned();
                index += 2;
            }
            "--host" => {
                options.host = require_value(args, index, "--host")?.to_owned();
                index += 2;
            }
            "--port" => {
                options.port = require_value(args, index, "--port")?.to_owned();
                index += 2;
            }
            "--identity" => {
                options.identity = Some(require_value(args, index, "--identity")?.to_owned());
                index += 2;
            }
            "--help" | "-h" => {
                eprint!("{}", usage());
                return Ok(None);
            }
            "--version" => {
                println!("mac-builder-readiness 0.1.0");
                return Ok(None);
            }
            option if option.starts_with("--") => {
                eprintln!("mac-builder-readiness: unknown option: {option}");
                return Err(2);
            }
            argument => {
                eprintln!("mac-builder-readiness: unexpected argument: {argument}");
                return Err(2);
            }
        }
    }
    Ok(Some(options))
}

fn ssh_args(options: &Options) -> Vec<String> {
    let mut args = vec!["-p".to_owned(), options.port.clone()];
    if let Some(identity) = &options.identity {
        args.extend(["-i".to_owned(), identity.clone()]);
    }
    args
}

fn run_check(options: Options) -> i32 {
    let endpoint = format!(
        "ssh-ng://{}@{}:{}",
        options.user, options.host, options.port
    );
    let store_endpoint = format!("ssh-ng://{}@{}", options.user, options.host);
    let ssh_args = ssh_args(&options);
    let target = format!("{}@{}", options.user, options.host);

    println!("mac-builder-readiness: endpoint {endpoint}");
    println!(
        "check 1/3: ssh ({}@{}:{})",
        options.user, options.host, options.port
    );
    let ssh_ok = Command::new("ssh")
        .args(&ssh_args)
        .arg(&target)
        .arg("true")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !ssh_ok {
        println!("  FAIL");
        eprintln!("mac-builder-readiness: FAILED: ssh");
        return 1;
    }
    println!("  OK");

    println!("check 2/3: remote builtins.currentSystem == aarch64-darwin");
    let remote = Command::new("ssh")
        .args(&ssh_args)
        .arg(&target)
        .arg("nix eval --raw --impure --expr builtins.currentSystem")
        .stderr(Stdio::null())
        .output();
    let remote_system = match remote {
        Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout)
            .trim_end_matches('\n')
            .to_owned(),
        _ => {
            println!("  FAIL (ssh error)");
            eprintln!("mac-builder-readiness: FAILED: currentSystem");
            return 1;
        }
    };
    if remote_system != "aarch64-darwin" {
        println!("  FAIL (got {remote_system})");
        eprintln!("mac-builder-readiness: FAILED: currentSystem");
        return 1;
    }
    println!("  OK ({remote_system})");

    println!("check 3/3: nix store ping ({store_endpoint})");
    let store_ok = Command::new("nix")
        .args(["store", "ping", "--store", &store_endpoint])
        .env("NIX_SSHOPTS", ssh_args.join(" "))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !store_ok {
        println!("  FAIL");
        eprintln!("mac-builder-readiness: FAILED: store-ping");
        return 1;
    }
    println!("  OK");
    println!("mac-builder-readiness: READY");
    0
}

fn run(args: &[String]) -> i32 {
    match parse(args) {
        Ok(Some(options)) => run_check(options),
        Ok(None) => 0,
        Err(status) => status,
    }
}

fn main() {
    process::exit(run(&std::env::args().skip(1).collect::<Vec<_>>()));
}
