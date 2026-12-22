use std::env;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

struct Config {
    client_key_path: PathBuf,
    host_key_path: PathBuf,
    machines_file: PathBuf,
    digest_file: PathBuf,
    image_name: String,
    podman: String,
    store_root: String,
}

impl Config {
    fn from_env() -> Self {
        Self {
            client_key_path: env_path(
                "FABRO_BUILD_SMOKE_CLIENT_KEY",
                option_env!("FABRO_BUILD_SMOKE_DEFAULT_CLIENT_KEY")
                    .unwrap_or("/run/secrets/build-client-key"),
            ),
            host_key_path: env_path(
                "FABRO_BUILD_SMOKE_HOST_KEY",
                option_env!("FABRO_BUILD_SMOKE_DEFAULT_HOST_KEY")
                    .unwrap_or("/run/secrets/build-host-key"),
            ),
            machines_file: env_path(
                "FABRO_BUILD_SMOKE_MACHINES",
                option_env!("FABRO_BUILD_SMOKE_DEFAULT_MACHINES")
                    .unwrap_or("/run/fabro-darwin-builders/machines"),
            ),
            digest_file: env_path(
                "FABRO_BUILD_SMOKE_DIGEST",
                option_env!("FABRO_BUILD_SMOKE_DEFAULT_DIGEST")
                    .unwrap_or("/run/fabro-sandbox/digest"),
            ),
            image_name: env_value(
                "FABRO_BUILD_SMOKE_IMAGE",
                option_env!("FABRO_BUILD_SMOKE_DEFAULT_IMAGE").unwrap_or("localhost/fabro-sandbox"),
            ),
            podman: env_value(
                "FABRO_BUILD_SMOKE_PODMAN",
                option_env!("FABRO_BUILD_SMOKE_DEFAULT_PODMAN").unwrap_or("podman"),
            ),
            store_root: env_value(
                "FABRO_BUILD_SMOKE_STORE_ROOT",
                option_env!("FABRO_BUILD_SMOKE_DEFAULT_STORE_ROOT").unwrap_or("/nix/store"),
            ),
        }
    }
}

fn env_value(name: &str, default: &str) -> String {
    env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| default.to_owned())
}

fn env_path(name: &str, default: &str) -> PathBuf {
    PathBuf::from(env_value(name, default))
}

fn fail(step: &str, message: impl std::fmt::Display) -> i32 {
    eprintln!("FAILED: {step}: {message}");
    1
}

fn readable_nonempty(path: &Path, step: &str) -> Result<(), i32> {
    let file = File::open(path).map_err(|_| {
        fail(
            step,
            format!("missing or unreadable path {}", path.display()),
        )
    })?;
    let size = file.metadata().map_err(|_| {
        fail(
            step,
            format!("missing or unreadable path {}", path.display()),
        )
    })?;
    if size.len() == 0 {
        return Err(fail(step, format!("empty path {}", path.display())));
    }
    Ok(())
}

fn image_ref(args: &[String], config: &Config) -> Result<String, i32> {
    if args.len() > 1 {
        return Err(fail("Usage", "fabro-darwin-build-smoke [IMAGE_REF]"));
    }
    if let Some(image_ref) = args.first().filter(|image_ref| !image_ref.is_empty()) {
        return Ok(image_ref.clone());
    }

    let mut file = File::open(&config.digest_file).map_err(|_| {
        fail(
            "Step 1",
            format!(
                "missing or unreadable path {}",
                config.digest_file.display()
            ),
        )
    })?;
    let mut digest = String::new();
    file.read_to_string(&mut digest).map_err(|_| {
        fail(
            "Step 1",
            format!("cannot read {}", config.digest_file.display()),
        )
    })?;
    let digest = digest.trim_end_matches('\n');
    if digest.is_empty() {
        return Err(fail(
            "Step 1",
            format!("empty digest in {}", config.digest_file.display()),
        ));
    }
    Ok(format!("{}@{digest}", config.image_name))
}

fn guest_output(config: &Config, image_ref: &str) -> Result<Output, i32> {
    const GUEST_SCRIPT: &str = r#"set -euo pipefail
nix_expr='derivation { name = "fabro-darwin-build-smoke"; system = "aarch64-darwin"; builder = "/bin/sh"; args = [ "-c" "echo ok > $out" ]; }'
nix build --no-link --print-out-paths --expr "$nix_expr"
"#;
    Command::new(&config.podman)
        .args(["run", "--rm", image_ref, "/bin/bash", "-c", GUEST_SCRIPT])
        .output()
        .map_err(|error| {
            eprintln!("{}: {error}", config.podman);
            fail("Step 2", "podman/Nix Darwin build failed")
        })
}

fn report_child_stderr(output: &Output) {
    if !output.stderr.is_empty() {
        let _ = io::stderr().write_all(&output.stderr);
    }
}

fn last_nonempty_line(output: &[u8]) -> String {
    String::from_utf8_lossy(output)
        .split_terminator('\n')
        .rfind(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .to_owned()
}

fn verify_guest_path(config: &Config, image_ref: &str, store_path: &str) -> Result<(), i32> {
    let output = Command::new(&config.podman)
        .args([
            "run",
            "--rm",
            image_ref,
            "/bin/bash",
            "-c",
            "test -e \"$1\"",
            "--",
            store_path,
        ])
        .output()
        .map_err(|error| {
            eprintln!("{}: {error}", config.podman);
            fail(
                "Step 3",
                format!("store path does not exist in guest: {store_path}"),
            )
        })?;
    report_child_stderr(&output);
    if !output.status.success() {
        return Err(fail(
            "Step 3",
            format!("store path does not exist in guest: {store_path}"),
        ));
    }
    Ok(())
}

fn run(args: &[String], config: &Config) -> i32 {
    let image_ref = match image_ref(args, config) {
        Ok(image_ref) => image_ref,
        Err(status) => return status,
    };

    println!("STEP 1: Preflight");
    for path in [&config.client_key_path, &config.host_key_path] {
        if let Err(status) = readable_nonempty(path, "Step 1") {
            return status;
        }
    }
    if let Err(status) = readable_nonempty(&config.machines_file, "Step 1") {
        return status;
    }
    let machines = match fs::read(&config.machines_file) {
        Ok(machines) => String::from_utf8_lossy(&machines).into_owned(),
        Err(_) => {
            return fail(
                "Step 1",
                format!("cannot read {}", config.machines_file.display()),
            );
        }
    };
    if !machines
        .split_whitespace()
        .any(|field| field == "aarch64-darwin")
    {
        return fail(
            "Step 1",
            format!(
                "path {} does not include an aarch64-darwin entry",
                config.machines_file.display()
            ),
        );
    }

    println!("STEP 2: Build Darwin derivation");
    let output = match guest_output(config, &image_ref) {
        Ok(output) => output,
        Err(status) => return status,
    };
    report_child_stderr(&output);
    if !output.status.success() {
        return fail("Step 2", "podman/Nix Darwin build failed");
    }
    let store_path = last_nonempty_line(&output.stdout);
    if !store_path.starts_with(&format!("{}/", config.store_root)) {
        return fail(
            "Step 2",
            format!("build did not report a guest store path: {store_path}"),
        );
    }

    println!("STEP 3: Verify guest store path");
    if let Err(status) = verify_guest_path(config, &image_ref, &store_path) {
        return status;
    }
    println!("Darwin build smoke output: {store_path}");
    0
}

fn main() {
    process::exit(run(
        &env::args().skip(1).collect::<Vec<_>>(),
        &Config::from_env(),
    ));
}
