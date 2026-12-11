use std::io;
use std::process::ExitCode;

fn main() -> ExitCode {
    if let Some("keeper") = std::env::args().nth(1).as_deref() {
        return run_keeper();
    }
    eprintln!(
        "sandbox-helper: expected the `keeper` subcommand from the fixed container entry point"
    );
    ExitCode::FAILURE
}

fn run_keeper() -> ExitCode {
    #[cfg(target_os = "linux")]
    if let Err(error) = clear_dumpable() {
        eprintln!("sandbox-helper: cannot clear process dumpability: {error}");
        return ExitCode::FAILURE;
    }

    let stdin = io::stdin();
    let stdout = io::stdout();
    match sandbox_podman::helper::keeper::run(stdin.lock(), stdout.lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("sandbox-helper: keeper protocol failure: {error}");
            ExitCode::FAILURE
        }
    }
}

/// A core-dumpable helper would expose workload bytes to host-side dump
/// collection, so the keeper refuses to serve if the process cannot be made
/// non-dumpable. The read-back is the control check: recent kernels no longer
/// make `/proc/<pid>` root-owned for a non-dumpable process, so the flag is
/// confirmed directly rather than inferred from directory ownership.
#[cfg(target_os = "linux")]
fn clear_dumpable() -> io::Result<()> {
    // SAFETY: the `prctl` dumpable operations take integer arguments and touch
    // no memory of ours.
    let status = unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    let dumpable = unsafe { libc::prctl(libc::PR_GET_DUMPABLE, 0, 0, 0, 0) };
    match dumpable {
        0 => Ok(()),
        1 => Err(io::Error::other("process stayed dumpable after PR_SET_DUMPABLE")),
        _ => Err(io::Error::last_os_error()),
    }
}
