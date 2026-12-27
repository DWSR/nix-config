use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use sysupdate_rsync_ingress::admission::{SystemVolumeProbe, VolumeProbe};
use sysupdate_rsync_ingress::capacity;
use sysupdate_rsync_ingress::release::{
    ReleaseError, ReleaseManifest, envelope_sha256, read_envelope_file, sign_envelope,
    verify_envelope,
};
use sysupdate_rsync_ingress::sender::{
    Acceptance, DEFAULT_RECEIPT_WAIT, MAX_RECEIPT_WAIT, PublishRequest, SenderConfig, SenderError,
    StatusRequest,
};
use sysupdate_rsync_ingress::service::{self, ServiceConfig, ServiceError};
use sysupdate_rsync_ingress::transport::{
    SenderEndpoint, SenderPurpose, SenderTransport, TransportError, bridge_stdio,
};

const HELP: &str = "\
Usage:
  sysupdate-rsync-ingress --version | --help
  sysupdate-rsync-ingress sign --target <id> --version <version>
      --root <file> --verity <file> --uki <file>
      --cert <signer-cert.pem> --key <signer-key.pem> --out <envelope.der>
  sysupdate-rsync-ingress verify --target <id> --pinned-cert <certs.pem>
      --envelope <envelope.der>
  sysupdate-rsync-ingress connect --tailscale <program> --peer-id <id>
      --peer-ipv4 <tailnet-ipv4> --port <port> --purpose upload|receipt
  sysupdate-rsync-ingress publish --target <id> --version <version>
      --root <file> --verity <file> --uki <file>
      --cert <signer-cert.pem> --key <signer-key.pem> --pinned-cert <certs.pem>
      --envelope-out <envelope.der>
      --peer-id <id> --peer-ipv4 <tailnet-ipv4> --port <port>
      --rsync-user <user> --password-file <file>
      [--rsync <program>] [--tailscale <program>] [--connect-program <program>]
      [--wait-seconds <1-3600>]
  sysupdate-rsync-ingress status --target <id> --version <version>
      --envelope <envelope.der> --pinned-cert <certs.pem>
      --peer-id <id> --peer-ipv4 <tailnet-ipv4> --port <port>
      --rsync-user <user> --password-file <file>
      [--rsync <program>] [--tailscale <program>] [--connect-program <program>]
      [--wait-seconds <1-3600>]
  sysupdate-rsync-ingress measure --root <root.zst> --verity <verity.zst>
      --uki <uki.zst> --staging-root <mounted-ext4> --esp <mounted-esp>
      [--root-slot-bytes <bytes>] [--verity-slot-bytes <bytes>]
      [--minimum-capacity-bytes <bytes>] [--metadata-reserve-bytes <bytes>]
      [--headroom-bytes <bytes>]
  sysupdate-rsync-ingress publisher --config <service.json>
  sysupdate-rsync-ingress hook-early --config <service.json>
  sysupdate-rsync-ingress hook-pre-xfer --config <service.json>
  sysupdate-rsync-ingress hook-post-xfer --config <service.json>

sign builds the v1 release manifest from the actual root, verity, and UKI
artifact bytes, signs it as an opaque CMS DER envelope, writes it to --out,
and prints the envelope SHA-256 receipt identifier.

verify checks the envelope against only the operator-pinned release-signer
certificate(s) and the expected target, then prints the canonical manifest.

connect validates the configured peer and local Tailscale address against the
running Tailscale client, binds the socket to the local Tailscale interface,
connects only to the pinned peer address and port, and relays stdin/stdout for
rsync's RSYNC_CONNECT_PROG. It never falls back to a direct dial or TLS.

publish signs the exact release envelope once, persists it to --envelope-out
without overwriting an existing file, uploads the three artifacts with rsync
over the guarded RSYNC_CONNECT_PROG stream to the fixed write-only images
module with --early-input set to the persisted envelope, then fetches the exact
accepted/<version>.der receipt over the guarded receipt stream on the bounded
--wait-seconds wait (default 1800, max 3600). Success prints
accepted version=<version> receipt_sha256=<digest> only for an exact receipt
byte match; rsync exit zero alone is not acceptance. If no matching receipt is
observed before the deadline, or a receipt fetch fails authentication or
connection, it reports an unconfirmed result on stderr and exits nonzero.
--rsync defaults to rsync, --tailscale to tailscale, and --connect-program to
the current executable. The password file is passed only by path and
credentials are never printed; direct/proxy/remote-shell rsync environment
overrides are cleared.

status performs a status-only retry after an ambiguous publish outcome. It
verifies the exact envelope in --envelope (without uploading or re-signing),
fetches accepted/<version>.der over the guarded receipt stream, and confirms only
an exact byte match within the bounded wait. Save publish's --envelope-out file
and pass it to status; missing or different receipts remain unconfirmed.

measure streams each zstd artifact to determine its expanded size, compares
root and verity against the configured slot limits, checks the UKI against
currently available ESP space, and checks peak staging demand against the real
ext4 mount. Run it where both the artifacts and mounted staging/ESP paths are
available; exit status is nonzero if any capacity check fails.

publisher runs the long-lived publisher service from the shared JSON
configuration: it resolves a null/zero expected device id from the expected
mount point, clears stale numeric hook metadata, runs publisher startup
cleanup/recovery before accepting handoff requests, and keeps a fresh empty
inbox directory available for the loopback rsync daemon between sessions.

hook-early, hook-pre-xfer, and hook-post-xfer are the rsync daemon module
hooks. They read RSYNC_* environment variables, store hook metadata only under
the configured hook directory, restrict uploads to the fixed images module
root, and print sanitized diagnostics without credentials or envelope bytes.

Manifest v1 wire format:
  format 1
  target <id>
  version <version>
  <bytes> <sha256> <root basename>
  <bytes> <sha256> <verity basename>
  <bytes> <sha256> <uki basename>

Artifact basenames:
  nixos_<version>_<data-uuid>.root.zst
  nixos_<version>_<hash-uuid>.verity.zst
  nixos_<version>.efi.zst";

#[derive(Debug)]
enum CliError {
    Usage(String),
    Operation(String),
    CheckFailed(String),
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
        Ok(output) => {
            print!("{output}");
            ExitCode::SUCCESS
        }
        Err(CliError::Usage(message)) => {
            eprintln!("sysupdate-rsync-ingress: {message}");
            ExitCode::from(2)
        }
        Err(CliError::Operation(message)) => {
            eprintln!("sysupdate-rsync-ingress: {message}");
            ExitCode::from(1)
        }
        Err(CliError::CheckFailed(report)) => {
            print!("{report}");
            ExitCode::from(1)
        }
    }
}

fn run(args: &[String]) -> Result<String, CliError> {
    match args {
        [flag] if flag == "--version" || flag == "-V" => Ok(format!(
            "sysupdate-rsync-ingress {}\n",
            env!("CARGO_PKG_VERSION")
        )),
        [] => Ok(format!("{HELP}\n")),
        [flag] if flag == "--help" || flag == "-h" => Ok(format!("{HELP}\n")),
        [command, rest @ ..] if command == "sign" => sign_command(rest),
        [command, rest @ ..] if command == "verify" => verify_command(rest),
        [command, rest @ ..] if command == "connect" => connect_command(rest),
        [command, rest @ ..] if command == "publish" => publish_command(rest),
        [command, rest @ ..] if command == "status" => status_command(rest),
        [command, rest @ ..] if command == "measure" => measure_command(rest),
        [command, rest @ ..] if command == "publisher" => {
            service_command(rest, |config| service::run_publisher(config.clone()))
        }
        [command, rest @ ..] if command == "hook-early" => {
            service_command(rest, service::hook_early)
        }
        [command, rest @ ..] if command == "hook-pre-xfer" => pre_xfer_command(rest),
        [command, rest @ ..] if command == "hook-post-xfer" => {
            service_command(rest, service::hook_post_xfer)
        }
        _ => Err(CliError::Usage(
            "unsupported arguments; run --help for usage".to_owned(),
        )),
    }
}

fn load_service_config(args: &[String]) -> Result<ServiceConfig, CliError> {
    let flags = parse_flags(args, &["--config"])?;
    ServiceConfig::load(Path::new(&flags["--config"])).map_err(service_error)
}

fn service_command<F>(args: &[String], operation: F) -> Result<String, CliError>
where
    F: FnOnce(&ServiceConfig) -> Result<(), ServiceError>,
{
    let config = load_service_config(args)?;
    operation(&config).map_err(service_error)?;
    Ok(String::new())
}

fn pre_xfer_command(args: &[String]) -> Result<String, CliError> {
    let config = match load_service_config(args) {
        Ok(config) => config,
        Err(error) => {
            if let CliError::Operation(message) = &error {
                println!("pre-xfer rejected: {message}");
            }
            return Err(error);
        }
    };
    match service::hook_pre_xfer(&config) {
        Ok(()) => Ok(String::new()),
        Err(error) => {
            println!("pre-xfer rejected: {}", error.reason());
            Err(service_error(error))
        }
    }
}

fn service_error(error: ServiceError) -> CliError {
    CliError::Operation(error.to_string())
}

fn sign_command(args: &[String]) -> Result<String, CliError> {
    let flags = parse_flags(
        args,
        &[
            "--target",
            "--version",
            "--root",
            "--verity",
            "--uki",
            "--cert",
            "--key",
            "--out",
        ],
    )?;
    let manifest = ReleaseManifest::from_artifact_files(
        &flags["--target"],
        &flags["--version"],
        Path::new(&flags["--root"]),
        Path::new(&flags["--verity"]),
        Path::new(&flags["--uki"]),
    )
    .map_err(operation_error)?;
    let envelope = sign_envelope(
        &manifest,
        Path::new(&flags["--cert"]),
        Path::new(&flags["--key"]),
    )
    .map_err(operation_error)?;
    let out = Path::new(&flags["--out"]);
    fs::write(out, &envelope)
        .map_err(|error| CliError::Operation(format!("cannot write {}: {error}", out.display())))?;
    Ok(format!("{}\n", envelope_sha256(&envelope)))
}

fn verify_command(args: &[String]) -> Result<String, CliError> {
    let flags = parse_flags(args, &["--target", "--pinned-cert", "--envelope"])?;
    let envelope = read_envelope_file(Path::new(&flags["--envelope"])).map_err(operation_error)?;
    let verified = verify_envelope(
        &envelope,
        Path::new(&flags["--pinned-cert"]),
        &flags["--target"],
    )
    .map_err(operation_error)?;
    Ok(verified.manifest().to_wire())
}

fn connect_command(args: &[String]) -> Result<String, CliError> {
    let flags = parse_flags(
        args,
        &[
            "--tailscale",
            "--peer-id",
            "--peer-ipv4",
            "--port",
            "--purpose",
        ],
    )?;
    let peer_ipv4 = flags["--peer-ipv4"].parse().map_err(|_| {
        CliError::Usage(format!(
            "invalid IPv4 address for --peer-ipv4: {}",
            flags["--peer-ipv4"]
        ))
    })?;
    let port = flags["--port"]
        .parse::<u16>()
        .map_err(|_| CliError::Usage(format!("invalid port for --port: {}", flags["--port"])))?;
    let purpose = SenderPurpose::parse(&flags["--purpose"]).ok_or_else(|| {
        CliError::Usage(format!(
            "--purpose must be upload or receipt: {}",
            flags["--purpose"]
        ))
    })?;
    let endpoint = SenderEndpoint::new(flags["--peer-id"].clone(), peer_ipv4, port)
        .map_err(transport_error)?;
    let transport =
        SenderTransport::new(endpoint, flags["--tailscale"].clone()).map_err(transport_error)?;
    let stream = transport.connect(purpose).map_err(transport_error)?;
    bridge_stdio(stream)
        .map_err(|error| CliError::Operation(format!("cannot relay rsync connection: {error}")))?;
    Ok(String::new())
}

fn publish_command(args: &[String]) -> Result<String, CliError> {
    let mut flags = parse_flags_with_optional(
        args,
        &[
            "--target",
            "--version",
            "--root",
            "--verity",
            "--uki",
            "--cert",
            "--key",
            "--pinned-cert",
            "--envelope-out",
            "--peer-id",
            "--peer-ipv4",
            "--port",
            "--rsync-user",
            "--password-file",
        ],
        &[
            "--rsync",
            "--tailscale",
            "--connect-program",
            "--wait-seconds",
        ],
    )?;
    let config = sender_config_from_flags(&mut flags)?;
    let request = PublishRequest {
        target: take_flag(&mut flags, "--target")?,
        version: take_flag(&mut flags, "--version")?,
        root: PathBuf::from(take_flag(&mut flags, "--root")?),
        verity: PathBuf::from(take_flag(&mut flags, "--verity")?),
        uki: PathBuf::from(take_flag(&mut flags, "--uki")?),
        signer_cert: PathBuf::from(take_flag(&mut flags, "--cert")?),
        signer_key: PathBuf::from(take_flag(&mut flags, "--key")?),
        pinned_cert: PathBuf::from(take_flag(&mut flags, "--pinned-cert")?),
        envelope_out: PathBuf::from(take_flag(&mut flags, "--envelope-out")?),
        config,
    };
    let acceptance = sysupdate_rsync_ingress::sender::publish(request).map_err(sender_error)?;
    Ok(acceptance_line(&acceptance))
}

fn status_command(args: &[String]) -> Result<String, CliError> {
    let mut flags = parse_flags_with_optional(
        args,
        &[
            "--target",
            "--version",
            "--envelope",
            "--pinned-cert",
            "--peer-id",
            "--peer-ipv4",
            "--port",
            "--rsync-user",
            "--password-file",
        ],
        &[
            "--rsync",
            "--tailscale",
            "--connect-program",
            "--wait-seconds",
        ],
    )?;
    let config = sender_config_from_flags(&mut flags)?;
    let request = StatusRequest {
        target: take_flag(&mut flags, "--target")?,
        version: take_flag(&mut flags, "--version")?,
        envelope: PathBuf::from(take_flag(&mut flags, "--envelope")?),
        pinned_cert: PathBuf::from(take_flag(&mut flags, "--pinned-cert")?),
        config,
    };
    let acceptance = sysupdate_rsync_ingress::sender::status(request).map_err(sender_error)?;
    Ok(acceptance_line(&acceptance))
}

fn measure_command(args: &[String]) -> Result<String, CliError> {
    const GIB: u64 = 1024 * 1024 * 1024;
    const MIB: u64 = 1024 * 1024;
    let mut flags = parse_flags_with_optional(
        args,
        &["--root", "--verity", "--uki", "--staging-root", "--esp"],
        &[
            "--root-slot-bytes",
            "--verity-slot-bytes",
            "--minimum-capacity-bytes",
            "--metadata-reserve-bytes",
            "--headroom-bytes",
        ],
    )?;
    let root = PathBuf::from(take_flag(&mut flags, "--root")?);
    let verity = PathBuf::from(take_flag(&mut flags, "--verity")?);
    let uki = PathBuf::from(take_flag(&mut flags, "--uki")?);
    let staging_root = PathBuf::from(take_flag(&mut flags, "--staging-root")?);
    let esp_path = PathBuf::from(take_flag(&mut flags, "--esp")?);
    let root_slot = take_bytes(&mut flags, "--root-slot-bytes", 8 * GIB)?;
    let verity_slot = take_bytes(&mut flags, "--verity-slot-bytes", 128 * MIB)?;
    let minimum_capacity = take_bytes(&mut flags, "--minimum-capacity-bytes", 8 * GIB)?;
    let metadata_reserve = take_bytes(&mut flags, "--metadata-reserve-bytes", 16 * MIB)?;
    let headroom = take_bytes(&mut flags, "--headroom-bytes", 512 * MIB)?;

    let compressed = [&root, &verity, &uki]
        .map(|path| {
            fs::metadata(path)
                .map(|metadata| metadata.len())
                .map_err(|error| {
                    CliError::Operation(format!("cannot inspect {}: {error}", path.display()))
                })
        })
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let expanded = [&root, &verity, &uki]
        .map(|path| capacity::expanded_bytes(path).map_err(CliError::Operation))
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;

    let probe = SystemVolumeProbe;
    let staging = probe
        .inspect(&staging_root)
        .map_err(|error| CliError::Operation(error.to_string()))?;
    let esp = probe
        .inspect(&esp_path)
        .map_err(|error| CliError::Operation(error.to_string()))?;
    let canonical_staging = fs::canonicalize(&staging_root).map_err(|error| {
        CliError::Operation(format!(
            "cannot resolve {}: {error}",
            staging_root.display()
        ))
    })?;
    let ready_bytes = optional_tree_bytes(&staging_root.join("ready"))?;
    let pending_bytes = optional_tree_bytes(&staging_root.join("pending"))?;
    let retained_bytes = ready_bytes
        .checked_add(pending_bytes)
        .ok_or_else(|| CliError::Operation("retained staging size overflows".to_owned()))?;
    let peak =
        capacity::peak_admission_bytes(&compressed, staging.block_size, metadata_reserve, headroom)
            .map_err(CliError::Operation)?;
    let used = staging
        .filesystem_total_bytes
        .checked_sub(staging.filesystem_available_bytes)
        .ok_or_else(|| {
            CliError::Operation("staging available bytes exceed total capacity".to_owned())
        })?;
    let required_total = used
        .checked_add(peak)
        .ok_or_else(|| CliError::Operation("staging total requirement overflows".to_owned()))?;

    let root_ok = expanded[0] <= root_slot;
    let verity_ok = expanded[1] <= verity_slot;
    let uki_ok = expanded[2] <= esp.available_bytes;
    let staging_mount_ok = canonical_staging == staging.mount_point
        || (staging.project_quota.is_some() && canonical_staging.starts_with(&staging.mount_point));
    let staging_fs_ok = matches!(staging.filesystem.as_str(), "ext4" | "xfs");
    let staging_min_ok = staging.total_bytes >= minimum_capacity;
    let staging_free_ok = staging.available_bytes >= peak;
    let all_ok = root_ok
        && verity_ok
        && uki_ok
        && staging_mount_ok
        && staging_fs_ok
        && staging_min_ok
        && staging_free_ok;
    let mut report = String::new();
    for (name, compressed_bytes, expanded_bytes, limit, ok) in [
        ("root", compressed[0], expanded[0], root_slot, root_ok),
        ("verity", compressed[1], expanded[1], verity_slot, verity_ok),
        (
            "uki",
            compressed[2],
            expanded[2],
            esp.available_bytes,
            uki_ok,
        ),
    ] {
        report.push_str(&format!(
            "artifact {name}: compressed_bytes={compressed_bytes} expanded_bytes={expanded_bytes} limit_bytes={limit} {}\n",
            if ok { "PASS" } else { "FAIL" }
        ));
    }
    report.push_str(&format!(
        "esp: mount={} filesystem={} available_bytes={} uki_expanded_bytes={} {}\n",
        esp.mount_point.display(),
        esp.filesystem,
        esp.available_bytes,
        expanded[2],
        if uki_ok { "PASS" } else { "FAIL" }
    ));
    let quota_report = staging.project_quota.map_or_else(
        || "project_quota=unavailable".to_owned(),
        |quota| {
            let project_id = quota
                .project_id
                .map_or_else(|| "unknown".to_owned(), |id| id.to_string());
            format!(
                "project_quota=active project_quota_id={} project_quota_limit_bytes={} project_quota_available_bytes={}",
                project_id, quota.limit_bytes, quota.available_bytes
            )
        },
    );
    report.push_str(&format!(
        "staging: mount={} expected_mount={} filesystem={} effective_total_bytes={} effective_available_bytes={} filesystem_total_bytes={} filesystem_available_bytes={} {} ready_bytes={} pending_bytes={} retained_ready_pending_bytes={} peak_required_bytes={} total_required_bytes={} minimum_capacity_bytes={} {}\n",
        staging.mount_point.display(), canonical_staging.display(), staging.filesystem,
        staging.total_bytes, staging.available_bytes, staging.filesystem_total_bytes,
        staging.filesystem_available_bytes, quota_report, ready_bytes, pending_bytes, retained_bytes, peak,
        required_total, minimum_capacity,
        if staging_mount_ok && staging_fs_ok && staging_min_ok && staging_free_ok { "PASS" } else { "FAIL" }
    ));
    if all_ok {
        Ok(report)
    } else {
        Err(CliError::CheckFailed(report))
    }
}

fn take_bytes(
    flags: &mut BTreeMap<String, String>,
    name: &str,
    default: u64,
) -> Result<u64, CliError> {
    flags
        .remove(name)
        .map(|value| {
            value
                .parse::<u64>()
                .map_err(|_| CliError::Usage(format!("invalid byte count for {name}: {value}")))
        })
        .unwrap_or(Ok(default))
}

fn optional_tree_bytes(path: &Path) -> Result<u64, CliError> {
    match fs::symlink_metadata(path) {
        Ok(_) => capacity::regular_file_bytes(path).map_err(CliError::Operation),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(CliError::Operation(format!(
            "cannot inspect {}: {error}",
            path.display()
        ))),
    }
}

fn sender_config_from_flags(
    flags: &mut BTreeMap<String, String>,
) -> Result<SenderConfig, CliError> {
    let peer_ipv4_text = take_flag(flags, "--peer-ipv4")?;
    let peer_ipv4 = peer_ipv4_text.parse().map_err(|_| {
        CliError::Usage(format!(
            "invalid IPv4 address for --peer-ipv4: {peer_ipv4_text}"
        ))
    })?;
    let port_text = take_flag(flags, "--port")?;
    let port = port_text
        .parse::<u16>()
        .map_err(|_| CliError::Usage(format!("invalid port for --port: {port_text}")))?;
    let endpoint = SenderEndpoint::new(take_flag(flags, "--peer-id")?, peer_ipv4, port)
        .map_err(|error| sender_error(SenderError::config(error.to_string())))?;
    let connect_program = match flags.remove("--connect-program") {
        Some(value) => PathBuf::from(value),
        None => env::current_exe().map_err(|error| {
            CliError::Operation(format!("cannot resolve current executable path: {error}"))
        })?,
    };
    let rsync_program = flags
        .remove("--rsync")
        .unwrap_or_else(|| "rsync".to_owned());
    let tailscale_program = flags
        .remove("--tailscale")
        .unwrap_or_else(|| "tailscale".to_owned());
    let receipt_wait = parse_receipt_wait(flags.remove("--wait-seconds"))?;
    SenderConfig::new(
        endpoint,
        tailscale_program,
        PathBuf::from(rsync_program),
        connect_program,
        take_flag(flags, "--rsync-user")?,
        PathBuf::from(take_flag(flags, "--password-file")?),
        receipt_wait,
    )
    .map_err(sender_error)
}

fn parse_receipt_wait(value: Option<String>) -> Result<Duration, CliError> {
    let Some(value) = value else {
        return Ok(DEFAULT_RECEIPT_WAIT);
    };
    let seconds = value
        .parse::<u64>()
        .map_err(|_| CliError::Usage(format!("invalid --wait-seconds: {value}")))?;
    let max = MAX_RECEIPT_WAIT.as_secs();
    if seconds == 0 || seconds > max {
        return Err(CliError::Usage(format!(
            "--wait-seconds must be between 1 and {max}"
        )));
    }
    Ok(Duration::from_secs(seconds))
}

fn take_flag(flags: &mut BTreeMap<String, String>, flag: &str) -> Result<String, CliError> {
    flags
        .remove(flag)
        .ok_or_else(|| CliError::Usage(format!("missing required argument {flag}")))
}

fn acceptance_line(acceptance: &Acceptance) -> String {
    format!(
        "accepted version={} receipt_sha256={}\n",
        acceptance.version(),
        acceptance.envelope_sha256()
    )
}

fn parse_flags(args: &[String], required: &[&str]) -> Result<BTreeMap<String, String>, CliError> {
    parse_flags_with_optional(args, required, &[])
}

fn parse_flags_with_optional(
    args: &[String],
    required: &[&str],
    optional: &[&str],
) -> Result<BTreeMap<String, String>, CliError> {
    let mut values = BTreeMap::new();
    let mut index = 0;
    while index < args.len() {
        let flag = args[index].as_str();
        if !required.contains(&flag) && !optional.contains(&flag) {
            return Err(CliError::Usage(format!("unknown argument {flag}")));
        }
        let value = args
            .get(index + 1)
            .ok_or_else(|| CliError::Usage(format!("{flag} requires a value")))?;
        if values.insert(flag.to_owned(), value.clone()).is_some() {
            return Err(CliError::Usage(format!("duplicate argument {flag}")));
        }
        index += 2;
    }
    for flag in required {
        if !values.contains_key(*flag) {
            return Err(CliError::Usage(format!("missing required argument {flag}")));
        }
    }
    Ok(values)
}

fn operation_error(error: ReleaseError) -> CliError {
    CliError::Operation(error.to_string())
}

fn transport_error(error: TransportError) -> CliError {
    CliError::Operation(error.to_string())
}

fn sender_error(error: SenderError) -> CliError {
    CliError::Operation(error.to_string())
}
