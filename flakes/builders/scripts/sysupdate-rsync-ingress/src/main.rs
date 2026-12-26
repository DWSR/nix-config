use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use sysupdate_rsync_ingress::release::{
    ReleaseError, ReleaseManifest, envelope_sha256, read_envelope_file, sign_envelope,
    verify_envelope,
};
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

sign builds the v1 release manifest from the actual root, verity, and UKI
artifact bytes, signs it as an opaque CMS DER envelope, writes it to --out,
and prints the envelope SHA-256 receipt identifier.

verify checks the envelope against only the operator-pinned release-signer
certificate(s) and the expected target, then prints the canonical manifest.

connect validates the configured peer and local Tailscale address against the
running Tailscale client, binds the socket to the local Tailscale interface,
connects only to the pinned peer address and port, and relays stdin/stdout for
rsync's RSYNC_CONNECT_PROG. It never falls back to a direct dial or TLS.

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
        _ => Err(CliError::Usage(
            "unsupported arguments; run --help for usage".to_owned(),
        )),
    }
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

fn parse_flags(args: &[String], required: &[&str]) -> Result<BTreeMap<String, String>, CliError> {
    let mut values = BTreeMap::new();
    let mut index = 0;
    while index < args.len() {
        let flag = args[index].as_str();
        if !required.contains(&flag) {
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
