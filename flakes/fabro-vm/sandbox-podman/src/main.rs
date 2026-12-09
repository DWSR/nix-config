//! Worker entry point for the `sandbox-podman` iii adapter.
//!
//! The process takes its engine address, namespace, and worker name from
//! `III_URL`, `III_NAMESPACE`, and `III_WORKER_NAME` as described by the
//! adapter design. It connects with the SDK's managed identity and stays
//! resident so the engine can bind the process while the adapter handlers are
//! composed.

use std::process::ExitCode;

use iii_sdk::{register_worker_from_env, InitOptions};
use sandbox_podman::{version_line, WORKER_NAME};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    match args.as_slice() {
        [] => run_worker(),
        [flag] if flag == "--version" || flag == "-V" => {
            println!("{}", version_line(WORKER_NAME));
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: {WORKER_NAME} [--version]");
            ExitCode::from(2)
        }
    }
}

fn run_worker() -> ExitCode {
    let _worker = register_worker_from_env(InitOptions::default());

    // register_worker owns a non-daemon connection thread; park this thread so
    // the process stays resident until the supervisor terminates it.
    loop {
        std::thread::park();
    }
}
