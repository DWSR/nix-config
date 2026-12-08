//! Fixed in-container helper entry point for the `sandbox-podman` adapter.
//!
//! The helper runs inside the approved sandbox image, never on the host, and
//! speaks only the typed helper protocol. This entry point accepts no
//! workload command until the framed keeper protocol is in place, and fails
//! closed instead of starting a workload outside that protocol.

use std::process::ExitCode;

use sandbox_podman::{version_line, HELPER_NAME};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    match args.as_slice() {
        [flag] if flag == "--version" || flag == "-V" => {
            println!("{}", version_line(HELPER_NAME));
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: {HELPER_NAME} [--version]");
            ExitCode::from(2)
        }
    }
}
