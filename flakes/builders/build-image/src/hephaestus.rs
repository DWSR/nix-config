use host_image_common::{
    build_image_paths, build_spec, build_uki, cleanup_paths, command_output, compress_image,
    copy_closure, copy_private, create_esp_image, create_root_image, json_escape, mcopy_esp,
    normalize_age_key, parse_flags, parse_partition_starts, pki_field_refs, prepare_guest_root,
    publish_output, read_1password_values, register_guest_closure, run_image_builder, run_tool,
    sha256_output, sign_artifact, tool_env, validate_pem, validate_pki_material, write_image_info,
    write_partition, write_private, FlagParse, PathSet, Result, TempDir,
};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::os::unix::fs::{symlink, DirBuilderExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::VERSION;

const SYSUPDATE_VERITY_BYTES: u64 = 128 * 1024 * 1024;
const UAPI16_MANIFEST_NAME: &str = "Uapi16Manifest";

fn host_usage(host: &str) -> String {
    format!(
        "build-image {host} {VERSION}\n\
Build a signed {host} disk image with a LUKS-encrypted state partition.\n\
\n\
Usage:\n\
  build-image {host} --op-ref <op://vault/item/field> --sops-age-ref <op://vault/item/field> \\\n\
    --pki-ref <op://vault/item> --output <path> [--repo <dir>]\n\
\n\
Options:\n\
  --op-ref <ref>        1Password reference to the LUKS recovery passphrase\n\
  --sops-age-ref <ref>  1Password reference to the sops-nix age private key\n\
  --pki-ref <ref>       1Password item reference with db.key and db.pem fields/attachments\n\
  --output <path>       destination for the zstd-compressed disk image (must not exist); compressed systemd-sysupdate artifacts and the signed UAPI.16 manifest are written beside it\n\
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
    let mut values = match parse_flags(
        args,
        &[
            "--op-ref",
            "--sops-age-ref",
            "--pki-ref",
            "--output",
            "--repo",
        ],
    )? {
        FlagParse::Help => return Ok(HostParse::Help),
        FlagParse::Version => return Ok(HostParse::Version),
        FlagParse::Values(values) => values,
    };
    Ok(HostParse::Run(HostArgs {
        op_ref: values
            .remove("--op-ref")
            .ok_or_else(|| "missing required --op-ref".to_string())?,
        sops_age_ref: values
            .remove("--sops-age-ref")
            .ok_or_else(|| "missing required --sops-age-ref".to_string())?,
        pki_ref: values
            .remove("--pki-ref")
            .ok_or_else(|| "missing required --pki-ref".to_string())?,
        output: values
            .remove("--output")
            .ok_or_else(|| "missing required --output".to_string())?,
        repo: values.remove("--repo").unwrap_or_else(|| ".".into()),
    }))
}

pub fn host_main(host: &str, args: &[String]) -> Result<()> {
    let args = match parse_host_args(args)? {
        HostParse::Help => {
            print!("{}", host_usage(host));
            return Ok(());
        }
        HostParse::Version => {
            println!("build-image {host} {VERSION}");
            return Ok(());
        }
        HostParse::Run(a) => a,
    };

    let repo = fs::canonicalize(&args.repo)
        .map_err(|e| format!("cannot resolve --repo {}: {e}", args.repo))?;
    if !repo.join("flake.nix").is_file() {
        return Err(format!("--repo {} is not a flake checkout", repo.display()));
    }
    let nix_paths_file = repo
        .join("configurations")
        .join(host)
        .join("image-paths.nix");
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

    let source_commit = source_commit(&repo)?;

    let (key_ref, aux_ref) = pki_field_refs(&args.pki_ref)?;
    let [passphrase, sops_age_key_raw, key_data, aux_data]: [Vec<u8>; 4] =
        read_1password_values(&[
            args.op_ref.clone(),
            args.sops_age_ref.clone(),
            key_ref.clone(),
            aux_ref.clone(),
        ])?
        .try_into()
        .map_err(|_| "unexpected 1Password response count".to_string())?;
    if passphrase.is_empty() {
        return Err("1Password passphrase reference resolved to an empty value".into());
    }
    if passphrase.contains(&0) {
        return Err("recovery passphrase contains a NUL byte".into());
    }
    let sops_age_key = normalize_age_key(sops_age_key_raw)?;

    let temp = TempDir::new(&format!("build-image-{host}"))?;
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

    validate_pki_material(&key_ref, &aux_ref, &key_data, &aux_data)?;
    validate_pem(&key_data, "PRIVATE KEY-----", "db.key")?;
    validate_pem(&aux_data, "CERTIFICATE-----", "db.pem")?;
    let key_dst = stage.join("keys/db.key");
    let aux_dst = stage.join("keys/db.pem");
    let key_write = write_private(&key_dst, &key_data);
    let mut key_data = key_data;
    key_data.fill(0);
    key_write?;
    write_private(&aux_dst, &aux_data)?;

    let build_timestamp = image_timestamp()?;
    eprintln!("build-image[{host}]: evaluating Nix image inputs");
    let paths_store = build_image_paths(
        &repo,
        &nix_paths_file,
        &[
            ("repo", repo.as_os_str()),
            ("buildTimestamp", OsStr::new(&build_timestamp)),
            ("sourceCommit", OsStr::new(&source_commit)),
        ],
    )?;
    let paths_text = fs::read_to_string(&paths_store)
        .map_err(|e| format!("cannot read path manifest {paths_store}: {e}"))?;
    let paths = PathSet::parse(&paths_text)?;
    let guest_path = paths.tool("guest", "bin/build-image")?;
    if !guest_path.is_file() {
        return Err(format!("guest binary missing: {}", guest_path.display()));
    }

    let staged_root = stage.join("paths.txt");
    write_private(&staged_root, paths_text.as_bytes())?;

    let input_paths = host_image_common::builder_input_paths(&paths);
    let guest_args = build_guest_args(host);
    let spec = build_spec(&stage, &guest_path, &input_paths, &guest_args);
    let spec_path = stage.join("build.json");
    write_private(&spec_path, spec.as_bytes())?;

    eprintln!("build-image[{host}]: building signed image in nix-linux-builder");
    run_image_builder(&spec_path)?;

    let built = stage.join("out").join(format!("{host}.img.zst"));
    let meta = fs::metadata(&built)
        .map_err(|e| format!("image builder did not produce {}: {e}", built.display()))?;
    if meta.len() == 0 {
        return Err("image builder produced an empty image".into());
    }
    let info_src = stage.join("out/IMAGE-INFO.txt");
    let manifest = fs::read_to_string(&info_src)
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

    let uapi_src = stage.join("out").join(UAPI16_MANIFEST_NAME);
    let uapi_meta = fs::metadata(&uapi_src)
        .map_err(|e| format!("image builder did not produce {UAPI16_MANIFEST_NAME}: {e}"))?;
    if uapi_meta.len() == 0 {
        return Err(format!(
            "image builder produced empty {UAPI16_MANIFEST_NAME}"
        ));
    }
    let uapi_dest = out_dir.join(UAPI16_MANIFEST_NAME);
    if fs::symlink_metadata(&uapi_dest).is_ok() {
        return Err(format!(
            "refusing to overwrite existing UAPI.16 manifest: {}",
            uapi_dest.display()
        ));
    }
    let info_dest = out_dir.join("IMAGE-INFO.txt");
    if fs::symlink_metadata(&info_dest).is_ok() {
        return Err(format!(
            "refusing to overwrite existing image metadata: {}",
            info_dest.display()
        ));
    }

    publish_output(&built, &output_path)?;
    for (src, dest) in &artifacts {
        publish_output(src, dest)?;
    }
    publish_output(&uapi_src, &uapi_dest)?;
    publish_output(&info_src, &info_dest)?;

    println!("{}", output_path.display());
    if !manifest.trim().is_empty() {
        print!("{manifest}");
        if !manifest.ends_with('\n') {
            println!();
        }
    }
    eprintln!("build-image[{host}]: wrote {}", output_path.display());
    for (_, dest) in &artifacts {
        eprintln!(
            "build-image[{host}]: wrote sysupdate artifact {}",
            dest.display()
        );
    }
    eprintln!(
        "build-image[{host}]: wrote UAPI.16 manifest {}",
        uapi_dest.display()
    );
    Ok(())
}

fn build_guest_args(host: &str) -> Vec<String> {
    vec![
        "guest".into(),
        host.into(),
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
        format!("/build-info/out/{host}.img.zst"),
    ]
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
        let file = std::fs::OpenOptions::new()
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

fn image_timestamp() -> Result<String> {
    format_timestamp(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| format!("system clock is before Unix epoch: {e}"))?
            .as_nanos(),
    )
}

fn format_timestamp(timestamp: u128) -> Result<String> {
    let formatted = format!("{timestamp:019}");
    if formatted.len() != 19 {
        return Err("timestamp exceeds the 19-digit sysupdate version field".into());
    }
    Ok(formatted)
}

fn parse_source_commit(text: &str) -> Result<String> {
    let commit = text.trim().to_ascii_lowercase();
    let valid_length = commit.len() == 40 || commit.len() == 64;
    if !valid_length || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("invalid source commit `{commit}`"));
    }
    Ok(commit)
}

fn source_commit(repo: &Path) -> Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "--verify", "HEAD"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to run git for source commit: {e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!("cannot resolve source commit: {}", err.trim()));
    }
    let text = String::from_utf8(output.stdout)
        .map_err(|_| "git source commit was not valid UTF-8".to_string())?;
    parse_source_commit(&text)
}

#[derive(Debug, PartialEq, Eq)]
struct Uapi16File {
    name: String,
    size: u64,
    sha256: String,
}

fn json_seq_record(json: &str) -> String {
    format!("\x1e{json}\n")
}

fn uapi16_root_json(source_commit: &str) -> String {
    format!(
        r#"{{"complete":"no","features":["sha256","size"],"mediaType":"application/vnd.uapi.16.manifest","order":"codepoint","xNixConfigSourceCommit":"{}"}}"#,
        json_escape(source_commit)
    )
}

fn uapi16_file_json(file: &Uapi16File) -> String {
    format!(
        r#"{{"name":"{}","sha256":"{}","size":{}}}"#,
        json_escape(&file.name),
        json_escape(&file.sha256),
        file.size
    )
}

fn uapi16_signature_json(key_hash: &str, data_base64: &str) -> String {
    format!(
        r#"{{"data":"{}","key":"{}","mechanism":"pkcs7","mediaType":"application/vnd.uapi.16.signature"}}"#,
        json_escape(data_base64),
        json_escape(key_hash)
    )
}

fn uapi16_trailer_json() -> &'static str {
    r#"{"mediaType":"application/vnd.uapi.16.trailer"}"#
}

fn uapi16_signed_prefix(source_commit: &str, files: &mut [Uapi16File]) -> String {
    files.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
    let mut prefix = json_seq_record(&uapi16_root_json(source_commit));
    for file in files {
        prefix.push_str(&json_seq_record(&uapi16_file_json(file)));
    }
    prefix
}

fn uapi16_manifest(prefix: &str, key_hash: &str, data_base64: &str) -> String {
    format!(
        "{prefix}{}{}",
        json_seq_record(&uapi16_signature_json(key_hash, data_base64)),
        json_seq_record(uapi16_trailer_json())
    )
}

fn write_uapi16_manifest(
    ps: &PathSet,
    out_dir: &Path,
    work: &Path,
    source_commit: &str,
    artifact_names: &[&str],
    key: &Path,
    cert: &Path,
    env: &[(String, String)],
) -> Result<()> {
    let mut files = Vec::with_capacity(artifact_names.len());
    for name in artifact_names {
        let path = out_dir.join(name);
        let meta = fs::metadata(&path)
            .map_err(|e| format!("cannot stat UAPI.16 artifact {}: {e}", path.display()))?;
        if meta.len() == 0 {
            return Err(format!("UAPI.16 artifact is empty: {}", path.display()));
        }
        files.push(Uapi16File {
            name: (*name).to_string(),
            size: meta.len(),
            sha256: sha256_output(ps, &path, env)?,
        });
    }
    let prefix = uapi16_signed_prefix(source_commit, &mut files);
    let openssl = ps.tool("openssl", "bin/openssl")?;
    let payload = work.join("uapi16-payload");
    let cert_der = work.join("uapi16-cert.der");
    let sig_der = work.join("uapi16-signature.der");
    let sig_b64 = work.join("uapi16-signature.b64");
    let result = (|| {
        fs::write(&payload, prefix.as_bytes())
            .map_err(|e| format!("write UAPI.16 signing payload: {e}"))?;
        let cert_s = cert.to_string_lossy().into_owned();
        let key_s = key.to_string_lossy().into_owned();
        let payload_s = payload.to_string_lossy().into_owned();
        let cert_der_s = cert_der.to_string_lossy().into_owned();
        let sig_der_s = sig_der.to_string_lossy().into_owned();
        let sig_b64_s = sig_b64.to_string_lossy().into_owned();
        run_tool(
            &openssl,
            &[
                "x509",
                "-in",
                &cert_s,
                "-outform",
                "DER",
                "-out",
                &cert_der_s,
            ],
            env,
        )?;
        let key_hash = sha256_output(ps, &cert_der, env)?;
        run_tool(
            &openssl,
            &[
                "cms", "-sign", "-binary", "-md", "sha256", "-in", &payload_s, "-signer", &cert_s,
                "-inkey", &key_s, "-outform", "DER", "-out", &sig_der_s,
            ],
            env,
        )?;
        command_output(
            &openssl,
            &[
                "cms".into(),
                "-verify".into(),
                "-binary".into(),
                "-inform".into(),
                "DER".into(),
                "-in".into(),
                sig_der_s.clone(),
                "-content".into(),
                payload_s.clone(),
                "-CAfile".into(),
                cert_s.clone(),
                "-out".into(),
                "/dev/null".into(),
            ],
            env,
            None,
        )?;
        run_tool(
            &openssl,
            &["base64", "-A", "-in", &sig_der_s, "-out", &sig_b64_s],
            env,
        )?;
        let data = fs::read_to_string(&sig_b64)
            .map_err(|e| format!("read UAPI.16 signature base64: {e}"))?;
        let data = data.trim();
        if data.is_empty() {
            return Err("UAPI.16 signature base64 is empty".into());
        }
        let manifest = uapi16_manifest(&prefix, &key_hash, data);
        let manifest_path = out_dir.join(UAPI16_MANIFEST_NAME);
        fs::write(&manifest_path, manifest.as_bytes())
            .map_err(|e| format!("write {}: {e}", manifest_path.display()))?;
        Ok(())
    })();
    for path in [&payload, &cert_der, &sig_der, &sig_b64] {
        let _ = fs::remove_file(path);
    }
    result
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
    let mut values = match parse_flags(
        args,
        &[
            "--paths",
            "--passphrase-file",
            "--sops-age-key-file",
            "--key",
            "--cert",
            "--output",
        ],
    )? {
        FlagParse::Help => return Err(guest_usage().into()),
        FlagParse::Version => return Err("unknown guest argument `-V`".into()),
        FlagParse::Values(values) => values,
    };
    Ok(GuestArgs {
        paths: values.remove("--paths").ok_or("missing --paths")?,
        passphrase_file: values
            .remove("--passphrase-file")
            .ok_or("missing --passphrase-file")?,
        sops_age_key_file: values
            .remove("--sops-age-key-file")
            .ok_or("missing --sops-age-key-file")?,
        key: values.remove("--key").ok_or("missing --key")?,
        aux: values.remove("--cert").ok_or("missing --cert")?,
        output: values.remove("--output").ok_or("missing --output")?,
    })
}

pub fn guest_main(host: &str, args: &[String]) -> Result<()> {
    let ga = parse_guest_args(args)?;
    let raw_paths = fs::read_to_string(&ga.paths)
        .map_err(|e| format!("cannot read paths manifest {}: {e}", ga.paths))?;
    let ps = PathSet::parse(&raw_paths)?;
    let pass = fs::read(&ga.passphrase_file)
        .map_err(|e| format!("cannot read passphrase file {}: {e}", ga.passphrase_file))?;
    if pass.is_empty() {
        return Err("recovery passphrase is empty".into());
    }
    if pass.contains(&0) {
        return Err("recovery passphrase contains a NUL byte".into());
    }
    fs::create_dir_all("/run").map_err(|e| format!("cannot create /run: {e}"))?;
    let keys_dir = PathBuf::from(format!("/run/{host}-keys"));
    if fs::symlink_metadata(&keys_dir).is_ok() {
        fs::remove_dir_all(&keys_dir)
            .map_err(|e| format!("cannot clean {}: {e}", keys_dir.display()))?;
    }
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&keys_dir)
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

    let result = guest_build(
        host,
        &ga,
        &ps,
        &fde_key,
        &sops_age_key_path,
        &key,
        &aux_path,
    );
    let _ = fs::remove_dir_all(&keys_dir);
    if result.is_ok() {
        cleanup_guest_work();
    }
    result
}

fn cleanup_guest_work() {
    cleanup_paths(&[
        "/build/root",
        "/build/root.img",
        "/build/root.verity",
        "/build/verity.padded",
        "/build/esp.img",
        "/build/disk.img",
        "/build/os-release",
        "/build/loader.conf",
        "/build/bin",
    ]);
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
    host: &str,
    ga: &GuestArgs,
    ps: &PathSet,
    fde_key: &Path,
    sops_age_key: &Path,
    key: &Path,
    aux_path: &Path,
) -> Result<()> {
    let env = tool_env(ps);
    let work = Path::new("/build");
    let source_commit = parse_source_commit(
        ps.get_opt("sourceCommit")
            .ok_or("missing sourceCommit in path manifest")?,
    )?;
    let root = work.join("root");
    prepare_guest_root(
        ps,
        &root,
        &[
            "usr", "usr/bin", "var", "run", "boot", "proc", "sys", "dev", "opt",
        ],
    )?;
    symlink("var/etc", root.join("etc")).map_err(|e| format!("symlink /etc: {e}"))?;
    symlink("var/home", root.join("home")).map_err(|e| format!("symlink /home: {e}"))?;
    symlink("var/roothome", root.join("root")).map_err(|e| format!("symlink /root: {e}"))?;
    symlink("var/tmp", root.join("tmp")).map_err(|e| format!("symlink /tmp: {e}"))?;
    let usrbinenv = ps
        .get_opt("usrbinenv")
        .ok_or("missing usrbinenv in path manifest")?;
    symlink(usrbinenv, root.join("usr/bin/env"))
        .map_err(|e| format!("symlink /usr/bin/env: {e}"))?;

    eprintln!("build-image[{host}]: copying closure into root image");
    copy_closure(ps, &root, &env)?;
    register_guest_closure(ps, &root, &env)?;

    eprintln!("build-image[{host}]: building ext4 root image");
    let root_img = work.join("root.img");
    create_root_image(ps, &root, &root_img, "nixos-root", &env)?;

    eprintln!("build-image[{host}]: computing dm-verity tree");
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
        "roothash={root_hash} systemd.verity_root_data=/dev/disk/by-partuuid/{data_tag} systemd.verity_root_hash=/dev/disk/by-partuuid/{hash_tag} rootfstype=ext4 init={toplevel}/init {params}",
        toplevel = ps.get_opt("toplevel").ok_or("missing toplevel")?
    );

    let os_release = work.join("os-release");
    fs::write(
        &os_release,
        format!(
            "NAME=NixOS\nID=nixos\nIMAGE_ID=nixos\nIMAGE_VERSION=\"{version}\"\nIMAGE_SOURCE_COMMIT=\"{source_commit}\"\nVERSION_ID=\"26.11\"\nPRETTY_NAME=\"NixOS 26.11 (signed)\"\n"
        ),
    )
    .map_err(|e| format!("write os-release: {e}"))?;
    let unsigned_uki = work.join("uki.unsigned.efi");
    let signed_uki = work.join(format!("nixos_{version}.efi"));
    build_uki(
        ps,
        kernel,
        initrd,
        &cmdline,
        &os_release,
        stub,
        "x64",
        &unsigned_uki,
        &env,
    )?;

    eprintln!("build-image[{host}]: signing UKI and systemd-boot");
    sign_artifact(ps, key, aux_path, &unsigned_uki, &signed_uki, &env)?;

    let systemd_boot_src = ps.get_opt("systemdBoot").ok_or("missing systemdBoot")?;
    let signed_boot = work.join("systemd-bootx64.efi");
    sign_artifact(
        ps,
        key,
        aux_path,
        Path::new(systemd_boot_src),
        &signed_boot,
        &env,
    )?;

    eprintln!("build-image[{host}]: building ESP");
    let esp_img = work.join("esp.img");
    create_esp_image(ps, &esp_img, 512 * 1024 * 1024, &env)?;
    mcopy_esp(ps, &esp_img, &signed_boot, "::/EFI/BOOT/BOOTX64.EFI", &env)?;
    mcopy_esp(
        ps,
        &esp_img,
        &signed_boot,
        "::/EFI/systemd/systemd-bootx64.efi",
        &env,
    )?;
    mcopy_esp(
        ps,
        &esp_img,
        &signed_uki,
        &format!("::/EFI/Linux/nixos_{version}+3-0.efi"),
        &env,
    )?;
    let loader_conf = work.join("loader.conf");
    fs::write(&loader_conf, "default nixos*\ntimeout 3\n")
        .map_err(|e| format!("write loader.conf: {e}"))?;
    mcopy_esp(ps, &esp_img, &loader_conf, "::/loader/loader.conf", &env)?;

    eprintln!("build-image[{host}]: sealing recovery and sops credentials");
    let systemd_creds = ps.tool("systemd", "bin/systemd-creds")?;
    let cred = work.join("luks-recovery.cred");
    seal_credential(&systemd_creds, fde_key, &cred, "luks-recovery", &env)?;
    mcopy_esp(ps, &esp_img, &cred, "::/luks-recovery.cred", &env)?;
    let sops_cred = work.join("sops-nix.cred");
    seal_credential(&systemd_creds, sops_age_key, &sops_cred, "sops-nix", &env)?;
    mcopy_esp(ps, &esp_img, &sops_cred, "::/sops-nix.cred", &env)?;

    eprintln!("build-image[{host}]: creating GPT disk layout");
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
    let starts = parse_partition_starts(&dump_text, &disk, &[1, 2, 3])?;
    let dd = ps.tool("coreutils", "bin/dd")?;
    for (part, file) in [(1u32, &esp_img), (2u32, &root_img), (3u32, &root_verity)] {
        let start = starts
            .get(&part)
            .ok_or_else(|| format!("missing start sector for partition {part}"))?;
        write_partition(&dd, &disk, file, *start, &env)?;
    }
    run_tool(&ps.tool("coreutils", "bin/sync")?, &[], &env)?;

    eprintln!("build-image[{host}]: compressing image");
    let out_path = PathBuf::from(&ga.output);
    let out_dir = compress_image(ps, &disk, &out_path, &env)?;
    let image_sha256 = sha256_output(ps, &out_path, &env)?;

    eprintln!("build-image[{host}]: publishing sysupdate artifacts");
    let zstd = ps.tool("zstd", "bin/zstd")?;
    publish_sysupdate_artifacts(
        &out_dir,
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
        "version={version}\nsource_commit={source_commit}\nroothash={root_hash}\ndata_uuid={data_tag}\nhash_uuid={hash_tag}\nsysupdate_root={root_artifact}\nsysupdate_verity={verity_artifact}\nsysupdate_efi={efi_artifact}\ncmdline={cmdline}\nimage_sha256={image_sha256}\nsigned=yes\n"
    );
    write_image_info(&out_dir, &info)?;
    write_uapi16_manifest(
        ps,
        &out_dir,
        work,
        &source_commit,
        &[
            root_artifact.as_str(),
            verity_artifact.as_str(),
            efi_artifact.as_str(),
        ],
        key,
        aux_path,
        &env,
    )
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn formats_timestamps_as_fixed_width_numeric_versions() {
        assert_eq!(
            format_timestamp(1_768_000_000_000_000_000).unwrap(),
            "1768000000000000000"
        );
        assert!(format_timestamp(10u128.pow(19)).is_err());
    }

    #[test]
    fn parses_source_commits() {
        let sha1 = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(
            parse_source_commit(&format!("  {}\n", sha1.to_ascii_uppercase())).unwrap(),
            sha1
        );
        let sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(parse_source_commit(sha256).unwrap(), sha256);
        assert!(parse_source_commit("").is_err());
        assert!(parse_source_commit("abc").is_err());
        assert!(parse_source_commit(&"g".repeat(40)).is_err());
        assert!(parse_source_commit(&"a".repeat(41)).is_err());
    }

    #[test]
    fn renders_uapi16_manifest_in_json_seq_with_pkcs7_signature() {
        let mut files = vec![
            Uapi16File {
                name: "nixos_b.verity.zst".into(),
                size: 22,
                sha256: "bb".repeat(32),
            },
            Uapi16File {
                name: "nixos_a.root.zst".into(),
                size: 11,
                sha256: "aa".repeat(32),
            },
        ];
        let source = "0123456789abcdef0123456789abcdef01234567";
        let prefix = uapi16_signed_prefix(source, &mut files);
        assert_eq!(files[0].name, "nixos_a.root.zst");
        let expected_prefix = format!(
            "{}{}{}",
            json_seq_record(&uapi16_root_json(source)),
            json_seq_record(&uapi16_file_json(&files[0])),
            json_seq_record(&uapi16_file_json(&files[1])),
        );
        assert_eq!(prefix, expected_prefix);
        assert!(prefix.starts_with('\x1e'));
        assert!(prefix.contains("\"complete\":\"no\""));
        assert!(prefix.contains("\"features\":[\"sha256\",\"size\"]"));
        assert!(prefix.contains("\"order\":\"codepoint\""));
        assert!(prefix
            .contains("\"xNixConfigSourceCommit\":\"0123456789abcdef0123456789abcdef01234567\""));
        let manifest = uapi16_manifest(&prefix, "keyhash", "c2ln");
        let expected_manifest = format!(
            "{prefix}{}{}",
            json_seq_record(&uapi16_signature_json("keyhash", "c2ln")),
            json_seq_record(uapi16_trailer_json()),
        );
        assert_eq!(manifest, expected_manifest);
        assert!(manifest.contains("\"mechanism\":\"pkcs7\""));
        assert!(manifest.contains("\"mediaType\":\"application/vnd.uapi.16.signature\""));
        assert!(manifest.ends_with("\x1e{\"mediaType\":\"application/vnd.uapi.16.trailer\"}\n"));
        assert!(!prefix.contains("application/vnd.uapi.16.signature"));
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
    fn parses_sfdisk_partition_starts() {
        let dump = "\
label: gpt
device: /build/disk.img
unit: sectors

/build/disk.img1 : start=        2048, size=     1048576, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, uuid=0AABC569-A8C1-40F6-A337-D0645912268E, name=\"ESP\"
/build/disk.img2 : start=     1050624, size=    33554432, type=4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709, uuid=24EE5142-39CB-110A-7174-2F70FB7DAEFA, name=\"nixos_x\"
/build/disk.img3 : start=    34605056, size=     1048576, type=2C7357ED-EBD2-46D9-AEC1-23D437EC2BF5, uuid=101A3B24-A38A-8321-70A4-DD9A5B637585, name=\"nixos_x_verity\"
";
        let starts =
            parse_partition_starts(dump, Path::new("/build/disk.img"), &[1, 2, 3]).unwrap();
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
        let temp = TempDir::new("build-image-hephaestus-test").unwrap();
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
        let manifest = "version=26.11\nsource_commit=0123456789abcdef0123456789abcdef01234567\nsysupdate_root=nixos_x_a.root.zst\nsysupdate_verity=nixos_x_b.verity.zst\nsysupdate_efi=nixos_x.efi.zst\n";
        assert_eq!(
            manifest_value(manifest, "source_commit").unwrap(),
            "0123456789abcdef0123456789abcdef01234567"
        );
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
    fn host_usage_and_guest_args_follow_the_target() {
        let usage = host_usage("talos");
        assert!(usage.starts_with("build-image talos"));
        assert!(usage.contains("Build a signed talos disk image"));
        let guest_args = build_guest_args("talos");
        assert_eq!(guest_args[1], "talos");
        assert_eq!(
            guest_args.last().map(String::as_str),
            Some("/build-info/out/talos.img.zst")
        );
    }

    #[test]
    fn build_spec_carries_guest_command_and_share_dirs() {
        let guest_args = [
            "guest".to_string(),
            "hephaestus".into(),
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
        let spec = build_spec(
            Path::new("/tmp/stage"),
            Path::new("/nix/store/guest/bin/build-image"),
            &["/nix/store/tool".to_string()],
            &guest_args,
        );
        assert!(spec.contains("\"system\": \"aarch64-linux\""));
        assert!(spec.contains("\"builder\": \"/nix/store/guest/bin/build-image\""));
        assert!(spec.contains("\"args\": [\"guest\", \"hephaestus\""));
        assert!(spec.contains("--sops-age-key-file"));
        assert!(spec.contains("/build-info/secrets/sops-age-key"));
        assert!(spec.contains("\"topTmpDir\": \"/tmp/stage\""));
        assert!(spec.contains("\"tmpDir\": \"/tmp/stage/build\""));
    }
}
