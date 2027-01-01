use std::collections::HashMap;
use std::env;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{symlink, DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

pub type Result<T> = std::result::Result<T, String>;

pub const ROOT_IMAGE_BYTES: u64 = 8 * 1024 * 1024 * 1024;

pub enum FlagParse {
    Help,
    Version,
    Values(HashMap<String, String>),
}

pub fn parse_flags(args: &[String], known: &[&str]) -> Result<FlagParse> {
    let mut values = HashMap::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "-h" || arg == "--help" {
            return Ok(FlagParse::Help);
        }
        if arg == "-V" || arg == "--version" {
            return Ok(FlagParse::Version);
        }
        let (name, inline_value) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (arg.as_str(), None),
        };
        if !known.contains(&name) {
            return Err(format!("unknown argument `{arg}` (try --help)"));
        }
        let value = if let Some(value) = inline_value {
            value
        } else {
            i += 1;
            if i >= args.len() {
                return Err(format!("{name} requires a value"));
            }
            args[i].clone()
        };
        if value.is_empty() {
            return Err(format!("{name} must not be empty"));
        }
        if values.insert(name.to_string(), value).is_some() {
            return Err(format!("{name} specified more than once"));
        }
        i += 1;
    }
    Ok(FlagParse::Values(values))
}

pub struct TempDir {
    pub path: PathBuf,
}

impl TempDir {
    pub fn new(prefix: &str) -> Result<Self> {
        let base = env::temp_dir();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        for attempt in 0..100u32 {
            let path = base.join(format!(
                "{prefix}.{}.{}.{}",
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

pub fn json_escape(s: &str) -> String {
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

pub fn pki_field_refs(item_ref: &str) -> Result<(String, String)> {
    let base = item_ref.trim_end_matches('/');
    if !base.starts_with("op://") || base.len() <= "op://".len() {
        return Err("--pki-ref must be a 1Password item reference like op://vault/item".into());
    }
    Ok((format!("{base}/db.key"), format!("{base}/db.pem")))
}

pub fn read_pki_from_1password(item_ref: &str) -> Result<(Vec<u8>, Vec<u8>)> {
    let (key_ref, aux_ref) = pki_field_refs(item_ref)?;
    let [key, aux]: [Vec<u8>; 2] = read_1password_values(&[key_ref.clone(), aux_ref.clone()])?
        .try_into()
        .map_err(|_| "unexpected 1Password response count".to_string())?;
    validate_pki_material(&key_ref, &aux_ref, &key, &aux)?;
    Ok((key, aux))
}

pub fn validate_pki_material(key_ref: &str, aux_ref: &str, key: &[u8], aux: &[u8]) -> Result<()> {
    if key.is_empty() {
        return Err(format!("{key_ref} resolved to an empty value"));
    }
    if aux.is_empty() {
        return Err(format!("{aux_ref} resolved to an empty value"));
    }
    if key.contains(&0) || aux.contains(&0) {
        return Err("PKI material contains a NUL byte".into());
    }
    Ok(())
}

fn validate_age_key_line(line: &str) -> bool {
    line.starts_with("AGE-SECRET-KEY-")
}

pub fn normalize_age_key(mut key: Vec<u8>) -> Result<Vec<u8>> {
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

pub fn validate_pem(data: &[u8], marker: &str, label: &str) -> Result<()> {
    let text = std::str::from_utf8(data)
        .map_err(|_| format!("{label} from 1Password is not valid UTF-8 PEM"))?;
    if !text.contains("-----BEGIN ") || !text.contains(marker) || !text.contains("-----END ") {
        return Err(format!(
            "{label} from 1Password does not look like a PEM encoded signing artifact"
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OpSecretRef {
    reference: String,
    vault: String,
    item: String,
    field: String,
}

fn parse_op_secret_ref(reference: &str) -> Result<OpSecretRef> {
    let path = reference.split('?').next().unwrap_or(reference);
    let rest = path
        .strip_prefix("op://")
        .ok_or_else(|| format!("invalid 1Password reference `{reference}`"))?;
    let parts: Vec<&str> = rest.trim_end_matches('/').split('/').collect();
    if parts.len() < 3 || parts.iter().any(|part| part.is_empty()) {
        return Err(format!(
            "invalid 1Password reference `{reference}`: expected op://vault/item/field"
        ));
    }
    Ok(OpSecretRef {
        reference: reference.to_string(),
        vault: parts[0].to_string(),
        item: parts[1].to_string(),
        field: parts[parts.len() - 1].to_string(),
    })
}

fn op_item_queries(refs: &[OpSecretRef]) -> String {
    let mut items: Vec<(&str, &str)> = Vec::new();
    for r in refs {
        if !items.iter().any(|(v, i)| *v == r.vault && *i == r.item) {
            items.push((&r.vault, &r.item));
        }
    }
    let specs = items
        .into_iter()
        .map(|(vault, item)| {
            format!(
                "{{\"id\":\"{}\",\"vault\":{{\"name\":\"{}\"}}}}",
                json_escape(item),
                json_escape(vault)
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!("[{specs}]\n")
}

fn parse_op_item_get_items(output: &str) -> Result<Vec<serde_json::Value>> {
    let mut items = Vec::new();
    for value in serde_json::Deserializer::from_str(output).into_iter::<serde_json::Value>() {
        let value = value.map_err(|e| format!("invalid JSON from op item get: {e}"))?;
        match value {
            serde_json::Value::Array(values) => items.extend(values),
            serde_json::Value::Object(_) => items.push(value),
            _ => return Err("op item get returned a non-object JSON value".into()),
        }
    }
    if items.is_empty() {
        return Err("op item get returned no items".into());
    }
    Ok(items)
}

fn op_item_matches(item: &serde_json::Value, reference: &OpSecretRef) -> bool {
    let vault = item.get("vault");
    let vault_matches = vault.and_then(|v| v.get("name")).and_then(|v| v.as_str())
        == Some(reference.vault.as_str())
        || vault.and_then(|v| v.get("id")).and_then(|v| v.as_str())
            == Some(reference.vault.as_str());
    let item_matches = item.get("title").and_then(|v| v.as_str()) == Some(reference.item.as_str())
        || item.get("id").and_then(|v| v.as_str()) == Some(reference.item.as_str());
    vault_matches && item_matches
}

fn extract_op_field(
    items: &[serde_json::Value],
    reference: &OpSecretRef,
) -> Result<Option<Vec<u8>>> {
    let item = items
        .iter()
        .find(|item| op_item_matches(item, reference))
        .ok_or_else(|| {
            format!(
                "op item get did not return item `{}` in vault `{}`",
                reference.item, reference.vault
            )
        })?;
    let fields = item
        .get("fields")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "op item get item has no fields array".to_string())?;
    for field in fields {
        let label = field.get("label").and_then(|v| v.as_str());
        let id = field.get("id").and_then(|v| v.as_str());
        if label == Some(reference.field.as_str()) || id == Some(reference.field.as_str()) {
            return Ok(field
                .get("value")
                .and_then(|v| v.as_str())
                .map(|value| value.as_bytes().to_vec()));
        }
    }
    Ok(None)
}

fn read_1password_attachment_with(
    program: &Path,
    reference: &str,
    output_path: &Path,
) -> Result<Vec<u8>> {
    let out = Command::new(program)
        .args(["read", "--out-file"])
        .arg(output_path)
        .arg(reference)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to run 1Password CLI `op read`: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("op read failed: {}", err.trim()));
    }
    fs::read(output_path).map_err(|e| {
        format!(
            "cannot read 1Password attachment output {}: {e}",
            output_path.display()
        )
    })
}

fn read_1password_values_with(program: &Path, references: &[String]) -> Result<Vec<Vec<u8>>> {
    if references.is_empty() {
        return Err("no 1Password references requested".into());
    }
    let refs: Vec<OpSecretRef> = references
        .iter()
        .map(|reference| parse_op_secret_ref(reference))
        .collect::<Result<_>>()?;
    let input = op_item_queries(&refs);
    let mut child = Command::new(program)
        .args(["item", "get", "-", "--format", "json", "--reveal"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to run 1Password CLI `op`: {e}"))?;
    {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| "failed to open stdin for 1Password CLI `op`".to_string())?;
        stdin
            .write_all(input.as_bytes())
            .map_err(|e| format!("failed to send item requests to `op`: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("failed to wait for 1Password CLI `op`: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("op item get failed: {}", err.trim()));
    }
    let text = std::str::from_utf8(&out.stdout)
        .map_err(|_| "op item get output was not valid UTF-8".to_string())?;
    let items = parse_op_item_get_items(text)?;
    let mut attachment_temp: Option<TempDir> = None;
    let mut values = Vec::with_capacity(refs.len());
    for (index, reference) in refs.iter().enumerate() {
        let field = extract_op_field(&items, reference)
            .map_err(|e| format!("failed to read {}: {e}", reference.reference))?;
        if let Some(value) = field {
            values.push(value);
            continue;
        }
        if attachment_temp.is_none() {
            attachment_temp = Some(TempDir::new("host-image-common-op")?);
        }
        let temp_dir = attachment_temp.as_ref().expect("temp dir initialized");
        let output_path = temp_dir.path.join(format!("attachment-{index}"));
        let value = read_1password_attachment_with(program, &reference.reference, &output_path)
            .map_err(|e| {
                format!(
                    "failed to read {}: 1Password item `{}` in vault `{}` has no field or attachment `{}` ({e})",
                    reference.reference,
                    reference.item,
                    reference.vault,
                    reference.field
                )
            })?;
        values.push(value);
    }
    Ok(values)
}

pub fn read_1password_values(references: &[String]) -> Result<Vec<Vec<u8>>> {
    read_1password_values_with(Path::new("op"), references)
}

pub fn write_output_summary(
    output_path: &Path,
    manifest: &str,
    out: &mut impl Write,
) -> std::io::Result<()> {
    let mut summary = format!("{}\n", output_path.display());
    if !manifest.trim().is_empty() {
        summary.push_str(manifest);
        if !manifest.ends_with('\n') {
            summary.push('\n');
        }
    }
    out.write_all(summary.as_bytes())?;
    out.flush()
}

pub fn print_output_summary(output_path: &Path, manifest: &str) {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    if let Err(e) = write_output_summary(output_path, manifest, &mut out) {
        let stderr = std::io::stderr();
        let mut err = stderr.lock();
        let _ = writeln!(
            err,
            "warning: could not write output summary to stdout: {e}"
        );
    }
}

pub fn write_private(path: &Path, data: &[u8]) -> Result<()> {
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

pub fn copy_private(src: &Path, dst: &Path) -> Result<()> {
    fs::copy(src, dst)
        .map_err(|e| format!("cannot copy {} to {}: {e}", src.display(), dst.display()))?;
    fs::set_permissions(dst, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("cannot chmod {}: {e}", dst.display()))?;
    Ok(())
}

pub fn publish_output(src: &Path, dest: &Path) -> Result<()> {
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

pub struct PathSet {
    pub map: HashMap<String, String>,
}

impl PathSet {
    pub fn parse(text: &str) -> Result<Self> {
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

    pub fn get_opt(&self, key: &str) -> Option<&str> {
        self.map.get(key).map(String::as_str)
    }

    pub fn path(&self, key: &str) -> Result<PathBuf> {
        let v = self
            .get_opt(key)
            .ok_or_else(|| format!("missing path manifest entry `{key}`"))?;
        Ok(PathBuf::from(v))
    }

    pub fn tool(&self, key: &str, rel: &str) -> Result<PathBuf> {
        Ok(self.path(key)?.join(rel))
    }
}

pub fn tool_env(ps: &PathSet) -> Vec<(String, String)> {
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
        "openssl",
        "nix",
    ] {
        if let Some(base) = ps.get_opt(key) {
            parts.push(format!("{base}/bin"));
        }
    }
    vec![
        ("PATH".into(), parts.join(":")),
        ("LC_ALL".into(), "C".into()),
    ]
}

pub fn command_output(
    program: &Path,
    args: &[String],
    envs: &[(String, String)],
    stdin: Option<Stdio>,
) -> Result<Output> {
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

pub fn run_tool(program: &Path, args: &[&str], envs: &[(String, String)]) -> Result<()> {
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

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn run_vz_ssh(remote_command: &str) -> Result<()> {
    let status = Command::new("ssh")
        .args(["-o", "BatchMode=yes", "linux-builder", remote_command])
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .map_err(|e| format!("failed to start SSH to nix-darwin Linux builder: {e}"))?;
    if !status.success() {
        return Err(format!("nix-darwin Linux builder command failed: {status}"));
    }
    Ok(())
}

pub fn check_vz_builder_access() -> Result<()> {
    run_vz_ssh("sudo -n true")
}

fn stream_stage_to_vz(stage: &Path, remote_info: &str) -> Result<()> {
    let mut tar_command = Command::new("tar");
    tar_command
        .args(["-C"])
        .arg(stage)
        .args(["-cf", "-", "paths.txt", "keys"]);
    if stage.join("secrets").is_dir() {
        tar_command.arg("secrets");
    }
    let mut tar = tar_command
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("failed to start stage archive: {e}"))?;
    let mut ssh = Command::new("ssh")
        .args([
            "-o",
            "BatchMode=yes",
            "linux-builder",
            &format!(
                "sudo -n tar --no-same-owner -C {} -xf -",
                shell_quote(remote_info)
            ),
        ])
        .stdin(Stdio::from(tar.stdout.take().expect("tar stdout is piped")))
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("failed to start stage transfer to VZ builder: {e}"))?;
    let ssh_status = ssh
        .wait()
        .map_err(|e| format!("failed waiting for stage transfer: {e}"))?;
    let tar_status = tar
        .wait()
        .map_err(|e| format!("failed waiting for stage archive: {e}"))?;
    if !tar_status.success() || !ssh_status.success() {
        return Err(format!(
            "stage transfer failed (tar {tar_status}, ssh {ssh_status})"
        ));
    }
    Ok(())
}

fn stream_vz_output_to_stage(remote_out: &str, local_out: &Path) -> Result<()> {
    fs::create_dir_all(local_out)
        .map_err(|e| format!("cannot create {}: {e}", local_out.display()))?;
    let mut ssh = Command::new("ssh")
        .args([
            "-o",
            "BatchMode=yes",
            "linux-builder",
            &format!(
                "sudo -n tar -C {} -cf - .",
                shell_quote(remote_out)
            ),
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("failed to start output transfer from VZ builder: {e}"))?;
    let mut tar = Command::new("tar")
        .args(["-C"])
        .arg(local_out)
        .args(["-xf", "-"])
        .stdin(Stdio::from(ssh.stdout.take().expect("ssh stdout is piped")))
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("failed to start output extraction: {e}"))?;
    let tar_status = tar
        .wait()
        .map_err(|e| format!("failed waiting for output extraction: {e}"))?;
    let ssh_status = ssh
        .wait()
        .map_err(|e| format!("failed waiting for output transfer: {e}"))?;
    if !tar_status.success() || !ssh_status.success() {
        return Err(format!(
            "output transfer failed (tar {tar_status}, ssh {ssh_status})"
        ));
    }
    Ok(())
}

struct VzBuildStage {
    info: String,
    work: String,
}

impl Drop for VzBuildStage {
    fn drop(&mut self) {
        let command = format!(
            "sudo -n rm -rf -- {} {}",
            shell_quote(&self.info),
            shell_quote(&self.work)
        );
        let _ = Command::new("ssh")
            .args(["-o", "BatchMode=yes", "linux-builder", &command])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

pub fn run_image_builder(stage: &Path, guest: &Path, args: &[String]) -> Result<()> {
    let id = format!(
        "{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    );
    let remote = VzBuildStage {
        info: format!("/run/image-build-{id}"),
        work: format!("/nix/var/tmp/image-build-{id}"),
    };
    let setup = format!(
        "sudo -n install -d -m 0700 -- {} {} {}/build {}/out",
        shell_quote(&remote.info),
        shell_quote(&remote.work),
        shell_quote(&remote.work),
        shell_quote(&remote.work)
    );
    run_vz_ssh(&setup)?;
    stream_stage_to_vz(stage, &remote.info)?;
    run_vz_ssh(&format!(
        "sudo -n ln -s -- {} {}/out",
        shell_quote(&format!("{}/out", remote.work)),
        shell_quote(&remote.info)
    ))?;

    let mount_script = concat!(
        "set -eu; info=\"$1\"; build=\"$2\"; shift 2; ",
        "mkdir -p /build-info /build; ",
        "mount --bind \"$info\" /build-info; ",
        "mount --bind \"$build\" /build; ",
        "cd /build; exec \"$@\""
    );
    let mut command = format!(
        "sudo -n unshare --mount --propagation private /bin/sh -c {} sh {} {} {}",
        shell_quote(mount_script),
        shell_quote(&remote.info),
        shell_quote(&format!("{}/build", remote.work)),
        shell_quote(&guest.to_string_lossy())
    );
    for arg in args {
        command.push(' ');
        command.push_str(&shell_quote(arg));
    }
    run_vz_ssh(&command)?;
    stream_vz_output_to_stage(&format!("{}/out", remote.work), &stage.join("out"))
}

const VZ_STORE: &str = "ssh-ng://builder@linux-builder";

pub fn build_image_paths<S: AsRef<OsStr>>(
    repo: &Path,
    nix_file: &Path,
    extra_args: &[(&str, S)],
) -> Result<String> {
    let mut cmd = Command::new("nix");
    // Build into VZ's store so the guest can use every manifest path directly.
    cmd.args([
        "build",
        "--store",
        VZ_STORE,
        "--builders",
        "",
        "--no-link",
        "--print-out-paths",
        "--impure",
        "-f",
    ])
    .arg(nix_file);
    for (name, value) in extra_args {
        cmd.arg("--argstr").arg(*name).arg(value.as_ref());
    }
    cmd.arg("paths")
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
    let output = Command::new("nix")
        .args(["store", "cat", "--store", VZ_STORE, path])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to read image paths from VZ store: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "nix store cat image paths failed with status {}",
            output.status
        ));
    }
    String::from_utf8(output.stdout)
        .map_err(|_| "image paths manifest was not valid UTF-8".to_string())
}

pub fn prepare_guest_root(ps: &PathSet, root: &Path, dirs: &[&str]) -> Result<()> {
    let work = Path::new("/build");
    fs::create_dir_all(work).map_err(|e| format!("cannot create /build: {e}"))?;
    if fs::symlink_metadata(root).is_ok() {
        fs::remove_dir_all(root).map_err(|e| format!("cannot clean {}: {e}", root.display()))?;
    }
    fs::create_dir_all(root.join("nix/store"))
        .map_err(|e| format!("cannot create root tree: {e}"))?;
    for d in dirs {
        fs::create_dir_all(root.join(d)).map_err(|e| format!("cannot create /{d}: {e}"))?;
    }
    let bin_dir = Path::new("/build/bin");
    fs::create_dir_all(bin_dir).map_err(|e| format!("cannot create /build/bin: {e}"))?;
    symlink_tool(
        ps,
        "dosfstools",
        "bin/mkfs.fat",
        &bin_dir.join("mkfs.vfat"),
        "symlink mkfs.vfat",
    )?;
    symlink_tool(
        ps,
        "e2fsprogs",
        "bin/mke2fs",
        &bin_dir.join("mkfs.ext4"),
        "symlink mkfs.ext4",
    )?;
    Ok(())
}

fn symlink_tool(ps: &PathSet, key: &str, rel: &str, dest: &Path, label: &str) -> Result<()> {
    if fs::symlink_metadata(dest).is_ok() {
        let _ = fs::remove_file(dest);
    }
    symlink(ps.tool(key, rel)?, dest).map_err(|e| format!("{label}: {e}"))?;
    Ok(())
}

pub fn copy_closure(ps: &PathSet, root: &Path, env: &[(String, String)]) -> Result<()> {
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

pub fn register_guest_closure(ps: &PathSet, root: &Path, env: &[(String, String)]) -> Result<()> {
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
        env,
        Some(Stdio::from(registration)),
    )?;
    Ok(())
}

pub fn create_root_image(
    ps: &PathSet,
    root: &Path,
    root_img: &Path,
    label: &str,
    env: &[(String, String)],
) -> Result<()> {
    let f = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(root_img)
        .map_err(|e| format!("create root.img: {e}"))?;
    f.set_len(ROOT_IMAGE_BYTES)
        .map_err(|e| format!("truncate root.img: {e}"))?;
    drop(f);
    let mke2fs = ps.tool("e2fsprogs", "bin/mke2fs")?;
    let root_s = root.to_string_lossy().into_owned();
    let image_s = root_img.to_string_lossy().into_owned();
    run_tool(
        &mke2fs,
        &[
            "-t", "ext4", "-F", "-q", "-L", label, "-d", &root_s, &image_s,
        ],
        env,
    )?;
    Ok(())
}

pub fn build_uki(
    ps: &PathSet,
    kernel: &str,
    initrd: &str,
    cmdline: &str,
    os_release: &Path,
    stub: &str,
    efi_arch: &str,
    output: &Path,
    env: &[(String, String)],
) -> Result<()> {
    let ukify = ps.tool("ukify", "bin/ukify")?;
    let linux_arg = format!("--linux={kernel}");
    let initrd_arg = format!("--initrd={initrd}");
    let cmdline_arg = format!("--cmdline={cmdline}");
    let os_release_arg = format!("--os-release=@{}", os_release.display());
    let stub_arg = format!("--stub={stub}");
    let arch_arg = format!("--efi-arch={efi_arch}");
    let output_arg = format!("--output={}", output.display());
    run_tool(
        &ukify,
        &[
            "build",
            &linux_arg,
            &initrd_arg,
            &cmdline_arg,
            &os_release_arg,
            &stub_arg,
            &arch_arg,
            &output_arg,
        ],
        env,
    )
}

pub fn sign_artifact(
    ps: &PathSet,
    key: &Path,
    cert: &Path,
    input: &Path,
    output: &Path,
    env: &[(String, String)],
) -> Result<()> {
    let sbsign = ps.tool("sbsigntool", "bin/sbsign")?;
    let sbverify = ps.tool("sbsigntool", "bin/sbverify")?;
    let key_s = key.to_string_lossy().into_owned();
    let cert_s = cert.to_string_lossy().into_owned();
    let input_s = input.to_string_lossy().into_owned();
    let output_s = output.to_string_lossy().into_owned();
    run_tool(
        &sbsign,
        &[
            "--key", &key_s, "--cert", &cert_s, "--output", &output_s, &input_s,
        ],
        env,
    )?;
    run_tool(&sbverify, &["--cert", &cert_s, &output_s], env)
}

pub fn create_esp_image(
    ps: &PathSet,
    esp_img: &Path,
    size: u64,
    env: &[(String, String)],
) -> Result<()> {
    let f = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(esp_img)
        .map_err(|e| format!("create esp.img: {e}"))?;
    f.set_len(size)
        .map_err(|e| format!("truncate esp.img: {e}"))?;
    drop(f);
    let esp_s = esp_img.to_string_lossy().into_owned();
    run_tool(
        Path::new("/build/bin/mkfs.vfat"),
        &["-F", "32", "-n", "ESP", &esp_s],
        env,
    )?;
    let mmd = ps.tool("mtools", "bin/mmd")?;
    for dir in [
        "::/EFI",
        "::/EFI/BOOT",
        "::/EFI/systemd",
        "::/EFI/Linux",
        "::/loader",
    ] {
        run_tool(&mmd, &["-i", &esp_s, dir], env)?;
    }
    Ok(())
}

pub fn mcopy_esp(
    ps: &PathSet,
    esp_img: &Path,
    source: &Path,
    dest: &str,
    env: &[(String, String)],
) -> Result<()> {
    let mcopy = ps.tool("mtools", "bin/mcopy")?;
    let esp_s = esp_img.to_string_lossy().into_owned();
    let source_s = source.to_string_lossy().into_owned();
    run_tool(&mcopy, &["-i", &esp_s, &source_s, dest], env)
}

pub fn compress_image(
    ps: &PathSet,
    disk: &Path,
    out_path: &Path,
    env: &[(String, String)],
) -> Result<PathBuf> {
    let out_dir = out_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or("output path must have a parent directory")?;
    fs::create_dir_all(out_dir)
        .map_err(|e| format!("create output dir {}: {e}", out_dir.display()))?;
    let zstd = ps.tool("zstd", "bin/zstd")?;
    let out_s = out_path.to_string_lossy().into_owned();
    let disk_s = disk.to_string_lossy().into_owned();
    run_tool(
        &zstd,
        &["-T0", "-3", "-q", "-f", "-o", &out_s, &disk_s],
        env,
    )?;
    let out_meta = fs::metadata(out_path)
        .map_err(|e| format!("cannot stat output {}: {e}", out_path.display()))?;
    if out_meta.len() == 0 {
        return Err("compressed image is empty".into());
    }
    Ok(out_dir.to_path_buf())
}

pub fn sha256_output(ps: &PathSet, path: &Path, env: &[(String, String)]) -> Result<String> {
    let sha256sum = ps.tool("coreutils", "bin/sha256sum")?;
    let path_s = path.to_string_lossy().into_owned();
    let sha_out = command_output(&sha256sum, &[path_s], env, None)?;
    Ok(String::from_utf8_lossy(&sha_out.stdout)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string())
}

pub fn write_image_info(out_dir: &Path, info: &str) -> Result<()> {
    fs::write(out_dir.join("IMAGE-INFO.txt"), info)
        .map_err(|e| format!("write IMAGE-INFO.txt: {e}"))
}

pub fn parse_partition_starts(
    dump: &str,
    disk: &Path,
    required: &[u32],
) -> Result<HashMap<u32, u64>> {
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
    for part in required {
        if !starts.contains_key(part) {
            return Err(format!("sfdisk dump did not include partition {part}"));
        }
    }
    Ok(starts)
}

pub fn write_partition(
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

pub fn cleanup_paths(paths: &[&str]) {
    for p in paths {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flags() {
        let args = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let FlagParse::Values(values) = parse_flags(
            &args(&["--name", "value", "--other=two"]),
            &["--name", "--other"],
        )
        .unwrap() else {
            panic!("expected values");
        };
        assert_eq!(values.get("--name").map(String::as_str), Some("value"));
        assert_eq!(values.get("--other").map(String::as_str), Some("two"));
        assert!(parse_flags(&args(&["--name", "a", "--name", "b"]), &["--name"]).is_err());
        assert!(parse_flags(&args(&["--unknown"]), &["--name"]).is_err());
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
    fn json_escape_handles_quotes_and_controls() {
        assert_eq!(json_escape("a\"b\\c\n"), "a\\\"b\\\\c\\n");
    }

    #[test]
    fn shell_quote_escapes_single_quotes() {
        assert_eq!(shell_quote("a'b"), "'a'\\''b'");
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
    fn parses_and_deduplicates_op_item_queries() {
        let refs = [
            parse_op_secret_ref("op://Infrastructure/Recovery/password").unwrap(),
            parse_op_secret_ref("op://Infrastructure/Recovery/notesPlain").unwrap(),
            parse_op_secret_ref("op://Private/age/notesPlain?attribute=value").unwrap(),
        ];
        assert_eq!(refs[0].vault, "Infrastructure");
        assert_eq!(refs[0].item, "Recovery");
        assert_eq!(refs[0].field, "password");
        assert_eq!(refs[2].field, "notesPlain");
        assert_eq!(
            op_item_queries(&refs),
            "[{\"id\":\"Recovery\",\"vault\":{\"name\":\"Infrastructure\"}},{\"id\":\"age\",\"vault\":{\"name\":\"Private\"}}]\n"
        );
        assert!(parse_op_secret_ref("op://vault/item").is_err());
        assert!(parse_op_secret_ref("not-a-ref").is_err());
    }

    #[test]
    fn fetches_all_secret_fields_in_one_op_item_get() {
        let temp = TempDir::new("host-image-common-test").unwrap();
        let script = temp.path.join("op");
        let response = temp.path.join("response.json");
        let args_log = temp.path.join("args.log");
        let stdin_log = temp.path.join("stdin.log");
        fs::write(
            &response,
            r#"[
            {"id":"id1","title":"Recovery","vault":{"name":"Infrastructure"},"fields":[{"id":"password","label":"password","value":"pass\nline"}]},
            {"id":"id2","title":"Hephaestus Secure Boot PKI","vault":{"name":"Infrastructure"},"fields":[{"id":"db.key","label":"db.key","value":"KEY"},{"id":"db.pem","label":"db.pem","value":"CERT"}]}
            ]"#,
        )
        .unwrap();
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\ncat > '{}'\ncat '{}'\n",
                args_log.display(),
                stdin_log.display(),
                response.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

        let refs = vec![
            "op://Infrastructure/Recovery/password".to_string(),
            "op://Infrastructure/Hephaestus Secure Boot PKI/db.key".to_string(),
            "op://Infrastructure/Hephaestus Secure Boot PKI/db.pem".to_string(),
        ];
        let values = read_1password_values_with(&script, &refs).unwrap();
        assert_eq!(
            values,
            vec![b"pass\nline".to_vec(), b"KEY".to_vec(), b"CERT".to_vec()]
        );
        assert_eq!(
            fs::read_to_string(&args_log).unwrap(),
            "item\nget\n-\n--format\njson\n--reveal\n"
        );
        assert_eq!(
            fs::read_to_string(&stdin_log).unwrap(),
            "[{\"id\":\"Recovery\",\"vault\":{\"name\":\"Infrastructure\"}},{\"id\":\"Hephaestus Secure Boot PKI\",\"vault\":{\"name\":\"Infrastructure\"}}]\n"
        );
    }

    #[test]
    fn fetches_1password_attachments_when_fields_are_missing() {
        let temp = TempDir::new("host-image-common-attachment-test").unwrap();
        let script = temp.path.join("op");
        let response = temp.path.join("response.json");
        let item_args = temp.path.join("item-args.log");
        let item_stdin = temp.path.join("item-stdin.log");
        let read_refs = temp.path.join("read-refs.log");
        fs::write(
            &response,
            r#"[
            {"id":"id2","title":"Hephaestus Secure Boot PKI","vault":{"name":"Infrastructure"},"fields":[]}
            ]"#,
        )
        .unwrap();
        fs::write(
            &script,
            format!(
                r#"#!/bin/sh
case "$1" in
item)
  printf '%s\n' "$@" > '{}'
  cat > '{}'
  cat '{}'
  ;;
read)
  printf '%s\n' "$4" >> '{}'
  case "$4" in
  */db.key) printf 'KEY' > "$3" ;;
  */db.pem) printf 'CERT' > "$3" ;;
  *) exit 1 ;;
  esac
  ;;
esac
"#,
                item_args.display(),
                item_stdin.display(),
                response.display(),
                read_refs.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

        let refs = vec![
            "op://Infrastructure/Hephaestus Secure Boot PKI/db.key".to_string(),
            "op://Infrastructure/Hephaestus Secure Boot PKI/db.pem".to_string(),
        ];
        let values = read_1password_values_with(&script, &refs).unwrap();
        assert_eq!(values, vec![b"KEY".to_vec(), b"CERT".to_vec()]);
        assert_eq!(
            fs::read_to_string(&item_args).unwrap(),
            "item\nget\n-\n--format\njson\n--reveal\n"
        );
        assert_eq!(
            fs::read_to_string(&read_refs).unwrap(),
            "op://Infrastructure/Hephaestus Secure Boot PKI/db.key\nop://Infrastructure/Hephaestus Secure Boot PKI/db.pem\n"
        );
    }

    #[test]
    fn formats_output_summary_without_requiring_trailing_newline() {
        let path = Path::new("/tmp/image.img.zst");
        let mut out = Vec::new();
        write_output_summary(path, "version=1\nsigned=yes", &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "/tmp/image.img.zst\nversion=1\nsigned=yes\n"
        );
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

    #[test]
    fn parses_sfdisk_partition_starts() {
        let dump = "\
label: gpt
device: /build/disk.img
unit: sectors

/build/disk.img1 : start=        2048, size=     1048576, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, uuid=0AABC569-A8C1-40F6-A337-D0645912268E, name=\"ESP\"
/build/disk.img2 : start=     1050624, size=    16777216, type=4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709, uuid=24EE5142-39CB-110A-7174-2F70FB7DAEFA, name=\"nixos-installer\"
";
        let starts = parse_partition_starts(dump, Path::new("/build/disk.img"), &[1, 2]).unwrap();
        assert_eq!(starts.get(&1), Some(&2048));
        assert_eq!(starts.get(&2), Some(&1050624));
        assert!(parse_partition_starts(dump, Path::new("/build/disk.img"), &[3]).is_err());
    }
}
