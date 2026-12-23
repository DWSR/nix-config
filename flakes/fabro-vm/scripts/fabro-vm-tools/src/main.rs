use std::env;
use std::fs;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::Duration;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let result = match args.next().as_deref() {
        Some("sandbox-image-load") => image_load(args.collect()),
        Some("sandbox-image-keep") => image_keep(args.collect()),
        Some("sandbox-smoke") => smoke(args.collect()),
        Some("sandbox-env-reconcile") => reconcile(args.collect()),
        Some("sandbox-verify") => verify(args.collect()),
        Some("health-check") => health_check(args.collect()),
        Some(other) => Err((2, format!("fabro-vm-tools: unknown command: {other}"))),
        None => Err((
            2,
            "fabro-vm-tools: expected sandbox-image-load|sandbox-image-keep|sandbox-smoke|sandbox-env-reconcile|sandbox-verify|health-check"
                .to_owned(),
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

fn health_check(args: Vec<String>) -> Result<(), (i32, String)> {
    const USAGE: &str = "fabro-vm-tools health-check: usage: <url> <attempts> <delay-ms> <name> <failure-path> [--report-probes]";
    if !(5..=6).contains(&args.len()) {
        return Err((2, USAGE.to_owned()));
    }
    let attempts = args[1]
        .parse::<u32>()
        .ok()
        .filter(|attempts| *attempts > 0)
        .ok_or_else(|| (2, USAGE.to_owned()))?;
    let delay_ms = args[2]
        .parse::<u64>()
        .map_err(|_| (2, USAGE.to_owned()))?;
    let report_probes = match args.get(5).map(String::as_str) {
        None => false,
        Some("--report-probes") => true,
        Some(_) => return Err((2, USAGE.to_owned())),
    };
    let (url, name, failure_path) = (&args[0], &args[3], &args[4]);

    for attempt in 1..=attempts {
        let healthy = Command::new("curl")
            .args([
                "-fsS",
                "--connect-timeout",
                "2",
                "--max-time",
                "4",
                "-o",
                "/dev/null",
                url,
            ])
            .status()
            .is_ok_and(|status| status.success());
        if healthy {
            return Ok(());
        }
        if report_probes {
            eprintln!("{name}: probe {attempt}/{attempts} failed, retrying");
        }
        if attempt < attempts && delay_ms > 0 {
            thread::sleep(Duration::from_millis(delay_ms));
        }
    }
    Err((1, format!("{name}: {failure_path} never returned 200")))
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

fn smoke(args: Vec<String>) -> Result<(), (i32, String)> {
    if args.is_empty() || args.len() > 2 {
        return Err((
            2,
            "fabro-sandbox-smoke: usage: fabro-sandbox-smoke [image-reference]".to_owned(),
        ));
    }
    let name = &args[0];
    let reference = if let Some(reference) = args.get(1) {
        reference.clone()
    } else {
        let digest = fs::read_to_string("/run/fabro-sandbox/digest")
            .map_err(|_| (1, "fabro-sandbox-smoke: image reference unavailable: digest file is missing: /run/fabro-sandbox/digest".to_owned()))?;
        format!("{name}@{}", digest.trim())
    };
    let probes = [
        ("home", r#"test -n "$HOME"; test -d "$HOME"; test -w "$HOME""#),
        ("usr-bin-env", r#"/usr/bin/env sh -c "exit 0""#),
        ("tools", "bash --version; git --version; gh --version; python3 --version; command -v find; command -v grep; command -v nix; command -v setsid"),
        ("agent-tools", "rg --version; awk --version; jq --version; curl --version; sed --version"),
        ("certs", "test -s /etc/ssl/certs/ca-bundle.crt"),
        ("store", "test -e /nix/store; ls /nix/store"),
        ("daemon", "nix store ping"),
        ("nix-registry", "nix registry list >/dev/null"),
    ];
    for (step, command) in probes {
        println!("fabro-sandbox-smoke: [{step}] {command}");
        let result = Command::new("podman")
            .args(["run", "--rm", &reference, "/bin/bash", "-c", command])
            .status()
            .map_err(|_| {
                (
                    1,
                    format!("fabro-sandbox-smoke: step {step} failed (ref={reference})"),
                )
            })?;
        if !result.success() {
            return Err((
                1,
                format!("fabro-sandbox-smoke: step {step} failed (ref={reference})"),
            ));
        }
    }
    if env::var("FABRO_SANDBOX_SMOKE_NETWORK").as_deref() == Ok("1") {
        let step = "nix-shell";
        let command = "nix shell nixpkgs#hello --command hello";
        println!("fabro-sandbox-smoke: [{step}] {command}");
        let result = Command::new("podman")
            .args(["run", "--rm", &reference, "/bin/bash", "-c", command])
            .status()
            .map_err(|_| {
                (
                    1,
                    format!("fabro-sandbox-smoke: step {step} failed (ref={reference})"),
                )
            })?;
        if !result.success() {
            return Err((
                1,
                format!("fabro-sandbox-smoke: step {step} failed (ref={reference})"),
            ));
        }
    }
    println!("fabro-sandbox-smoke: all steps passed (ref={reference})");
    Ok(())
}

fn reconcile(args: Vec<String>) -> Result<(), (i32, String)> {
    if args.len() != 1 {
        return Err((
            2,
            "fabro-sandbox-env-reconcile: usage: fabro-sandbox-env-reconcile <image-name>"
                .to_owned(),
        ));
    }
    let name = &args[0];
    let api_base =
        env::var("FABRO_API_BASE").unwrap_or_else(|_| "http://127.0.0.1:32276/api/v1".to_owned());
    let endpoint = format!("{}/environments/default", api_base.trim_end_matches('/'));
    let token = env::var("FABRO_DEV_TOKEN")
        .ok()
        .filter(|token| !token.is_empty())
        .ok_or_else(|| {
            (
                1,
                "fabro-sandbox-env-reconcile: FABRO_DEV_TOKEN must be set (sops fabro-env)"
                    .to_owned(),
            )
        })?;
    let digest_file = env::var("FABRO_SANDBOX_DIGEST_FILE")
        .unwrap_or_else(|_| "/run/fabro-sandbox/digest".to_owned());
    let digest = fs::read_to_string(&digest_file).map_err(|_| {
        (
            1,
            format!("fabro-sandbox-env-reconcile: declared digest file is missing: {digest_file}"),
        )
    })?;
    let reference = format!("{name}@{}", digest.trim());

    let get = Command::new("curl")
        .args(["-sS", "-w", "\n%{http_code}", "-H"])
        .arg(format!("Authorization: Bearer {token}"))
        .arg(&endpoint)
        .output()
        .map_err(|_| (1, format!("fabro-sandbox-env-reconcile: GET {endpoint} failed (transport error): declared={reference}")))?;
    let (body, status) = response_parts(&get.stdout).ok_or_else(|| {
        (1, format!("fabro-sandbox-env-reconcile: GET {endpoint} failed (transport error): declared={reference}"))
    })?;
    if !get.status.success() {
        return Err((1, format!("fabro-sandbox-env-reconcile: GET {endpoint} failed (transport error): declared={reference}")));
    }
    if status == "404" {
        return Err((
            1,
            format!("fabro-sandbox-env-reconcile: declared={reference} persisted=<missing>"),
        ));
    }
    let document: serde_json::Value = serde_json::from_slice(body).map_err(|_| {
        (1, format!("fabro-sandbox-env-reconcile: GET {endpoint} failed (HTTP {status}): declared={reference} persisted=<unknown>"))
    })?;
    let persisted = document
        .pointer("/image/docker")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned();
    if status != "200" {
        return Err((1, format!("fabro-sandbox-env-reconcile: GET {endpoint} failed (HTTP {status}): declared={reference} persisted={}", if persisted.is_empty() { "<unknown>" } else { &persisted })));
    }
    if persisted == reference {
        println!(
            "fabro-sandbox-env-reconcile: default environment already at {reference} (no change)"
        );
        return Ok(());
    }
    let revision = document
        .get("revision")
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| value.to_string())
        })
        .unwrap_or_else(|| "null".to_owned());
    let mut updated = document;
    if let Some(object) = updated.as_object_mut() {
        object.remove("id");
        object.remove("revision");
    }
    let image = updated.get_mut("image").and_then(serde_json::Value::as_object_mut)
        .ok_or_else(|| (1, format!("fabro-sandbox-env-reconcile: GET {endpoint} failed (HTTP 200): declared={reference} persisted={persisted}")))?;
    image.insert(
        "docker".to_owned(),
        serde_json::Value::String(reference.clone()),
    );
    let body = serde_json::to_string(&updated).map_err(|error| {
        (
            1,
            format!("fabro-sandbox-env-reconcile: could not serialize environment: {error}"),
        )
    })?;
    let put = Command::new("curl")
        .args(["-sS", "-w", "\n%{http_code}", "-X", "PUT", "-H"])
        .arg(format!("Authorization: Bearer {token}"))
        .args(["-H"])
        .arg(format!("If-Match: {revision:?}"))
        .args(["-H", "Content-Type: application/json", "--data-binary"])
        .arg(body)
        .arg(&endpoint)
        .output()
        .map_err(|_| (1, format!("fabro-sandbox-env-reconcile: PUT {endpoint} failed (transport error): declared={reference} persisted={persisted}")))?;
    let (_, put_status) = response_parts(&put.stdout).ok_or_else(|| {
        (1, format!("fabro-sandbox-env-reconcile: PUT {endpoint} failed (transport error): declared={reference} persisted={persisted}"))
    })?;
    if !put.status.success() {
        return Err((1, format!("fabro-sandbox-env-reconcile: PUT {endpoint} failed (transport error): declared={reference} persisted={persisted}")));
    }
    if put_status != "200" {
        return Err((1, format!("fabro-sandbox-env-reconcile: PUT {endpoint} failed (HTTP {put_status}): declared={reference} persisted={persisted}")));
    }
    println!("fabro-sandbox-env-reconcile: default environment updated to {reference}");
    Ok(())
}

fn response_parts(response: &[u8]) -> Option<(&[u8], &str)> {
    let split = response.iter().rposition(|byte| *byte == b'\n')?;
    Some((
        &response[..split],
        std::str::from_utf8(&response[split + 1..]).ok()?,
    ))
}

fn verify(args: Vec<String>) -> Result<(), (i32, String)> {
    if args.len() < 4 {
        return Err((2, "fabro-sandbox-verify: usage: fabro-sandbox-verify <name> <archive> <digest-path> <smoke-bin> <reproducibility|wiring|smoke|all|--help|--version>".to_owned()));
    }
    let (name, archive, digest_path, smoke_bin) = (&args[0], &args[1], &args[2], &args[3]);
    let command = args.get(4).map(String::as_str).unwrap_or("");
    if command == "--help" || command == "-h" {
        println!("fabro-sandbox-verify: reproducibility | wiring | smoke | all");
        println!("Environment overrides:");
        println!("  FABRO_SANDBOX_ARCHIVE");
        println!("  FABRO_SANDBOX_DIGEST_PATH");
        println!("  FABRO_SANDBOX_DIGEST_FILE");
        println!("  FABRO_API_BASE");
        println!("  FABRO_DEV_TOKEN");
        println!("  FABRO_SANDBOX_SMOKE_BIN");
        return Ok(());
    }
    if command == "--version" || command == "-V" {
        println!("fabro-sandbox-verify 0.1.0");
        return Ok(());
    }
    let name = env::var("FABRO_SANDBOX_NAME").unwrap_or_else(|_| name.clone());
    let archive = env::var("FABRO_SANDBOX_ARCHIVE").unwrap_or_else(|_| archive.clone());
    let digest_path = env::var("FABRO_SANDBOX_DIGEST_PATH").unwrap_or_else(|_| digest_path.clone());
    let smoke_bin = env::var("FABRO_SANDBOX_SMOKE_BIN").unwrap_or_else(|_| smoke_bin.clone());
    let digest_file = env::var("FABRO_SANDBOX_DIGEST_FILE")
        .unwrap_or_else(|_| "/run/fabro-sandbox/digest".to_owned());
    let api_base =
        env::var("FABRO_API_BASE").unwrap_or_else(|_| "http://127.0.0.1:32276/api/v1".to_owned());
    if command == "reproducibility" || command == "all" {
        verify_reproducibility(&archive, &digest_path)?;
    }
    if command == "wiring" || command == "all" {
        verify_wiring(&name, &digest_file, &api_base)?;
    }
    if command == "smoke" || command == "all" {
        verify_smoke(&smoke_bin)?;
    }
    if !["reproducibility", "wiring", "smoke", "all"].contains(&command) {
        return verify_error(
            "invalid_arguments",
            format!("unknown subcommand: {command} (expected: reproducibility|wiring|smoke|all)"),
        );
    }
    if command == "all" {
        println!("fabro-sandbox-verify: all checks passed");
    }
    Ok(())
}

fn verify_reproducibility(archive: &str, digest_path: &str) -> Result<(), (i32, String)> {
    if !Path::new(archive).exists() {
        return verify_error(
            "archive_missing",
            format!("sandbox image archive not found: {archive}"),
        );
    }
    let declared = fs::read_to_string(digest_path).map_err(|_| (1, format!("fabro-sandbox-verify: [verify-failure: digest_missing] sandbox image digest not found: {digest_path}")))?;
    let output = Command::new("tar").args(["-xOf", archive, "index.json"]).output()
        .map_err(|_| (1, format!("fabro-sandbox-verify: [verify-failure: digest_extract] archive index.json has no manifest digest: {archive}")))?;
    let extracted = serde_json::from_slice::<serde_json::Value>(&output.stdout)
        .ok()
        .and_then(|value| {
            value
                .pointer("/manifests/0/digest")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_default();
    if extracted.is_empty() {
        return verify_error(
            "digest_extract",
            format!("archive index.json has no manifest digest: {archive}"),
        );
    }
    if declared.trim() != extracted {
        return verify_error(
            "digest_mismatch",
            format!("declared={} extracted={extracted}", declared.trim()),
        );
    }
    let output = Command::new("nix-store").args(["--query", "--deriver", archive]).output()
        .map_err(|_| (1, format!("fabro-sandbox-verify: [verify-failure: deriver_missing] no derivation recorded for {archive}")))?;
    let drv = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if !output.status.success() || drv.is_empty() || drv == "unknown-deriver" {
        return verify_error(
            "deriver_missing",
            format!("no derivation recorded for {archive}"),
        );
    }
    for args in [
        &["--realise", drv.as_str()][..],
        &["--realise", "--check", drv.as_str()][..],
    ] {
        if !Command::new("nix-store")
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
        {
            return verify_error(
                "not_reproducible",
                format!("archive is not bit-reproducible: {drv}"),
            );
        }
    }
    println!(
        "fabro-sandbox-verify: [reproducibility] digest {} reproduced from {archive}",
        declared.trim()
    );
    Ok(())
}

fn verify_wiring(name: &str, digest_file: &str, api_base: &str) -> Result<(), (i32, String)> {
    let digest = fs::read_to_string(digest_file).map_err(|_| (1, format!("fabro-sandbox-verify: [verify-failure: digest_missing] loader did not record the image digest: {digest_file}")))?;
    let reference = format!("{name}@{}", digest.trim());
    let token = env::var("FABRO_DEV_TOKEN").ok().filter(|token| !token.is_empty()).ok_or_else(|| (1, "fabro-sandbox-verify: [verify-failure: token_missing] FABRO_DEV_TOKEN must be set (sops fabro-env) to query the environments API".to_owned()))?;
    let endpoint = format!("{}/environments/default", api_base.trim_end_matches('/'));
    let output = Command::new("curl").args(["-sS", "-w", "\n%{http_code}", "-H"]).arg(format!("Authorization: Bearer {token}")).arg(&endpoint).output()
        .map_err(|_| (1, format!("fabro-sandbox-verify: [verify-failure: get_transport] GET {endpoint} failed (transport error): declared={reference}")))?;
    let (body, status) = response_parts(&output.stdout).ok_or_else(|| (1, format!("fabro-sandbox-verify: [verify-failure: get_transport] GET {endpoint} failed (transport error): declared={reference}")))?;
    if !output.status.success() {
        return verify_error(
            "get_transport",
            format!("GET {endpoint} failed (transport error): declared={reference}"),
        );
    }
    let document =
        serde_json::from_slice::<serde_json::Value>(body).unwrap_or(serde_json::Value::Null);
    let persisted = document
        .pointer("/image/docker")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("<unknown>");
    if status != "200" {
        return verify_error(
            "get_status",
            format!(
                "GET {endpoint} failed (HTTP {status}): declared={reference} persisted={persisted}"
            ),
        );
    }
    if persisted != reference {
        return verify_error(
            "reference_mismatch",
            format!("declared={reference} persisted={persisted}"),
        );
    }
    println!("fabro-sandbox-verify: [wiring] default environment references {reference}");
    Ok(())
}

fn verify_smoke(smoke_bin: &str) -> Result<(), (i32, String)> {
    if !Path::new(smoke_bin).is_file() {
        return verify_error(
            "smoke_missing",
            format!("fabro-sandbox-smoke is not executable: {smoke_bin}"),
        );
    }
    if !Command::new(smoke_bin)
        .status()
        .is_ok_and(|status| status.success())
    {
        return verify_error("smoke_failed", "fabro-sandbox-smoke failed (home, env, tools, certs, store, daemon, or registry probe)".to_owned());
    }
    println!("fabro-sandbox-verify: [smoke] fabro-sandbox-smoke passed");
    Ok(())
}

fn verify_error(label: &str, detail: String) -> Result<(), (i32, String)> {
    Err((
        1,
        format!("fabro-sandbox-verify: [verify-failure: {label}] {detail}"),
    ))
}
