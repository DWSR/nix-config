use std::process::ExitCode;

fn main() -> ExitCode {
    eprintln!("sandbox-podman: worker runtime is not available in this build");
    ExitCode::FAILURE
}
