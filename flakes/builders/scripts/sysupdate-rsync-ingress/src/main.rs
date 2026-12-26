use std::{env, process::ExitCode};

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    match (args.next().as_deref(), args.next()) {
        (Some("--version" | "-V"), None) => {
            println!("sysupdate-rsync-ingress {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        (Some("--help" | "-h"), None) | (None, None) => {
            println!("Usage: sysupdate-rsync-ingress --version | --help");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("sysupdate-rsync-ingress: unsupported arguments");
            ExitCode::from(2)
        }
    }
}
