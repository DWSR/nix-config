//! Fixed in-container helper entry point for the `sandbox-podman` adapter.
//!
//! The helper runs inside the approved sandbox image, never on the host. The
//! `keeper` subcommand is the fixed image entry point: it reads size-bounded
//! request frames from stdin, answers keeper control requests, and writes
//! typed response frames to stdout. It fails closed on a malformed frame and
//! never echoes rejected payloads.
//!
//! Workload (exec and workspace) frames share the same envelope but are
//! answered by the helper handlers delivered by the later exec and workspace
//! tasks; the keeper control entry point rejects them with a typed
//! `unsupported_operation` error until those handlers are wired in.

use std::io;
use std::process::ExitCode;

use sandbox_podman::helper_wire::serve;
use sandbox_podman::{version_line, HELPER_NAME};

fn usage() -> ExitCode {
    eprintln!("usage: {HELPER_NAME} [--version]");
    eprintln!("       {HELPER_NAME} keeper");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    match args.as_slice() {
        [flag] if flag == "--version" || flag == "-V" => {
            println!("{}", version_line(HELPER_NAME));
            ExitCode::SUCCESS
        }
        [command] if command == "keeper" => run_keeper(),
        _ => usage(),
    }
}

fn run_keeper() -> ExitCode {
    let stdin = io::stdin();
    let stdout = io::stdout();

    match serve(stdin.lock(), stdout.lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // `WireError` renders only structural details, never frame
            // payloads, so a rejected request cannot leak into the log.
            eprintln!("{HELPER_NAME}: keeper protocol error: {error:?}");
            ExitCode::from(3)
        }
    }
}
