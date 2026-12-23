use std::env;
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitStatus, Stdio};

fn main() {
    let args = env::args().skip(1).collect::<Vec<_>>();
    process::exit(run(&args));
}

fn run(args: &[String]) -> i32 {
    if args.len() < 4 {
        eprintln!("lima-deploy: usage: <command-name> <instance-name> <guest-system> <scratch-path> [--no-update-lock-file] [REPO]");
        return 2;
    }
    let (label, name, system, scratch) = (&args[0], &args[1], &args[2], &args[3]);
    let expected_scratch = match label.as_str() {
        "lima-vm-deploy" => "/tmp/lima-vm-deploy",
        "linux-builder-deploy" => "/tmp/linux-builder-deploy",
        _ => {
            eprintln!("lima-deploy: unsupported command name: {label}");
            return 2;
        }
    };
    if scratch != expected_scratch {
        eprintln!("{label}: invalid scratch path");
        return 2;
    }
    let mut no_update_lock_file = false;
    let mut repo = None;
    for argument in &args[4..] {
        if argument == "--no-update-lock-file" && !no_update_lock_file {
            no_update_lock_file = true;
        } else if !argument.starts_with("--") && repo.is_none() {
            repo = Some(PathBuf::from(argument));
        } else {
            eprintln!("{label}: unexpected argument: {argument}");
            return 2;
        }
    }
    if no_update_lock_file != (label == "linux-builder-deploy") {
        eprintln!("{label}: invalid lock-file switch mode");
        return 2;
    }
    let repo = match repo {
        Some(repo) => repo,
        None => match env::current_dir() {
            Ok(repo) => repo,
            Err(error) => {
                eprintln!("{label}: cannot determine current directory: {error}");
                return 1;
            }
        },
    };
    if !repo.join("flake.nix").is_file() || !repo.join("flake.lock").is_file() {
        eprintln!(
            "{label}: {} is not a locked flake (usage: {label} [REPO])",
            repo.display()
        );
        return 1;
    }
    let lima_home = match env::var("LIMA_HOME") {
        Ok(value) if !value.is_empty() => PathBuf::from(value),
        _ => {
            eprintln!("{label}: LIMA_HOME is not set");
            return 1;
        }
    };
    let ssh_config = lima_home.join(name).join("ssh.config");
    if !ssh_config.is_file() {
        eprintln!(
            "{label}: no ssh config at {}; is the instance running? try: limactl start {name}",
            ssh_config.display()
        );
        return 1;
    }
    let remote_host = format!("lima-{name}");
    let quoted_scratch = shell_quote(scratch);
    let setup = format!("rm -rf {quoted_scratch} && mkdir -p {quoted_scratch}");
    if let Err(status) = remote_status(&ssh_config, &remote_host, &setup, label) {
        return status;
    }
    if let Err(status) = stream_repo(&repo, &ssh_config, &remote_host, scratch, label) {
        return status;
    }
    let lock_flag = if no_update_lock_file {
        " --no-update-lock-file"
    } else {
        ""
    };
    let flake = shell_quote(&format!("{scratch}#{system}"));
    let switch = format!("nixos-rebuild switch --sudo{lock_flag} --flake {flake}");
    if let Err(status) = remote_status(&ssh_config, &remote_host, &switch, label) {
        return status;
    }
    println!("{label}: switched guest to '{system}'; scratch tree left at {scratch}.");
    0
}

fn remote_command(ssh_config: &Path, host: &str, command: &str) -> Command {
    let mut ssh = Command::new("ssh");
    ssh.arg("-F")
        .arg(ssh_config)
        .arg(host)
        .arg(command)
        .stdin(Stdio::null());
    ssh
}

fn remote_status(ssh_config: &Path, host: &str, command: &str, label: &str) -> Result<(), i32> {
    let status = remote_command(ssh_config, host, command)
        .status()
        .map_err(|error| {
            eprintln!("{label}: cannot run ssh: {error}");
            1
        })?;
    check_status(status)
}

fn stream_repo(
    repo: &Path,
    ssh_config: &Path,
    host: &str,
    scratch: &str,
    label: &str,
) -> Result<(), i32> {
    let mut tar = Command::new("tar")
        .args([
            "--exclude=.git",
            "--exclude=.direnv",
            "--exclude=result",
            "--exclude=result-*",
            "--exclude=.pre-commit-config.yaml",
            "--exclude=*.aac",
            "--exclude=*.mp4*",
            "--exclude=*.mp3",
            "-cf",
            "-",
            "-C",
        ])
        .arg(repo)
        .arg(".")
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| {
            eprintln!("{label}: cannot run tar: {error}");
            1
        })?;
    let tar_output = tar.stdout.take().unwrap();
    let mut gzip = match Command::new("gzip")
        .stdin(Stdio::from(tar_output))
        .stdout(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            let _ = tar.wait();
            eprintln!("{label}: cannot run gzip: {error}");
            return Err(1);
        }
    };
    let gzip_output = gzip.stdout.take().unwrap();
    let remote_extract = format!("tar -xzf - -C {}", shell_quote(scratch));
    let ssh_status = match remote_command(ssh_config, host, &remote_extract)
        .stdin(Stdio::from(gzip_output))
        .status()
    {
        Ok(status) => status,
        Err(error) => {
            let _ = gzip.wait();
            let _ = tar.wait();
            eprintln!("{label}: cannot run ssh: {error}");
            return Err(1);
        }
    };
    let gzip_status = gzip.wait().map_err(|error| {
        eprintln!("{label}: cannot wait for gzip: {error}");
        1
    })?;
    let tar_status = tar.wait().map_err(|error| {
        eprintln!("{label}: cannot wait for tar: {error}");
        1
    })?;
    for status in [ssh_status, gzip_status, tar_status] {
        check_status(status)?;
    }
    Ok(())
}

fn check_status(status: ExitStatus) -> Result<(), i32> {
    if status.success() {
        Ok(())
    } else {
        Err(status.code().unwrap_or(1))
    }
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}
