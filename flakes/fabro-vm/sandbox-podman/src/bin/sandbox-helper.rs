use std::process::ExitCode;

fn main() -> ExitCode {
    eprintln!("sandbox-helper: guest runtime is not available in this build");
    ExitCode::FAILURE
}
