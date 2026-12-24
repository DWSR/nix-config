use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::os::unix::{ffi::OsStringExt, process::ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

fn main() {
    let mut args = env::args_os().skip(1);
    let Some(hooks_dir) = args.next() else {
        usage();
    };
    let Some(stage) = args.next() else {
        usage();
    };
    let hook_args = args.collect::<Vec<_>>();
    std::process::exit(dispatch(Path::new(&hooks_dir), &stage, &hook_args));
}

fn usage() -> ! {
    eprintln!("usage: git-hook-dispatcher <hooks-dir> <stage> [hook-args ...]");
    std::process::exit(2);
}

fn dispatch(hooks_dir: &Path, stage: &OsStr, args: &[OsString]) -> i32 {
    let global_dir = hooks_dir.join(format!("{}.d", stage.to_string_lossy()));
    if let Ok(entries) = fs::read_dir(global_dir) {
        let mut hooks = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| !name.to_string_lossy().starts_with('.'))
                    && is_executable(path)
            })
            .collect::<Vec<_>>();
        hooks.sort();

        for hook in hooks {
            let status = match Command::new(&hook).args(args).status() {
                Ok(status) => status,
                Err(error) => {
                    eprintln!("{}: {error}", hook.display());
                    eprintln!("hook failed: {}", hook_name(&hook));
                    return spawn_error_code(&error);
                }
            };
            if !status.success() {
                eprintln!("hook failed: {}", hook_name(&hook));
                return status_code(status);
            }
        }
    }

    let local_hook = git_dir()
        .unwrap_or_else(|| PathBuf::from("/"))
        .join("hooks")
        .join(stage);
    if is_executable(&local_hook) {
        let error = Command::new(&local_hook).args(args).exec();
        eprintln!("{}: {error}", local_hook.display());
        return spawn_error_code(&error);
    }

    0
}

fn git_dir() -> Option<PathBuf> {
    let output = Command::new("git")
        .args(["rev-parse", "--git-dir"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }

    let mut path = output.stdout;
    while matches!(path.last(), Some(b'\n' | b'\r')) {
        path.pop();
    }
    Some(PathBuf::from(OsString::from_vec(path)))
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path)
        .is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
}

fn hook_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_else(|| path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn status_code(status: ExitStatus) -> i32 {
    status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(1))
}

fn spawn_error_code(error: &std::io::Error) -> i32 {
    if error.kind() == std::io::ErrorKind::NotFound {
        127
    } else {
        126
    }
}
