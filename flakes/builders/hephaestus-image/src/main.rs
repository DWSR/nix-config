use std::collections::HashMap;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{symlink, DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

type Result<T> = std::result::Result<T, String>;

const VERSION: &str = "0.1.0";
const ROOT_IMAGE_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const SYSUPDATE_VERITY_BYTES: u64 = 128 * 1024 * 1024;

fn main() {
    if let Err(err) = run() {
        eprintln!("hephaestus-image: error: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("guest") {
        return guest_main(&args[1..]);
    }
    host_main(&args)
}

fn host_usage() -> String {
    format!(
        "hephaestus-image {VERSION}\n\
Build a signed hephaestus disk image with a LUKS-encrypted state partition.\n\
\n\
Usage:\n\
  hephaestus-image --op-ref <op://vault/item/field> --sops-age-ref <op://vault/item/field> \\\n\
    --pki-ref <op://vault/item> --output <path> [--repo <dir>]\n\
\n\
Options:\n\
  --op-ref <ref>        1Password reference to the LUKS recovery passphrase\n\
  --sops-age-ref <ref>  1Password reference to the sops-nix age private key\n\
  --pki-ref <ref>       1Password item reference with db.key and db.pem fields/attachments\n\
  --output <path>       destination for the zstd-compressed disk image (must not exist); compressed systemd-sysupdate artifacts are written beside it\n\
  --repo <dir>          repository worktree to evaluate (default: current directory)\n\
  -h, --help            show this help\n\
  -V, --version         show version\n\
\n\
The image is built and signed in a disposable aarch64-linux nix-linux-builder VM.\n\
Passphrase, sops-nix age key, and signing keys are staged in a private temporary\n\
directory and are never written into the Nix store. Both secrets are sealed as\n\
null-key systemd credentials on the ESP and removed by first-boot provisioning.\n"
    )
}

struct HostArgs {
    op_ref: String,
    sops_age_ref: String,
    pki_ref: String,
    output: String,
    repo: String,
}

enum HostParse {
    Help,
    Version,
    Run(HostArgs),
}

fn parse_host_args(args: &[String]) -> Result<HostParse> {
    let mut op_ref = None;
    let mut sops_age_ref = None;
    let mut pki_ref = None;
    let mut output = None;
    let mut repo = None;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "-h" || arg == "--help" {
            return Ok(HostParse::Help);
        }
        if arg == "-V" || arg == "--version" {
            return Ok(HostParse::Version);
        }
        let (name, value) = if let Some((n, v)) = arg.split_once('=') {
            (n, Some(v.to_string()))
        } else {
            (arg.as_str(), None)
        };
        let needs_value = matches!(
            name,
            "--op-ref" | "--sops-age-ref" | "--pki-ref" | "--output" | "--repo"
        );
        if !needs_value {
            return Err(format!("unknown argument `{arg}` (try --help)"));
        }
        let v = if let Some(v) = value {
            v
        } else {
            i += 1;
            if i >= args.len() {
                return Err(format!("{name} requires a value"));
            }
            args[i].clone()
        };
        if v.is_empty() {
            return Err(format!("{name} must not be empty"));
        }
        match name {
            "--op-ref" => {
                if op_ref.replace(v).is_some() {
                    return Err("--op-ref specified more than once".into());
                }
            }
            "--sops-age-ref" => {
                if sops_age_ref.replace(v).is_some() {
                    return Err("--sops-age-ref specified more than once".into());
                }
            }
            "--pki-ref" => {
                if pki_ref.replace(v).is_some() {
                    return Err("--pki-ref specified more than once".into());
                }
            }
            "--output" => {
                if output.replace(v).is_some() {
                    return Err("--output specified more than once".into());
                }
            }
            "--repo" => {
                if repo.replace(v).is_some() {
                    return Err("--repo specified more than once".into());
                }
            }
            _ => unreachable!(),
        }
        i += 1;
    }
    let op_ref = op_ref.ok_or_else(|| "missing required --op-ref".to_string())?;
    let sops_age_ref = sops_age_ref.ok_or_else(|| "missing required --sops-age-ref".to_string())?;
    let pki_ref = pki_ref.ok_or_else(|| "missing required --pki-ref".to_string())?;
    let output = output.ok_or_else(|| "missing required --output".to_string())?;
    let repo = repo.unwrap_or_else(|| ".".into());
    Ok(HostParse::Run(HostArgs {
        op_ref,
        sops_age_ref,
        pki_ref,
        output,
        repo,
    }))
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Result<Self> {
        let base = env::temp_dir();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        for attempt in 0..100u32 {
            let path = base.join(format!(
                "hephaestus-image.{}.{}.{}",
                std::process::id(),
                now,
                attempt
            ));
            match fs::DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("cannot create temp dir {}: {e}", path.display())),
            }
        }
        Err("cannot create unique temp dir".into())
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn host_main(args: &[String]) -> Result<()> {
    let parsed = parse_host_args(args)?;
    let args = match parsed {
        HostParse::Help => {
            print!("{}", host_usage());
            return Ok(());
        }
        HostParse::Version => {
            println!("hephaestus-image {VERSION}");
            return Ok(());
        }
        HostParse::Run(a) => a,
    };

    let repo = fs::canonicalize(&args.repo)
        .map_err(|e| format!("cannot resolve --repo {}: {e}", args.repo))?;
    if !repo.join("flake.nix").is_file() {
        return Err(format!("--repo {} is not a flake checkout", repo.display()));
    }
    let nix_paths_file = repo.join("configurations/hephaestus/image-paths.nix");
    if !nix_paths_file.is_file() {
        return Err(format!(
            "missing image path expression: {}",
            nix_paths_file.display()
        ));
    }

    let output_path = PathBuf::from(&args.output);
    if fs::symlink_metadata(&output_path).is_ok() {
        return Err(format!(
            "refusing to overwrite existing output: {}",
            output_path.display()
        ));
    }

    let passphrase = read_op_value(&args.op_ref)?;
    if passphrase.is_empty() {
        return Err("1Password passphrase reference resolved to an empty value".into());
    }
    if passphrase.contains(&0) {
        return Err("recovery passphrase contains a NUL byte".into());
    }
    let sops_age_key = normalize_age_key(read_op_value(&args.sops_age_ref)?)?;

    let temp = TempDir::new()?;
    let stage = temp.path.clone();
    for d in ["keys", "secrets", "out", "build"] {
        fs::create_dir_all(stage.join(d))
            .map_err(|e| format!("cannot create stage dir {d}: {e}"))?;
    }
    let pass_path = stage.join("secrets/passphrase");
    let pass_write = write_private(&pass_path, &passphrase);
    let mut passphrase = passphrase;
    passphrase.fill(0);
    pass_write?;
    let sops_path = stage.join("secrets/sops-age-key");
    let sops_write = write_private(&sops_path, &sops_age_key);
    let mut sops_age_key = sops_age_key;
    sops_age_key.fill(0);
    sops_write?;

    let (key_data, aux_data) = read_pki_from_1password(&args.pki_ref)?;
    validate_pem(&key_data, "PRIVATE KEY-----", "db.key")?;
    validate_pem(&aux_data, "CERTIFICATE-----", "db.pem")?;
    let key_dst = stage.join("keys/db.key");
    let aux_dst = stage.join("keys/db.pem");
    let key_write = write_private(&key_dst, &key_data);
    let mut key_data = key_data;
    key_data.fill(0);
    key_write?;
    write_private(&aux_dst, &aux_data)?;

    let (commit_timestamp, build_timestamp) = image_timestamps(&repo)?;
    eprintln!("hephaestus-image: evaluating Nix image inputs");
    let paths_store =
        build_image_paths(&repo, &nix_paths_file, &commit_timestamp, &build_timestamp)?;
    let paths_text = fs::read_to_string(&paths_store)
        .map_err(|e| format!("cannot read path manifest {paths_store}: {e}"))?;
    let paths = PathSet::parse(&paths_text)?;
    let guest_path = paths.tool("guest", "bin/hephaestus-image")?;
    if !guest_path.is_file() {
        return Err(format!("guest binary missing: {}", guest_path.display()));
    }

    let staged_root = stage.join("paths.txt");
    write_private(&staged_root, paths_text.as_bytes())?;

    let (nlb_kernel, nlb_initrd) = external_builder_kernel_initrd()?;
    let nlb = env::var("NIX_LINUX_BUILDER")
        .unwrap_or_else(|_| "/usr/local/lib/nix-linux-builder/nix-linux-builder".into());
    if !Path::new(&nlb).is_file() {
        return Err(format!("nix-linux-builder not found: {nlb}"));
    }

    let mut input_paths = Vec::new();
    for key in [
        "guest",
        "sbsigntool",
        "e2fsprogs",
        "utilLinux",
        "dosfstools",
        "mtools",
        "cryptsetup",
        "systemd",
        "ukify",
        "nix",
        "zstd",
        "coreutils",
    ] {
        if let Some(v) = paths.get_opt(key) {
            input_paths.push(v.to_string());
        }
    }
    let spec = build_spec(&stage, &guest_path, &input_paths);
    let spec_path = stage.join("build.json");
    write_private(&spec_path, spec.as_bytes())?;

    eprintln!("hephaestus-image: building signed image in nix-linux-builder");
    let mut cmd = Command::new(&nlb);
    cmd.args([
        "--kernel",
        &nlb_kernel,
        "--initrd",
        &nlb_initrd,
        "--memory-size",
        "8589934592",
        "--timeout",
        "1800",
    ])
    .arg(&spec_path)
    .stdin(Stdio::null())
    .stdout(Stdio::inherit())
    .stderr(Stdio::inherit());
    let status = cmd
        .status()
        .map_err(|e| format!("failed to start nix-linux-builder: {e}"))?;
    if !status.success() {
        return Err(format!("nix-linux-builder failed with status {status}"));
    }

    let built = stage.join("out/hephaestus.img.zst");
    let meta = fs::metadata(&built)
        .map_err(|e| format!("image builder did not produce {}: {e}", built.display()))?;
    if meta.len() == 0 {
        return Err("image builder produced an empty image".into());
    }
    let manifest = fs::read_to_string(stage.join("out/IMAGE-INFO.txt"))
        .map_err(|e| format!("image builder did not produce IMAGE-INFO.txt: {e}"))?;

    let out_dir = output_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(out_dir)
        .map_err(|e| format!("cannot create output directory {}: {e}", out_dir.display()))?;

    let mut artifacts = Vec::new();
    for key in ["sysupdate_root", "sysupdate_verity", "sysupdate_efi"] {
        let name = manifest_value(&manifest, key)?;
        if name == "." || name == ".." || name.contains('/') || name.contains('\\') {
            return Err(format!("invalid sysupdate artifact name for {key}: {name}"));
        }
        let src = stage.join("out").join(name);
        let src_meta = fs::metadata(&src).map_err(|e| {
            format!(
                "image builder did not produce sysupdate artifact {}: {e}",
                src.display()
            )
        })?;
        if src_meta.len() == 0 {
            return Err(format!(
                "image builder produced empty sysupdate artifact: {}",
                src.display()
            ));
        }
        let dest = out_dir.join(name);
        if fs::symlink_metadata(&dest).is_ok() {
            return Err(format!(
                "refusing to overwrite existing sysupdate artifact: {}",
                dest.display()
            ));
        }
        artifacts.push((src, dest));
    }

    publish_output(&built, &output_path)?;
    for (src, dest) in &artifacts {
        publish_output(src, dest)?;
    }

    println!("{}", output_path.display());
    if !manifest.trim().is_empty() {
        print!("{manifest}");
        if !manifest.ends_with('\n') {
            println!();
        }
    }
    eprintln!("hephaestus-image: wrote {}", output_path.display());
    for (_, dest) in &artifacts {
        eprintln!(
            "hephaestus-image: wrote sysupdate artifact {}",
            dest.display()
        );
    }
    Ok(())
}

fn build_spec(stage: &Path, guest_path: &Path, input_paths: &[String]) -> String {
    let args = [
        "guest".to_string(),
        "--paths".into(),
        "/build-info/paths.txt".into(),
        "--passphrase-file".into(),
        "/build-info/secrets/passphrase".into(),
        "--sops-age-key-file".into(),
        "/build-info/secrets/sops-age-key".into(),
        "--key".into(),
        "/build-info/keys/db.key".into(),
        "--cert".into(),
        "/build-info/keys/db.pem".into(),
        "--output".into(),
        "/build-info/out/hephaestus.img.zst".into(),
    ];
    let input_json = input_paths
        .iter()
        .map(|p| format!("\"{}\"", json_escape(p)))
        .collect::<Vec<_>>()
        .join(", ");
    let args_json = args
        .iter()
        .map(|a| format!("\"{}\"", json_escape(a)))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        concat!(
            "{{\n",
            "  \"version\": 1,\n",
            "  \"system\": \"aarch64-linux\",\n",
            "  \"builder\": \"{}\",\n",
            "  \"args\": [{}],\n",
            "  \"env\": {{}},\n",
            "  \"inputPaths\": [{}],\n",
            "  \"outputs\": {{}},\n",
            "  \"topTmpDir\": \"{}\",\n",
            "  \"tmpDir\": \"{}\",\n",
            "  \"tmpDirInSandbox\": \"/build\",\n",
            "  \"storeDir\": \"/nix/store\",\n",
            "  \"realStoreDir\": \"/nix/store\"\n",
            "}}\n"
        ),
        json_escape(&guest_path.to_string_lossy()),
        args_json,
        input_json,
        json_escape(&stage.to_string_lossy()),
        json_escape(&stage.join("build").to_string_lossy()),
    )
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn pki_field_refs(item_ref: &str) -> Result<(String, String)> {
    let base = item_ref.trim_end_matches('/');
    if !base.starts_with("op://") || base.len() <= "op://".len() {
        return Err("--pki-ref must be a 1Password item reference like op://vault/item".into());
    }
    Ok((format!("{base}/db.key"), format!("{base}/db.pem")))
}

fn read_pki_from_1password(item_ref: &str) -> Result<(Vec<u8>, Vec<u8>)> {
    let (key_ref, aux_ref) = pki_field_refs(item_ref)?;
    let key = read_op_value(&key_ref).map_err(|e| format!("failed to read {key_ref}: {e}"))?;
    let aux = read_op_value(&aux_ref).map_err(|e| format!("failed to read {aux_ref}: {e}"))?;
    if key.is_empty() {
        return Err(format!("{key_ref} resolved to an empty value"));
    }
    if aux.is_empty() {
        return Err(format!("{aux_ref} resolved to an empty value"));
    }
    if key.contains(&0) || aux.contains(&0) {
        return Err("PKI material contains a NUL byte".into());
    }
    Ok((key, aux))
}

fn validate_age_key_line(line: &str) -> bool {
    line.starts_with("AGE-SECRET-KEY-")
}

fn normalize_age_key(mut key: Vec<u8>) -> Result<Vec<u8>> {
    if key.is_empty() {
        return Err("sops-nix age key is empty".into());
    }
    if key.len() > 64 * 1024 {
        return Err("sops-nix age key is unexpectedly large".into());
    }
    if key.contains(&0) {
        return Err("sops-nix age key contains a NUL byte".into());
    }
    let text =
        std::str::from_utf8(&key).map_err(|_| "sops-nix age key is not valid UTF-8".to_string())?;
    let mut key_count = 0u32;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if validate_age_key_line(line) {
            key_count += 1;
        } else {
            return Err("sops-nix age key has an unexpected non-comment line".into());
        }
    }
    if key_count != 1 {
        return Err(format!(
            "sops-nix age key must contain exactly one AGE-SECRET-KEY line, found {key_count}"
        ));
    }
    if !key.ends_with(b"\n") {
        key.push(b'\n');
    }
    Ok(key)
}

fn validate_pem(data: &[u8], marker: &str, label: &str) -> Result<()> {
    let text = std::str::from_utf8(data)
        .map_err(|_| format!("{label} from 1Password is not valid UTF-8 PEM"))?;
    if !text.contains("-----BEGIN ") || !text.contains(marker) || !text.contains("-----END ") {
        return Err(format!(
            "{label} from 1Password does not look like a PEM encoded signing artifact"
        ));
    }
    Ok(())
}

fn read_op_value(reference: &str) -> Result<Vec<u8>> {
    let out = Command::new("op")
        .args(["read", "--no-newline", reference])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to run 1Password CLI `op`: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("op read failed: {}", err.trim()));
    }
    Ok(out.stdout)
}

fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    let mut f = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    f.write_all(data)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    f.sync_all()
        .map_err(|e| format!("cannot sync {}: {e}", path.display()))?;
    Ok(())
}

fn copy_private(src: &Path, dst: &Path) -> Result<()> {
    fs::copy(src, dst)
        .map_err(|e| format!("cannot copy {} to {}: {e}", src.display(), dst.display()))?;
    fs::set_permissions(dst, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("cannot chmod {}: {e}", dst.display()))?;
    Ok(())
}

fn manifest_value<'a>(text: &'a str, key: &str) -> Result<&'a str> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.trim())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| format!("IMAGE-INFO.txt missing {key}"))
}

fn sysupdate_artifact_names(version: &str, data_tag: &str, hash_tag: &str) -> [String; 3] {
    [
        format!("nixos_{version}_{data_tag}.root.zst"),
        format!("nixos_{version}_{hash_tag}.verity.zst"),
        format!("nixos_{version}.efi.zst"),
    ]
}

fn compress_sysupdate_artifact(
    zstd: &Path,
    src: &Path,
    dest: &Path,
    env: &[(String, String)],
) -> Result<()> {
    let dest_s = dest.to_string_lossy().into_owned();
    let src_s = src.to_string_lossy().into_owned();
    run_tool(zstd, &["-T0", "-3", "-q", "-f", "-o", &dest_s, &src_s], env)?;
    let meta = fs::metadata(dest)
        .map_err(|e| format!("sysupdate artifact not produced {}: {e}", dest.display()))?;
    if meta.len() == 0 {
        return Err(format!("sysupdate artifact is empty: {}", dest.display()));
    }
    Ok(())
}

fn publish_sysupdate_artifacts(
    out_dir: &Path,
    root_img: &Path,
    root_verity: &Path,
    signed_uki: &Path,
    root_name: &str,
    verity_name: &str,
    efi_name: &str,
    zstd: &Path,
    env: &[(String, String)],
) -> Result<()> {
    compress_sysupdate_artifact(zstd, root_img, &out_dir.join(root_name), env)?;
    let padded = root_verity.with_file_name("verity.padded");
    let _ = fs::remove_file(&padded);
    let verity_result = (|| {
        fs::copy(root_verity, &padded)
            .map_err(|e| format!("copy sysupdate verity artifact: {e}"))?;
        let file = OpenOptions::new()
            .write(true)
            .open(&padded)
            .map_err(|e| format!("open padded sysupdate verity artifact: {e}"))?;
        file.set_len(SYSUPDATE_VERITY_BYTES)
            .map_err(|e| format!("pad sysupdate verity artifact: {e}"))?;
        drop(file);
        compress_sysupdate_artifact(zstd, &padded, &out_dir.join(verity_name), env)
    })();
    let _ = fs::remove_file(&padded);
    verity_result?;
    compress_sysupdate_artifact(zstd, signed_uki, &out_dir.join(efi_name), env)?;
    Ok(())
}

fn publish_output(src: &Path, dest: &Path) -> Result<()> {
    let file_name = dest
        .file_name()
        .ok_or_else(|| format!("invalid output path: {}", dest.display()))?;
    let tmp_out = dest.with_file_name(format!(
        ".{}.tmp.{}",
        file_name.to_string_lossy(),
        std::process::id()
    ));
    let _ = fs::remove_file(&tmp_out);
    fs::copy(src, &tmp_out).map_err(|e| {
        format!(
            "cannot copy {} to {}: {e}",
            src.display(),
            tmp_out.display()
        )
    })?;
    fs::set_permissions(&tmp_out, fs::Permissions::from_mode(0o644))
        .map_err(|e| format!("cannot set output permissions: {e}"))?;
    if let Err(e) = fs::rename(&tmp_out, dest) {
        let _ = fs::remove_file(&tmp_out);
        return Err(format!("cannot rename output to {}: {e}", dest.display()));
    }
    Ok(())
}

fn image_timestamps(repo: &Path) -> Result<(String, String)> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["show", "-s", "--format=%ct", "HEAD"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to read source commit timestamp: {e}"))?;
    if !output.status.success() {
        return Err("git could not read the source commit timestamp".into());
    }
    let commit_seconds = String::from_utf8(output.stdout)
        .map_err(|_| "git commit timestamp was not valid UTF-8")?
        .trim()
        .parse::<u128>()
        .map_err(|_| "git commit timestamp was not a Unix timestamp")?;
    let commit_timestamp = format_timestamp(
        commit_seconds
            .checked_mul(1_000)
            .ok_or("git commit timestamp overflow")?,
    )?;
    let build_timestamp = format_timestamp(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| format!("system clock is before Unix epoch: {e}"))?
            .as_millis(),
    )?;
    Ok((commit_timestamp, build_timestamp))
}

fn format_timestamp(timestamp: u128) -> Result<String> {
    let formatted = format!("{timestamp:013}");
    if formatted.len() != 13 {
        return Err("timestamp exceeds the 13-digit sysupdate version field".into());
    }
    Ok(formatted)
}

fn build_image_paths(
    repo: &Path,
    nix_file: &Path,
    commit_timestamp: &str,
    build_timestamp: &str,
) -> Result<String> {
    let mut cmd = Command::new("nix");
    cmd.args(["build", "--no-link", "--print-out-paths", "--impure", "-f"])
        .arg(nix_file)
        .args(["--argstr", "repo"])
        .arg(repo)
        .args(["--argstr", "commitTimestamp"])
        .arg(commit_timestamp)
        .args(["--argstr", "buildTimestamp"])
        .arg(build_timestamp)
        .arg("paths")
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    let child = cmd.spawn().map_err(|e| {
        format!(
            "failed to run nix build for image paths (repo {}): {e}",
            repo.display()
        )
    })?;
    let out = child
        .wait_with_output()
        .map_err(|e| format!("nix build failed to wait: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "nix build image paths failed with status {}",
            out.status
        ));
    }
    let text = String::from_utf8(out.stdout)
        .map_err(|_| "nix build output was not valid UTF-8".to_string())?;
    let path = text
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| l.starts_with("/nix/store/"))
        .ok_or_else(|| "nix build did not print an image paths store path".to_string())?;
    Ok(path.to_string())
}

fn external_builder_kernel_initrd() -> Result<(String, String)> {
    let out = Command::new("nix")
        .args(["config", "show", "external-builders"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to read nix external-builders config: {e}"))?;
    if !out.status.success() {
        return Err("nix config show external-builders failed".into());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let tokens = json_string_tokens(&text);
    let kernel = tokens
        .windows(2)
        .find(|w| w[0] == "--kernel")
        .map(|w| w[1].clone());
    let initrd = tokens
        .windows(2)
        .find(|w| w[0] == "--initrd")
        .map(|w| w[1].clone());
    let (kernel, initrd) = match (kernel, initrd) {
        (Some(k), Some(i)) => (k, i),
        _ => return Err("no external-builder entry with --kernel and --initrd".into()),
    };
    for (label, path) in [("kernel", &kernel), ("initrd", &initrd)] {
        if !Path::new(path).is_file() {
            return Err(format!("builder {label} not readable: {path}"));
        }
    }
    Ok((kernel, initrd))
}

fn json_string_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '"' {
            i += 1;
            continue;
        }
        i += 1;
        let mut s = String::new();
        while i < chars.len() {
            let c = chars[i];
            i += 1;
            if c == '"' {
                break;
            }
            if c == '\\' && i < chars.len() {
                let esc = chars[i];
                i += 1;
                match esc {
                    'n' => s.push('\n'),
                    'r' => s.push('\r'),
                    't' => s.push('\t'),
                    '"' => s.push('"'),
                    '\\' => s.push('\\'),
                    '/' => s.push('/'),
                    other => s.push(other),
                }
            } else {
                s.push(c);
            }
        }
        out.push(s);
    }
    out
}

struct PathSet {
    map: HashMap<String, String>,
}

impl PathSet {
    fn parse(text: &str) -> Result<Self> {
        let mut map = HashMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let (k, v) = line
                .split_once('=')
                .ok_or_else(|| format!("malformed path manifest line: {line}"))?;
            map.insert(k.to_string(), v.to_string());
        }
        if map.is_empty() {
            return Err("empty path manifest".into());
        }
        Ok(Self { map })
    }

    fn get_opt(&self, key: &str) -> Option<&str> {
        self.map.get(key).map(String::as_str)
    }

    fn path(&self, key: &str) -> Result<PathBuf> {
        let v = self
            .get_opt(key)
            .ok_or_else(|| format!("missing path manifest entry `{key}`"))?;
        Ok(PathBuf::from(v))
    }

    fn tool(&self, key: &str, rel: &str) -> Result<PathBuf> {
        Ok(self.path(key)?.join(rel))
    }
}

fn build_tool_paths(map: &HashMap<String, String>) -> String {
    let mut parts = vec!["/build/bin".to_string()];
    for key in [
        "coreutils",
        "e2fsprogs",
        "utilLinux",
        "dosfstools",
        "mtools",
        "cryptsetup",
        "zstd",
        "systemd",
        "ukify",
        "sbsigntool",
        "nix",
    ] {
        if let Some(base) = map.get(key) {
            parts.push(format!("{base}/bin"));
        }
    }
    parts.join(":")
}

fn tool_env(map: &HashMap<String, String>) -> Vec<(String, String)> {
    vec![
        ("PATH".into(), build_tool_paths(map)),
        ("LC_ALL".into(), "C".into()),
    ]
}

fn command_output(
    program: &Path,
    args: &[String],
    envs: &[(String, String)],
    stdin: Option<Stdio>,
) -> Result<std::process::Output> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    if let Some(s) = stdin {
        cmd.stdin(s);
    } else {
        cmd.stdin(Stdio::null());
    }
    let out = cmd
        .output()
        .map_err(|e| format!("failed to run {}: {e}", program.display()))?;
    if !out.status.success() {
        let stderr = truncate_text(&String::from_utf8_lossy(&out.stderr));
        let stdout = truncate_text(&String::from_utf8_lossy(&out.stdout));
        return Err(format!(
            "{} failed ({}): stderr: {}; stdout: {}",
            program.display(),
            out.status,
            stderr.trim(),
            stdout.trim()
        ));
    }
    Ok(out)
}

fn run_tool(program: &Path, args: &[&str], envs: &[(String, String)]) -> Result<()> {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
    command_output(program, &owned, envs, None)?;
    Ok(())
}

fn truncate_text(s: &str) -> String {
    const MAX: usize = 4000;
    if s.len() <= MAX {
        return s.to_string();
    }
    let start = s.len() - MAX;
    format!("...{}", &s[start..])
}

fn guest_usage() -> &'static str {
    "internal guest mode"
}

struct GuestArgs {
    paths: String,
    passphrase_file: String,
    sops_age_key_file: String,
    key: String,
    aux: String,
    output: String,
}

fn parse_guest_args(args: &[String]) -> Result<GuestArgs> {
    let mut paths = None;
    let mut passphrase_file = None;
    let mut sops_age_key_file = None;
    let mut key = None;
    let mut aux = None;
    let mut output = None;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "-h" || arg == "--help" {
            return Err(guest_usage().into());
        }
        let (name, value) = if let Some((n, v)) = arg.split_once('=') {
            (n, Some(v.to_string()))
        } else {
            (arg.as_str(), None)
        };
        let needs_value = matches!(
            name,
            "--paths"
                | "--passphrase-file"
                | "--sops-age-key-file"
                | "--key"
                | "--cert"
                | "--output"
        );
        if !needs_value {
            return Err(format!("unknown guest argument `{arg}`"));
        }
        let v = if let Some(v) = value {
            v
        } else {
            i += 1;
            if i >= args.len() {
                return Err(format!("{name} requires a value"));
            }
            args[i].clone()
        };
        if v.is_empty() {
            return Err(format!("{name} must not be empty"));
        }
        let slot = match name {
            "--paths" => &mut paths,
            "--passphrase-file" => &mut passphrase_file,
            "--sops-age-key-file" => &mut sops_age_key_file,
            "--key" => &mut key,
            "--cert" => &mut aux,
            "--output" => &mut output,
            _ => unreachable!(),
        };
        if slot.replace(v).is_some() {
            return Err(format!("{name} specified more than once"));
        }
        i += 1;
    }
    Ok(GuestArgs {
        paths: paths.ok_or("missing --paths")?,
        passphrase_file: passphrase_file.ok_or("missing --passphrase-file")?,
        sops_age_key_file: sops_age_key_file.ok_or("missing --sops-age-key-file")?,
        key: key.ok_or("missing --key")?,
        aux: aux.ok_or("missing --cert")?,
        output: output.ok_or("missing --output")?,
    })
}

fn guest_main(args: &[String]) -> Result<()> {
    let ga = parse_guest_args(args)?;
    let raw_paths = fs::read_to_string(&ga.paths)
        .map_err(|e| format!("cannot read paths manifest {}: {e}", ga.paths))?;
    let ps = PathSet::parse(&raw_paths)?;
    let map = ps.map;
    let pass = fs::read(&ga.passphrase_file)
        .map_err(|e| format!("cannot read passphrase file {}: {e}", ga.passphrase_file))?;
    if pass.is_empty() {
        return Err("recovery passphrase is empty".into());
    }
    if pass.contains(&0) {
        return Err("recovery passphrase contains a NUL byte".into());
    }
    fs::create_dir_all("/run").map_err(|e| format!("cannot create /run: {e}"))?;
    let keys_dir = Path::new("/run/hephaestus-keys");
    if fs::symlink_metadata(keys_dir).is_ok() {
        fs::remove_dir_all(keys_dir)
            .map_err(|e| format!("cannot clean {}: {e}", keys_dir.display()))?;
    }
    fs::DirBuilder::new()
        .mode(0o700)
        .create(keys_dir)
        .map_err(|e| format!("cannot create {}: {e}", keys_dir.display()))?;
    let fde_key = keys_dir.join("fde.key");
    write_private(&fde_key, &pass)?;
    let mut pass = pass;
    pass.fill(0);
    let _ = fs::remove_file(&ga.passphrase_file);

    let sops_age_key = normalize_age_key(fs::read(&ga.sops_age_key_file).map_err(|e| {
        format!(
            "cannot read sops age key file {}: {e}",
            ga.sops_age_key_file
        )
    })?)?;
    let sops_age_key_path = keys_dir.join("sops-age.key");
    write_private(&sops_age_key_path, &sops_age_key)?;
    let mut sops_age_key = sops_age_key;
    sops_age_key.fill(0);
    let _ = fs::remove_file(&ga.sops_age_key_file);

    let key = keys_dir.join("db.key");
    let aux_path = keys_dir.join("db.pem");
    copy_private(Path::new(&ga.key), &key)?;
    copy_private(Path::new(&ga.aux), &aux_path)?;
    let _ = fs::remove_file(&ga.key);
    let _ = fs::remove_file(&ga.aux);

    let result = guest_build(&ga, &map, &fde_key, &sops_age_key_path, &key, &aux_path);
    let _ = fs::remove_dir_all(keys_dir);
    if result.is_ok() {
        cleanup_guest_work();
    }
    result
}

fn cleanup_guest_work() {
    for p in [
        "/build/root",
        "/build/root.img",
        "/build/root.verity",
        "/build/verity.padded",
        "/build/esp.img",
        "/build/disk.img",
        "/build/os-release",
        "/build/loader.conf",
        "/build/bin",
    ] {
        let path = Path::new(p);
        if fs::symlink_metadata(path).is_ok() {
            if path.is_dir() {
                let _ = fs::remove_dir_all(path);
            } else {
                let _ = fs::remove_file(path);
            }
        }
    }
}

fn seal_credential(
    systemd_creds: &Path,
    source: &Path,
    dest: &Path,
    name: &str,
    env: &[(String, String)],
) -> Result<()> {
    let input = File::open(source)
        .map_err(|e| format!("open credential source {}: {e}", source.display()))?;
    command_output(
        systemd_creds,
        &[
            "encrypt".into(),
            "--with-key=null".into(),
            format!("--name={name}"),
            "-".into(),
            dest.to_string_lossy().into_owned(),
        ],
        env,
        Some(Stdio::from(input)),
    )?;
    Ok(())
}

fn guest_build(
    ga: &GuestArgs,
    map: &HashMap<String, String>,
    fde_key: &Path,
    sops_age_key: &Path,
    key: &Path,
    aux_path: &Path,
) -> Result<()> {
    let env = tool_env(map);
    let work = Path::new("/build");
    fs::create_dir_all(work).map_err(|e| format!("cannot create /build: {e}"))?;
    let root = work.join("root");
    if fs::symlink_metadata(&root).is_ok() {
        fs::remove_dir_all(&root).map_err(|e| format!("cannot clean {}: {e}", root.display()))?;
    }
    fs::create_dir_all(root.join("nix/store"))
        .map_err(|e| format!("cannot create root tree: {e}"))?;
    for d in [
        "usr", "usr/bin", "var", "run", "boot", "proc", "sys", "dev", "opt",
    ] {
        fs::create_dir_all(root.join(d)).map_err(|e| format!("cannot create /{d}: {e}"))?;
    }
    symlink("var/etc", root.join("etc")).map_err(|e| format!("symlink /etc: {e}"))?;
    symlink("var/home", root.join("home")).map_err(|e| format!("symlink /home: {e}"))?;
    symlink("var/roothome", root.join("root")).map_err(|e| format!("symlink /root: {e}"))?;
    symlink("var/tmp", root.join("tmp")).map_err(|e| format!("symlink /tmp: {e}"))?;
    let usrbinenv = map
        .get("usrbinenv")
        .ok_or("missing usrbinenv in path manifest")?;
    symlink(usrbinenv, root.join("usr/bin/env"))
        .map_err(|e| format!("symlink /usr/bin/env: {e}"))?;

    let bin_dir = Path::new("/build/bin");
    fs::create_dir_all(bin_dir).map_err(|e| format!("cannot create /build/bin: {e}"))?;
    let mkfs_vfat = bin_dir.join("mkfs.vfat");
    if fs::symlink_metadata(&mkfs_vfat).is_ok() {
        let _ = fs::remove_file(&mkfs_vfat);
    }
    symlink(
        PathSet { map: map.clone() }.tool("dosfstools", "bin/mkfs.fat")?,
        &mkfs_vfat,
    )
    .map_err(|e| format!("symlink mkfs.vfat: {e}"))?;
    let mkfs_ext4 = bin_dir.join("mkfs.ext4");
    if fs::symlink_metadata(&mkfs_ext4).is_ok() {
        let _ = fs::remove_file(&mkfs_ext4);
    }
    symlink(
        PathSet { map: map.clone() }.tool("e2fsprogs", "bin/mke2fs")?,
        &mkfs_ext4,
    )
    .map_err(|e| format!("symlink mkfs.ext4: {e}"))?;

    let ps = PathSet { map: map.clone() };

    eprintln!("hephaestus-image[guest]: copying closure into root image");
    copy_closure(&ps, &root, &env)?;

    let toplevel = ps.get_opt("toplevel").ok_or("missing toplevel")?;
    let profiles = root.join("nix/var/nix/profiles");
    fs::create_dir_all(&profiles).map_err(|e| format!("create profiles: {e}"))?;
    fs::create_dir_all(root.join("nix/var/nix/gcroots"))
        .map_err(|e| format!("create gcroots: {e}"))?;
    symlink(toplevel, profiles.join("system"))
        .map_err(|e| format!("symlink system profile: {e}"))?;
    symlink(
        "/run/current-system",
        root.join("nix/var/nix/gcroots/current-system"),
    )
    .map_err(|e| format!("symlink current-system gcroot: {e}"))?;

    let closure_info = ps.path("closureInfo")?;
    let nix_store = ps.tool("nix", "bin/nix-store")?;
    let registration = File::open(closure_info.join("registration"))
        .map_err(|e| format!("cannot open closure registration: {e}"))?;
    let store_uri = format!("local?root={}", root.display());
    command_output(
        &nix_store,
        &["--store".into(), store_uri, "--load-db".into()],
        &env,
        Some(Stdio::from(registration)),
    )?;

    eprintln!("hephaestus-image[guest]: building ext4 root image");
    let root_img = work.join("root.img");
    let f = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&root_img)
        .map_err(|e| format!("create root.img: {e}"))?;
    f.set_len(ROOT_IMAGE_BYTES)
        .map_err(|e| format!("truncate root.img: {e}"))?;
    drop(f);
    let mke2fs = ps.tool("e2fsprogs", "bin/mke2fs")?;
    run_tool(
        &mke2fs,
        &[
            "-t",
            "ext4",
            "-F",
            "-q",
            "-L",
            "nixos-root",
            "-d",
            &root.to_string_lossy(),
            &root_img.to_string_lossy(),
        ],
        &env,
    )?;

    eprintln!("hephaestus-image[guest]: computing dm-verity tree");
    let root_verity = work.join("root.verity");
    let veritysetup = ps.tool("cryptsetup", "bin/veritysetup")?;
    let verity_out = command_output(
        &veritysetup,
        &[
            "format".into(),
            root_img.to_string_lossy().into_owned(),
            root_verity.to_string_lossy().into_owned(),
        ],
        &env,
        None,
    )?;
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&verity_out.stdout),
        String::from_utf8_lossy(&verity_out.stderr)
    );
    let mut root_hash = None;
    for line in combined.lines() {
        if let Some(rest) = line.trim().strip_prefix("Root hash:") {
            let h = rest.trim();
            if h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()) {
                root_hash = Some(h.to_ascii_lowercase());
                break;
            }
        }
    }
    let root_hash = root_hash.ok_or("veritysetup did not print a valid Root hash")?;
    let data_tag = format_tag_prefix(&root_hash[0..32]);
    let hash_tag = format_tag_prefix(&root_hash[32..64]);
    let version = ps.get_opt("version").ok_or("missing version")?;
    let [root_artifact, verity_artifact, efi_artifact] =
        sysupdate_artifact_names(version, &data_tag, &hash_tag);
    let params = ps.get_opt("kernelParams").ok_or("missing kernelParams")?;
    let kernel = ps.get_opt("kernel").ok_or("missing kernel")?;
    let initrd = ps.get_opt("initrd").ok_or("missing initrd")?;
    let stub = ps.get_opt("stub").ok_or("missing stub")?;
    let cmdline = format!(
        "roothash={root_hash} systemd.verity_root_data=/dev/disk/by-partuuid/{data_tag} systemd.verity_root_hash=/dev/disk/by-partuuid/{hash_tag} rootfstype=ext4 init={toplevel}/init {params}"
    );

    let os_release = work.join("os-release");
    fs::write(
        &os_release,
        format!(
            "NAME=NixOS\nID=nixos\nIMAGE_ID=nixos\nIMAGE_VERSION=\"{version}\"\nVERSION_ID=\"26.11\"\nPRETTY_NAME=\"NixOS 26.11 (signed)\"\n"
        ),
    )
    .map_err(|e| format!("write os-release: {e}"))?;
    let unsigned_uki = work.join("uki.unsigned.efi");
    let signed_uki = work.join(format!("nixos_{version}.efi"));
    let ukify = ps.tool("ukify", "bin/ukify")?;
    run_tool(
        &ukify,
        &[
            "build",
            &format!("--linux={kernel}"),
            &format!("--initrd={initrd}"),
            &format!("--cmdline={cmdline}"),
            &format!("--os-release=@{}", os_release.display()),
            &format!("--stub={stub}"),
            "--efi-arch=x64",
            &format!("--output={}", unsigned_uki.display()),
        ],
        &env,
    )?;

    eprintln!("hephaestus-image[guest]: signing UKI and systemd-boot");
    let sbsign = ps.tool("sbsigntool", "bin/sbsign")?;
    let sbverify = ps.tool("sbsigntool", "bin/sbverify")?;
    run_tool(
        &sbsign,
        &[
            "--key",
            &key.to_string_lossy(),
            "--cert",
            &aux_path.to_string_lossy(),
            "--output",
            &signed_uki.to_string_lossy(),
            &unsigned_uki.to_string_lossy(),
        ],
        &env,
    )?;
    run_tool(
        &sbverify,
        &[
            "--cert",
            &aux_path.to_string_lossy(),
            &signed_uki.to_string_lossy(),
        ],
        &env,
    )?;

    let systemd_boot_src = ps.get_opt("systemdBoot").ok_or("missing systemdBoot")?;
    let signed_boot = work.join("systemd-bootx64.efi");
    run_tool(
        &sbsign,
        &[
            "--key",
            &key.to_string_lossy(),
            "--cert",
            &aux_path.to_string_lossy(),
            "--output",
            &signed_boot.to_string_lossy(),
            systemd_boot_src,
        ],
        &env,
    )?;
    run_tool(
        &sbverify,
        &[
            "--cert",
            &aux_path.to_string_lossy(),
            &signed_boot.to_string_lossy(),
        ],
        &env,
    )?;

    eprintln!("hephaestus-image[guest]: building ESP");
    let esp_img = work.join("esp.img");
    let ef = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&esp_img)
        .map_err(|e| format!("create esp.img: {e}"))?;
    ef.set_len(512 * 1024 * 1024)
        .map_err(|e| format!("truncate esp.img: {e}"))?;
    drop(ef);
    let mkfs_vfat = Path::new("/build/bin/mkfs.vfat");
    run_tool(
        mkfs_vfat,
        &["-F", "32", "-n", "ESP", &esp_img.to_string_lossy()],
        &env,
    )?;
    let mmd = ps.tool("mtools", "bin/mmd")?;
    let mcopy = ps.tool("mtools", "bin/mcopy")?;
    for dir in [
        "::/EFI",
        "::/EFI/BOOT",
        "::/EFI/systemd",
        "::/EFI/Linux",
        "::/loader",
    ] {
        run_tool(&mmd, &["-i", &esp_img.to_string_lossy(), dir], &env)?;
    }
    run_tool(
        &mcopy,
        &[
            "-i",
            &esp_img.to_string_lossy(),
            &signed_boot.to_string_lossy(),
            "::/EFI/BOOT/BOOTX64.EFI",
        ],
        &env,
    )?;
    run_tool(
        &mcopy,
        &[
            "-i",
            &esp_img.to_string_lossy(),
            &signed_boot.to_string_lossy(),
            "::/EFI/systemd/systemd-bootx64.efi",
        ],
        &env,
    )?;
    let esp_uki_name = format!("::/EFI/Linux/nixos_{version}+3-0.efi");
    run_tool(
        &mcopy,
        &[
            "-i",
            &esp_img.to_string_lossy(),
            &signed_uki.to_string_lossy(),
            &esp_uki_name,
        ],
        &env,
    )?;
    let loader_conf = work.join("loader.conf");
    fs::write(&loader_conf, "default nixos*\ntimeout 3\n")
        .map_err(|e| format!("write loader.conf: {e}"))?;
    run_tool(
        &mcopy,
        &[
            "-i",
            &esp_img.to_string_lossy(),
            &loader_conf.to_string_lossy(),
            "::/loader/loader.conf",
        ],
        &env,
    )?;

    eprintln!("hephaestus-image[guest]: sealing recovery and sops credentials");
    let systemd_creds = ps.tool("systemd", "bin/systemd-creds")?;
    let cred = work.join("luks-recovery.cred");
    seal_credential(&systemd_creds, fde_key, &cred, "luks-recovery", &env)?;
    run_tool(
        &mcopy,
        &[
            "-i",
            &esp_img.to_string_lossy(),
            &cred.to_string_lossy(),
            "::/luks-recovery.cred",
        ],
        &env,
    )?;
    let sops_cred = work.join("sops-nix.cred");
    seal_credential(&systemd_creds, sops_age_key, &sops_cred, "sops-nix", &env)?;
    run_tool(
        &mcopy,
        &[
            "-i",
            &esp_img.to_string_lossy(),
            &sops_cred.to_string_lossy(),
            "::/sops-nix.cred",
        ],
        &env,
    )?;

    eprintln!("hephaestus-image[guest]: creating GPT disk layout");
    let var_tmp = Path::new("/var/tmp");
    fs::create_dir_all(var_tmp).map_err(|e| format!("create /var/tmp: {e}"))?;
    let build_var_tmp = work.join("var-tmp");
    fs::create_dir_all(&build_var_tmp).map_err(|e| format!("create /build/var-tmp: {e}"))?;
    let mount = ps.tool("utilLinux", "bin/mount")?;
    run_tool(
        &mount,
        &["--bind", &build_var_tmp.to_string_lossy(), "/var/tmp"],
        &env,
    )?;
    let disk = work.join("disk.img");
    if fs::symlink_metadata(&disk).is_ok() {
        fs::remove_file(&disk).map_err(|e| format!("remove old disk.img: {e}"))?;
    }
    let repart_defs = ps.get_opt("repartDefs").ok_or("missing repartDefs")?;
    let systemd_repart = ps.tool("systemd", "bin/systemd-repart")?;
    run_tool(
        &systemd_repart,
        &[
            &format!("--definitions={repart_defs}"),
            "--empty=create",
            "--size=auto",
            "--offline=yes",
            &format!("--key-file={}", fde_key.display()),
            "--dry-run=no",
            &disk.to_string_lossy(),
        ],
        &env,
    )?;
    let sfdisk = ps.tool("utilLinux", "bin/sfdisk")?;
    let slot_label = format!("nixos_{version}");
    let verity_label = format!("nixos_{version}_verity");
    for (part, label, id) in [
        ("2", slot_label.as_str(), data_tag.as_str()),
        ("3", verity_label.as_str(), hash_tag.as_str()),
    ] {
        run_tool(
            &sfdisk,
            &["--part-label", &disk.to_string_lossy(), part, label],
            &env,
        )?;
        run_tool(
            &sfdisk,
            &["--part-uuid", &disk.to_string_lossy(), part, id],
            &env,
        )?;
    }
    let dump = command_output(
        &sfdisk,
        &["--dump".into(), disk.to_string_lossy().into_owned()],
        &env,
        None,
    )?;
    let dump_text = String::from_utf8_lossy(&dump.stdout);
    let starts = parse_partition_starts(&dump_text, &disk)?;
    let dd = ps.tool("coreutils", "bin/dd")?;
    for (part, file) in [(1u32, &esp_img), (2u32, &root_img), (3u32, &root_verity)] {
        let start = starts
            .get(&part)
            .ok_or_else(|| format!("missing start sector for partition {part}"))?;
        write_partition(&dd, &disk, file, *start, &env)?;
    }
    run_tool(&ps.tool("coreutils", "bin/sync")?, &[], &env)?;

    eprintln!("hephaestus-image[guest]: compressing image");
    let out_path = PathBuf::from(&ga.output);
    let out_dir = out_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or("output path must have a parent directory")?;
    fs::create_dir_all(out_dir)
        .map_err(|e| format!("create output dir {}: {e}", out_dir.display()))?;
    let zstd = ps.tool("zstd", "bin/zstd")?;
    run_tool(
        &zstd,
        &[
            "-T0",
            "-3",
            "-q",
            "-f",
            "-o",
            &out_path.to_string_lossy(),
            &disk.to_string_lossy(),
        ],
        &env,
    )?;
    let out_meta = fs::metadata(&out_path)
        .map_err(|e| format!("cannot stat output {}: {e}", out_path.display()))?;
    if out_meta.len() == 0 {
        return Err("compressed image is empty".into());
    }
    let sha256sum = ps.tool("coreutils", "bin/sha256sum")?;
    let sha_out = command_output(
        &sha256sum,
        &[out_path.to_string_lossy().into_owned()],
        &env,
        None,
    )?;
    let image_sha256 = String::from_utf8_lossy(&sha_out.stdout)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string();

    eprintln!("hephaestus-image[guest]: publishing sysupdate artifacts");
    publish_sysupdate_artifacts(
        out_dir,
        &root_img,
        &root_verity,
        &signed_uki,
        &root_artifact,
        &verity_artifact,
        &efi_artifact,
        &zstd,
        &env,
    )?;

    let info = format!(
        "version={version}\nroothash={root_hash}\ndata_uuid={data_tag}\nhash_uuid={hash_tag}\nsysupdate_root={root_artifact}\nsysupdate_verity={verity_artifact}\nsysupdate_efi={efi_artifact}\ncmdline={cmdline}\nimage_sha256={image_sha256}\nsigned=yes\n"
    );
    fs::write(out_dir.join("IMAGE-INFO.txt"), info)
        .map_err(|e| format!("write IMAGE-INFO.txt: {e}"))?;
    Ok(())
}

fn copy_closure(ps: &PathSet, root: &Path, env: &[(String, String)]) -> Result<()> {
    let closure_info = ps.path("closureInfo")?;
    let store_paths = fs::read_to_string(closure_info.join("store-paths"))
        .map_err(|e| format!("read closure store-paths: {e}"))?;
    let dest_store = root.join("nix/store");
    let mut missing = Vec::new();
    for line in store_paths.lines() {
        let p = line.trim();
        if p.is_empty() {
            continue;
        }
        let rel = p
            .strip_prefix("/nix/store/")
            .ok_or_else(|| format!("closure entry is not a store path: {p}"))?;
        if fs::symlink_metadata(dest_store.join(rel)).is_err() {
            missing.push(p.to_string());
        }
    }
    let cp = ps.tool("coreutils", "bin/cp")?;
    for chunk in missing.chunks(200) {
        let mut args = vec![
            "-a".to_string(),
            "--reflink=auto".to_string(),
            "-t".to_string(),
            dest_store.to_string_lossy().into_owned(),
        ];
        args.extend(chunk.iter().cloned());
        command_output(&cp, &args, env, None)?;
    }
    Ok(())
}

fn format_tag_prefix(hex32: &str) -> String {
    format!(
        "{}-{}-{}-{}-{}",
        &hex32[0..8],
        &hex32[8..12],
        &hex32[12..16],
        &hex32[16..20],
        &hex32[20..32]
    )
}

fn parse_partition_starts(dump: &str, disk: &Path) -> Result<HashMap<u32, u64>> {
    let prefix = disk.to_string_lossy();
    let mut starts = HashMap::new();
    for line in dump.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix(prefix.as_ref()) else {
            continue;
        };
        let Some((num_part, rest)) = rest.split_once(" : ") else {
            continue;
        };
        let part: u32 = num_part
            .trim()
            .parse()
            .map_err(|_| format!("invalid partition number in sfdisk output: {line}"))?;
        let rest = rest.trim_start();
        let Some(after_start) = rest.strip_prefix("start=") else {
            continue;
        };
        let start_text = after_start.split(',').next().unwrap_or("").trim();
        let start: u64 = start_text
            .parse()
            .map_err(|_| format!("invalid partition start in sfdisk output: {line}"))?;
        starts.insert(part, start);
    }
    if !starts.contains_key(&1) || !starts.contains_key(&2) || !starts.contains_key(&3) {
        return Err("sfdisk dump did not include partitions 1, 2, and 3".into());
    }
    Ok(starts)
}

fn write_partition(
    dd: &Path,
    disk: &Path,
    source: &Path,
    start_sector: u64,
    env: &[(String, String)],
) -> Result<()> {
    let bytes = start_sector
        .checked_mul(512)
        .ok_or("partition start overflow")?;
    let (block_size, seek) = if bytes % (1024 * 1024) == 0 {
        ("1M", bytes / (1024 * 1024))
    } else {
        ("512", start_sector)
    };
    let args = vec![
        format!("if={}", source.display()),
        format!("of={}", disk.display()),
        format!("bs={block_size}"),
        format!("seek={seek}"),
        "conv=notrunc,sparse".to_string(),
        "status=none".to_string(),
    ];
    command_output(dd, &args, env, None)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn formats_timestamps_as_fixed_width_ordered_versions() {
        let earlier = format_timestamp(35).unwrap();
        let later = format_timestamp(36).unwrap();
        assert_eq!(earlier, "0000000000035");
        assert_eq!(later, "0000000000036");
        assert!(earlier < later);
        assert!(format_timestamp(10u128.pow(13)).is_err());

        let version = format!("26.11.{earlier}.{later}");
        assert_eq!(version.len(), 33);
        assert_eq!(format!("n_{version}").len(), 35);
        assert_eq!(format!("v_{version}").len(), 35);
    }

    #[test]
    fn parses_host_args_and_defaults_repo() {
        let parsed = parse_host_args(&args(&[
            "--op-ref",
            "op://vault/item/password",
            "--sops-age-ref",
            "op://Private/sops-age-key-hephaestus/notesPlain",
            "--pki-ref=op://Infrastructure/Hephaestus Secure Boot PKI",
            "--output",
            "/tmp/out.img.zst",
        ]))
        .unwrap();
        match parsed {
            HostParse::Run(a) => {
                assert_eq!(a.op_ref, "op://vault/item/password");
                assert_eq!(
                    a.sops_age_ref,
                    "op://Private/sops-age-key-hephaestus/notesPlain"
                );
                assert_eq!(a.pki_ref, "op://Infrastructure/Hephaestus Secure Boot PKI");
                assert_eq!(a.output, "/tmp/out.img.zst");
                assert_eq!(a.repo, ".");
            }
            _ => panic!("expected run"),
        }
    }

    #[test]
    fn rejects_unknown_or_missing_host_args() {
        assert!(parse_host_args(&args(&["--bogus"])).is_err());
        assert!(parse_host_args(&args(&["--op-ref", "x"])).is_err());
        assert!(parse_host_args(&args(&[
            "--op-ref",
            "x",
            "--pki-ref",
            "op://v/i",
            "--output",
            "o",
            "--op-ref",
            "y"
        ]))
        .is_err());
        assert!(matches!(
            parse_host_args(&args(&["--help"])).unwrap(),
            HostParse::Help
        ));
        assert!(matches!(
            parse_host_args(&args(&["--version"])).unwrap(),
            HostParse::Version
        ));
    }

    #[test]
    fn parses_path_manifest() {
        let ps = PathSet::parse("a=/nix/store/a\nkernelParams=loglevel=4 lsm=x\n").unwrap();
        assert_eq!(ps.get_opt("a"), Some("/nix/store/a"));
        assert_eq!(ps.get_opt("kernelParams"), Some("loglevel=4 lsm=x"));
        assert_eq!(
            ps.tool("a", "bin/tool").unwrap(),
            PathBuf::from("/nix/store/a/bin/tool")
        );
        assert!(PathSet::parse("nope").is_err());
    }

    #[test]
    fn formats_uuid_from_verity_hash() {
        let h = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(
            format_tag_prefix(&h[0..32]),
            "01234567-89ab-cdef-0123-456789abcdef"
        );
        assert_eq!(
            format_tag_prefix(&h[32..64]),
            "01234567-89ab-cdef-0123-456789abcdef"
        );
    }

    #[test]
    fn json_escape_handles_quotes_and_controls() {
        assert_eq!(json_escape("a\"b\\c\n"), "a\\\"b\\\\c\\n");
    }

    #[test]
    fn extracts_external_builder_kernel_and_initrd_tokens() {
        let json = r#"[
          {"args": ["--kernel", "/nix/store/k/Image", "--initrd", "/nix/store/i/initrd", "--network"]}
        ]"#;
        let tokens = json_string_tokens(json);
        assert_eq!(
            tokens
                .windows(2)
                .find(|w| w[0] == "--kernel")
                .map(|w| w[1].as_str()),
            Some("/nix/store/k/Image")
        );
        assert_eq!(
            tokens
                .windows(2)
                .find(|w| w[0] == "--initrd")
                .map(|w| w[1].as_str()),
            Some("/nix/store/i/initrd")
        );
    }

    #[test]
    fn parses_sfdisk_partition_starts() {
        let dump = "\
label: gpt
device: /build/disk.img
unit: sectors

/build/disk.img1 : start=        2048, size=     1048576, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, uuid=0AABC569-A8C1-40F6-A337-D0645912268E, name=\"ESP\"
/build/disk.img2 : start=     1050624, size=    33554432, type=4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709, uuid=24EE5142-39CB-110A-7174-2F70FB7DAEFA, name=\"nixos_x\"
/build/disk.img3 : start=    34605056, size=     1048576, type=2C7357ED-EBD2-46D9-AEC1-23D437EC2BF5, uuid=101A3B24-A38A-8321-70A4-DD9A5B637585, name=\"nixos_x_verity\"
";
        let starts = parse_partition_starts(dump, Path::new("/build/disk.img")).unwrap();
        assert_eq!(starts.get(&1), Some(&2048));
        assert_eq!(starts.get(&2), Some(&1050624));
        assert_eq!(starts.get(&3), Some(&34605056));
    }

    #[test]
    fn formats_sysupdate_artifact_names() {
        assert_eq!(
            sysupdate_artifact_names(
                "26.11.20261204.a9fa3df",
                "b89af7d6-d21f-5872-448a-f32a8c029b5f",
                "bf39d530-a8f4-8b1d-8bd3-ee4be99be5d8"
            ),
            [
                "nixos_26.11.20261204.a9fa3df_b89af7d6-d21f-5872-448a-f32a8c029b5f.root.zst",
                "nixos_26.11.20261204.a9fa3df_bf39d530-a8f4-8b1d-8bd3-ee4be99be5d8.verity.zst",
                "nixos_26.11.20261204.a9fa3df.efi.zst"
            ]
        );
    }

    #[test]
    fn publishes_padded_sysupdate_artifacts() {
        let temp = TempDir::new().unwrap();
        let src = temp.path.join("src");
        let out = temp.path.join("out");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&out).unwrap();
        let root = src.join("root.img");
        let verity = src.join("root.verity");
        let efi = src.join("uki.efi");
        fs::write(&root, b"root").unwrap();
        fs::write(&verity, b"hashtree").unwrap();
        fs::write(&efi, b"efi").unwrap();

        let fake_zstd = temp.path.join("fake-zstd");
        fs::write(
            &fake_zstd,
            "#!/bin/sh\nwhile [ \"$1\" != \"-o\" ]; do shift; done\nshift\ndest=$1\nshift\nsize=$(ls -l \"$1\" | awk '{print $5}')\nprintf 'size=%s\\n' \"$size\" > \"$dest\"\n",
        )
        .unwrap();
        fs::set_permissions(&fake_zstd, fs::Permissions::from_mode(0o755)).unwrap();

        publish_sysupdate_artifacts(
            &out,
            &root,
            &verity,
            &efi,
            "nixos_x_a.root.zst",
            "nixos_x_b.verity.zst",
            "nixos_x.efi.zst",
            &fake_zstd,
            &[],
        )
        .unwrap();

        assert_eq!(
            fs::read_to_string(out.join("nixos_x_a.root.zst")).unwrap(),
            "size=4\n"
        );
        assert_eq!(
            fs::read_to_string(out.join("nixos_x_b.verity.zst")).unwrap(),
            format!("size={SYSUPDATE_VERITY_BYTES}\n")
        );
        assert_eq!(
            fs::read_to_string(out.join("nixos_x.efi.zst")).unwrap(),
            "size=3\n"
        );
        assert!(!src.join("verity.padded").exists());
    }

    #[test]
    fn reads_sysupdate_names_from_image_info() {
        let manifest = "version=26.11\nsysupdate_root=nixos_x_a.root.zst\nsysupdate_verity=nixos_x_b.verity.zst\nsysupdate_efi=nixos_x.efi.zst\n";
        assert_eq!(
            manifest_value(manifest, "sysupdate_root").unwrap(),
            "nixos_x_a.root.zst"
        );
        assert_eq!(
            manifest_value(manifest, "sysupdate_efi").unwrap(),
            "nixos_x.efi.zst"
        );
        assert!(manifest_value(manifest, "sysupdate_verity").is_ok());
        assert!(manifest_value(manifest, "missing").is_err());
        assert!(manifest_value("sysupdate_root=\n", "sysupdate_root").is_err());
    }

    #[test]
    fn build_spec_carries_guest_command_and_share_dirs() {
        let spec = build_spec(
            Path::new("/tmp/stage"),
            Path::new("/nix/store/guest/bin/hephaestus-image"),
            &["/nix/store/tool".to_string()],
        );
        assert!(spec.contains("\"system\": \"aarch64-linux\""));
        assert!(spec.contains("\"builder\": \"/nix/store/guest/bin/hephaestus-image\""));
        assert!(spec.contains("\"args\": [\"guest\""));
        assert!(spec.contains("--sops-age-key-file"));
        assert!(spec.contains("/build-info/secrets/sops-age-key"));
        assert!(spec.contains("\"topTmpDir\": \"/tmp/stage\""));
        assert!(spec.contains("\"tmpDir\": \"/tmp/stage/build\""));
    }

    #[test]
    fn derives_pki_field_references_from_item_ref() {
        let (key, cert) =
            pki_field_refs("op://Infrastructure/Hephaestus Secure Boot PKI/").unwrap();
        assert_eq!(key, "op://Infrastructure/Hephaestus Secure Boot PKI/db.key");
        assert_eq!(
            cert,
            "op://Infrastructure/Hephaestus Secure Boot PKI/db.pem"
        );
        assert!(pki_field_refs("not-a-ref").is_err());
    }

    #[test]
    fn validates_sops_age_key() {
        let key = b"# comment\nAGE-SECRET-KEY-1EXAMPLE\n";
        assert_eq!(normalize_age_key(key.to_vec()).unwrap(), key);
        assert_eq!(
            normalize_age_key(b"AGE-SECRET-KEY-1EXAMPLE".to_vec()).unwrap(),
            b"AGE-SECRET-KEY-1EXAMPLE\n"
        );
        assert!(normalize_age_key(Vec::new()).is_err());
        assert!(normalize_age_key(b"not-an-age-key\n".to_vec()).is_err());
        assert!(normalize_age_key(b"AGE-SECRET-KEY-1A\nAGE-SECRET-KEY-1B\n".to_vec()).is_err());
        assert!(normalize_age_key(b"AGE-SECRET-KEY-1A\0\n".to_vec()).is_err());
    }

    #[test]
    fn validates_pki_pem_material() {
        let key = b"-----BEGIN PRIVATE KEY-----\nabc\n-----END PRIVATE KEY-----\n";
        let cert = b"-----BEGIN CERTIFICATE-----\nabc\n-----END CERTIFICATE-----\n";
        validate_pem(key, "PRIVATE KEY-----", "db.key").unwrap();
        validate_pem(cert, "CERTIFICATE-----", "db.pem").unwrap();
        assert!(validate_pem(b"not a pem", "PRIVATE KEY-----", "db.key").is_err());
        assert!(validate_pem(cert, "PRIVATE KEY-----", "db.key").is_err());
    }
}
