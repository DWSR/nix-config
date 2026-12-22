use std::fs;
use std::io::{self, Write};
use std::process::{self, Command, Stdio};

struct Options {
    auth_key_file: String,
    hostname: String,
    tag: String,
    tailscale: String,
    interval: String,
    once: bool,
}

fn value(args: &[String], index: usize, option: &str) -> Result<String, i32> {
    match args.get(index + 1).filter(|value| !value.is_empty()) {
        Some(value) => Ok(value.clone()),
        None => {
            eprintln!("mac-builder-tailscale-auth: missing value for {option}");
            Err(1)
        }
    }
}

fn parse(args: &[String]) -> Result<Options, i32> {
    let mut options = Options {
        auth_key_file: String::new(),
        hostname: String::new(),
        tag: String::new(),
        tailscale: String::new(),
        interval: "30".to_owned(),
        once: false,
    };
    let mut index = 0;
    while index < args.len() {
        let option = args[index].as_str();
        match option {
            "--auth-key-file" => {
                options.auth_key_file = value(args, index, option)?;
                index += 2;
            }
            "--hostname" => {
                options.hostname = value(args, index, option)?;
                index += 2;
            }
            "--tag" => {
                options.tag = value(args, index, option)?;
                index += 2;
            }
            "--tailscale" => {
                options.tailscale = value(args, index, option)?;
                index += 2;
            }
            "--interval" => {
                options.interval = value(args, index, option)?;
                index += 2;
            }
            "--once" => {
                options.once = true;
                index += 1;
            }
            argument => {
                eprintln!("unknown argument: {argument}");
                return Err(2);
            }
        }
    }
    if options.auth_key_file.is_empty()
        || options.hostname.is_empty()
        || options.tag.is_empty()
        || options.tailscale.is_empty()
    {
        eprintln!("required arguments: --auth-key-file, --hostname, --tag, --tailscale");
        return Err(2);
    }
    Ok(options)
}

fn report_stderr(stderr: &[u8]) {
    if !stderr.is_empty() {
        let _ = io::stderr().write_all(stderr);
    }
}

fn status_state(tailscale: &str) -> Result<String, ()> {
    let output = Command::new(tailscale)
        .args(["status", "--json"])
        .output()
        .map_err(|error| {
            eprintln!("{tailscale}: {error}");
            eprintln!("tailscale status failed");
        })?;
    report_stderr(&output.stderr);
    if !output.status.success() {
        eprintln!("tailscale status failed");
        return Err(());
    }

    let mut parser = Command::new("jq")
        .args(["-er", ".BackendState"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|error| {
            eprintln!("jq: {error}");
            eprintln!("invalid tailscale status response");
        })?;
    if let Some(mut stdin) = parser.stdin.take() {
        if stdin.write_all(&output.stdout).is_err() {
            eprintln!("invalid tailscale status response");
            return Err(());
        }
    }
    let parsed = parser.wait_with_output().map_err(|error| {
        eprintln!("jq: {error}");
        eprintln!("invalid tailscale status response");
    })?;
    if !parsed.status.success() {
        eprintln!("invalid tailscale status response");
        return Err(());
    }
    Ok(String::from_utf8_lossy(&parsed.stdout)
        .trim_end_matches('\n')
        .to_owned())
}

fn credential_key(path: &str) -> Result<String, ()> {
    let contents = fs::read_to_string(path).map_err(|_| {
        eprintln!("Tailscale auth credential missing or empty: {path}");
    })?;
    let key = contents.trim_end_matches('\n');
    if key.is_empty() {
        eprintln!("Tailscale auth credential missing or empty: {path}");
        return Err(());
    }
    Ok(key.to_owned())
}

fn iteration(options: &Options) -> bool {
    match fs::metadata(&options.auth_key_file) {
        Ok(metadata) if metadata.len() > 0 => {}
        _ => {
            eprintln!(
                "Tailscale auth credential missing or empty: {}",
                options.auth_key_file
            );
            return false;
        }
    }

    let state = match status_state(&options.tailscale) {
        Ok(state) => state,
        Err(()) => return false,
    };
    match state.as_str() {
        "Running" => true,
        "NeedsLogin" | "NeedsMachineAuth" | "Stopped" => {
            let key = match credential_key(&options.auth_key_file) {
                Ok(key) => key,
                Err(()) => return false,
            };
            eprintln!("FABRO_TAILSCALE_UP_ATTEMPT");
            match Command::new(&options.tailscale)
                .arg("up")
                .arg(format!(
                    "--auth-key={key}?ephemeral=true&preauthorized=true"
                ))
                .arg(format!("--advertise-tags={}", options.tag))
                .arg(format!("--hostname={}", options.hostname))
                .arg("--accept-dns=false")
                .status()
            {
                Ok(status) if status.success() => true,
                Err(error) => {
                    eprintln!("{}: {error}", options.tailscale);
                    eprintln!("tailscale up failed");
                    false
                }
                _ => {
                    eprintln!("tailscale up failed");
                    false
                }
            }
        }
        _ => {
            eprintln!("unsupported tailscale BackendState: {state}");
            false
        }
    }
}

fn run(options: Options) -> i32 {
    loop {
        let success = iteration(&options);
        if options.once {
            return if success { 0 } else { 1 };
        }
        if !success {
            eprintln!("Tailscale authentication iteration failed");
        }
        match Command::new("sleep").arg(&options.interval).status() {
            Ok(status) if status.success() => {}
            Ok(status) => return status.code().unwrap_or(1),
            Err(error) => {
                eprintln!("sleep: {error}");
                return 1;
            }
        }
    }
}

fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let options = match parse(&args) {
        Ok(options) => options,
        Err(status) => process::exit(status),
    };
    process::exit(run(options));
}
