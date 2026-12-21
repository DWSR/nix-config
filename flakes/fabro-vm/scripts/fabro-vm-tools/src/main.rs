use std::env;
use std::fs;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let result = match args.next().as_deref() {
        Some("sandbox-image-load") => image_load(args.collect()),
        Some("sandbox-image-keep") => image_keep(args.collect()),
        Some(other) => Err((2, format!("fabro-vm-tools: unknown command: {other}"))),
        None => Err((
            2,
            "fabro-vm-tools: expected sandbox-image-load|sandbox-image-keep".to_owned(),
        )),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, message)) => {
            eprintln!("{message}");
            ExitCode::from(code as u8)
        }
    }
}

fn image_load(args: Vec<String>) -> Result<(), (i32, String)> {
    if args.len() != 3 {
        return Err((2, "fabro-sandbox-image-load: usage: fabro-sandbox-image-load <image-name> <archive> <digest-file>".to_owned()));
    }
    let (name, archive, digest_file) = (&args[0], &args[1], &args[2]);
    let loaded = Command::new("podman")
        .args(["load", "-i", archive])
        .status()
        .map_err(|error| {
            (
                1,
                format!(
                    "fabro-sandbox-image-load: podman load failed for archive: {archive}: {error}"
                ),
            )
        })?;
    if !loaded.success() {
        return Err((
            1,
            format!("fabro-sandbox-image-load: podman load failed for archive: {archive}"),
        ));
    }
    let digest = fs::read_to_string(digest_file).map_err(|_| {
        (
            1,
            format!("fabro-sandbox-image-load: declared digest file is missing: {digest_file}"),
        )
    })?;
    let digest = digest.trim();
    let reference = format!("{name}@{digest}");
    if !image_exists(&reference)? {
        return Err((1, format!("fabro-sandbox-image-load: loaded image does not resolve by digest reference: {reference}")));
    }
    let digest_output = env::var("FABRO_SANDBOX_DIGEST_OUTPUT")
        .unwrap_or_else(|_| "/run/fabro-sandbox/digest".to_owned());
    fs::write(&digest_output, format!("{digest}\n")).map_err(|error| {
        (
            1,
            format!("fabro-sandbox-image-load: could not record digest: {error}"),
        )
    })?;
    let mut permissions = fs::metadata(&digest_output)
        .map_err(|error| {
            (
                1,
                format!("fabro-sandbox-image-load: could not set digest permissions: {error}"),
            )
        })?
        .permissions();
    use std::os::unix::fs::PermissionsExt;
    permissions.set_mode(0o644);
    fs::set_permissions(&digest_output, permissions).map_err(|error| {
        (
            1,
            format!("fabro-sandbox-image-load: could not set digest permissions: {error}"),
        )
    })?;
    Ok(())
}

fn image_keep(args: Vec<String>) -> Result<(), (i32, String)> {
    if args.len() != 2 {
        return Err((
            2,
            "fabro-sandbox-image-keep: usage: fabro-sandbox-image-keep <image-name> <digest-file>"
                .to_owned(),
        ));
    }
    let (name, digest_file) = (&args[0], &args[1]);
    if !Path::new(digest_file).is_file() {
        return Err((
            1,
            format!("fabro-sandbox-image-keep: declared digest file is missing: {digest_file}"),
        ));
    }
    let digest = fs::read_to_string(digest_file).map_err(|error| {
        (
            1,
            format!("fabro-sandbox-image-keep: could not read digest file: {error}"),
        )
    })?;
    let reference = format!("{name}@{}", digest.trim());
    if !image_exists(&reference)? {
        return Err((1, format!("fabro-sandbox-image-keep: loaded image does not resolve by digest reference: {reference}")));
    }
    let cleanup = Command::new("podman")
        .args(["rm", "--force", "--ignore", "fabro-sandbox-image-keep"])
        .stdout(Stdio::null())
        .status()
        .map_err(|error| {
            (
                1,
                format!("fabro-sandbox-image-keep: could not remove stale keeper: {error}"),
            )
        })?;
    if !cleanup.success() {
        return Err((
            1,
            "fabro-sandbox-image-keep: could not remove stale keeper".to_owned(),
        ));
    }
    let status = Command::new("podman")
        .args([
            "run",
            "--rm",
            "--name",
            "fabro-sandbox-image-keep",
            "--pull=never",
            "--label",
            "dev.fabro.sandbox.keep=true",
        ])
        .arg(reference)
        .args([
            "/bin/bash",
            "-c",
            "trap 'exit 0' TERM; sleep infinity & wait",
        ])
        .status()
        .map_err(|error| {
            (
                1,
                format!("fabro-sandbox-image-keep: podman run failed: {error}"),
            )
        })?;
    if !status.success() {
        return Err((
            status.code().unwrap_or(1),
            "fabro-sandbox-image-keep: podman run failed".to_owned(),
        ));
    }
    Ok(())
}

fn image_exists(reference: &str) -> Result<bool, (i32, String)> {
    let status = Command::new("podman")
        .args(["image", "exists", reference])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| {
            (
                1,
                format!("fabro-vm-tools: could not run podman image exists: {error}"),
            )
        })?;
    Ok(status.success())
}
