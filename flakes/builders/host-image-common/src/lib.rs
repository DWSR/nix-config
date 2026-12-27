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

pub fn json_string_tokens(text: &str) -> Vec<String> {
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

pub fn build_spec(
    stage: &Path,
    guest_path: &Path,
    input_paths: &[String],
    args: &[String],
) -> String {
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

pub fn pki_field_refs(item_ref: &str) -> Result<(String, String)> {
    let base = item_ref.trim_end_matches('/');
    if !base.starts_with("op://") || base.len() <= "op://".len() {
        return Err("--pki-ref must be a 1Password item reference like op://vault/item".into());
    }
    Ok((format!("{base}/db.key"), format!("{base}/db.pem")))
}

pub fn read_pki_from_1password(item_ref: &str) -> Result<(Vec<u8>, Vec<u8>)> {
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

pub fn read_op_value(reference: &str) -> Result<Vec<u8>> {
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

pub fn builder_input_paths(ps: &PathSet) -> Vec<String> {
    let mut paths = Vec::new();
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
        "openssl",
        "nix",
        "zstd",
        "coreutils",
    ] {
        if let Some(v) = ps.get_opt(key) {
            paths.push(v.to_string());
        }
    }
    paths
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

pub fn external_builder_kernel_initrd() -> Result<(String, String)> {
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

pub fn run_image_builder(spec_path: &Path) -> Result<()> {
    let (kernel, initrd) = external_builder_kernel_initrd()?;
    let nlb = env::var("NIX_LINUX_BUILDER")
        .unwrap_or_else(|_| "/usr/local/lib/nix-linux-builder/nix-linux-builder".into());
    if !Path::new(&nlb).is_file() {
        return Err(format!("nix-linux-builder not found: {nlb}"));
    }
    let mut cmd = Command::new(&nlb);
    cmd.args([
        "--kernel",
        &kernel,
        "--initrd",
        &initrd,
        "--memory-size",
        "8589934592",
        "--timeout",
        "1800",
    ])
    .arg(spec_path)
    .stdin(Stdio::null())
    .stdout(Stdio::inherit())
    .stderr(Stdio::inherit());
    let status = cmd
        .status()
        .map_err(|e| format!("failed to start nix-linux-builder: {e}"))?;
    if !status.success() {
        return Err(format!("nix-linux-builder failed with status {status}"));
    }
    Ok(())
}

pub fn build_image_paths<S: AsRef<OsStr>>(
    repo: &Path,
    nix_file: &Path,
    extra_args: &[(&str, S)],
) -> Result<String> {
    let mut cmd = Command::new("nix");
    cmd.args(["build", "--no-link", "--print-out-paths", "--impure", "-f"])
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
    Ok(path.to_string())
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
