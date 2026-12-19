//! Stage the locked Nixtest source and focused pilot paths in a worker store.

use crate::util::{
    compact, path_display, pretty, py_display, py_repr, py_repr_str, py_truthy, Arg, ArgReader,
};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

const SCHEMA_VERSION: i64 = 2;
const IDENTITY_FIELDS: [&str; 6] = ["type", "owner", "repo", "rev", "dir", "narHash"];
const REQUIRED_IDENTITY_FIELDS: [&str; 6] = IDENTITY_FIELDS;
const DEFAULT_AREA: &str = "home-base";
const DEFAULT_CHECK: &str = "nixtest-tailscale-serve";
const DEFAULT_APP: &str = "nixtest-eval-tailscale-serve";
const DEFAULT_CACHE_SUBDIR: &str = "nixtest-stage";
const STORE_PREFIX: &str = "/nix/store/";

fn read_json_error(path: &Path, label: &str) -> Result<Value, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read {label} {}: {error}", path_display(path)))?;
    serde_json::from_str(&text)
        .map_err(|error| format!("{label} {} is not valid JSON: {error}", path_display(path)))
}

fn lock_identity(root: &Path, lock_rel: &str, label: &str) -> Result<Value, String> {
    let path = root.join(lock_rel);
    let data = read_json_error(&path, &format!("{label} lock"))?;
    let nodes = data
        .as_object()
        .and_then(|map| map.get("nodes"))
        .and_then(Value::as_object);
    let nodes = match nodes {
        Some(nodes) => nodes,
        None => {
            return Err(format!(
                "{label} lock {} has no nodes object",
                path_display(&path)
            ))
        }
    };
    let node = match nodes.get("nixtest").and_then(Value::as_object) {
        Some(node) => node,
        None => {
            return Err(format!(
                "{label} lock {} is missing the test-only 'nixtest' input node",
                path_display(&path)
            ))
        }
    };
    let locked = match node.get("locked").and_then(Value::as_object) {
        Some(locked) => locked,
        None => {
            return Err(format!(
                "{label} lock {} has no locked 'nixtest' identity",
                path_display(&path)
            ))
        }
    };
    let missing: Vec<&str> = REQUIRED_IDENTITY_FIELDS
        .iter()
        .copied()
        .filter(|field| {
            !locked
                .get(*field)
                .and_then(Value::as_str)
                .map(|value| !value.is_empty())
                .unwrap_or(false)
        })
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "{label} lock {} nixtest identity is missing {}",
            path_display(&path),
            missing.join(", ")
        ));
    }
    let mut identity = Map::new();
    for field in IDENTITY_FIELDS {
        identity.insert(field.to_string(), locked[field].clone());
    }
    if identity.get("type").and_then(Value::as_str) == Some("path") {
        return Err(format!(
            "{label} lock {} nixtest identity must be an immutable external source, not type 'path'",
            path_display(&path)
        ));
    }
    Ok(Value::Object(identity))
}

pub fn read_lock_identities(root: &Path) -> Result<(Value, Value), String> {
    let root_identity = lock_identity(root, "flake.lock", "root")?;
    let home_base_identity = lock_identity(root, "flakes/home-base/flake.lock", "Home Base")?;
    if root_identity != home_base_identity {
        return Err(format!(
            "root and Home Base nixtest lock identities disagree: root {} ({}); Home Base {} ({}); make both locks record the same pin before staging",
            describe_identity(&root_identity),
            path_display(&root.join("flake.lock")),
            describe_identity(&home_base_identity),
            path_display(&root.join("flakes/home-base/flake.lock")),
        ));
    }
    Ok((root_identity, home_base_identity))
}

fn describe_identity(identity: &Value) -> String {
    let map = match identity.as_object() {
        Some(map) => map,
        None => return "no recorded identity".to_string(),
    };
    let url = map
        .get("url")
        .filter(|value| py_truthy(value))
        .map(py_display);
    let source = match url {
        Some(url) => url,
        None => format!(
            "{}:{}/{}",
            py_display(map.get("type").unwrap_or(&Value::Null)),
            py_display(map.get("owner").unwrap_or(&Value::Null)),
            py_display(map.get("repo").unwrap_or(&Value::Null)),
        ),
    };
    let mut details = vec![source];
    for (key, prefix) in [("rev", "rev="), ("dir", "dir="), ("narHash", "narHash=")] {
        if let Some(value) = map.get(key).filter(|value| py_truthy(value)) {
            details.push(format!("{prefix}{}", py_display(value)));
        }
    }
    details.join(" ")
}

fn safe_component(value: &str) -> String {
    let mut out = String::new();
    let mut in_bad = false;
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '-' {
            out.push(ch);
            in_bad = false;
        } else if !in_bad {
            out.push('_');
            in_bad = true;
        }
    }
    if out.is_empty() {
        "unknown".to_string()
    } else {
        out
    }
}

fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut message = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in message.chunks(64) {
        let mut w = [0u32; 64];
        for index in 0..16 {
            w[index] = u32::from_be_bytes([
                chunk[index * 4],
                chunk[index * 4 + 1],
                chunk[index * 4 + 2],
                chunk[index * 4 + 3],
            ]);
        }
        for index in 16..64 {
            let s0 = w[index - 15].rotate_right(7)
                ^ w[index - 15].rotate_right(18)
                ^ (w[index - 15] >> 3);
            let s1 = w[index - 2].rotate_right(17)
                ^ w[index - 2].rotate_right(19)
                ^ (w[index - 2] >> 10);
            w[index] = w[index - 16]
                .wrapping_add(s0)
                .wrapping_add(w[index - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[index])
                .wrapping_add(w[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for (index, word) in h.iter().enumerate() {
        out[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn cache_key(system: &str, root_identity: &Value, home_base_identity: &Value) -> String {
    let payload = json!({
        "system": system,
        "root": root_identity,
        "homeBase": home_base_identity,
    });
    let canonical = compact(&payload);
    let digest = hex(&sha256(canonical.as_bytes()));
    let rev = root_identity.get("rev").map(py_display).unwrap_or_default();
    let rev_prefix: String = rev.chars().take(12).collect();
    let rev_part = if rev_prefix.is_empty() {
        "unknown".to_string()
    } else {
        rev_prefix
    };
    format!(
        "{}-nixtest-{}-{}",
        safe_component(system),
        rev_part,
        &digest[..16]
    )
}

fn utc_timestamp() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    let days = seconds.div_euclid(86_400);
    let time = seconds.rem_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = y + if month <= 2 { 1 } else { 0 };
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        time / 3600,
        (time % 3600) / 60,
        time % 60
    )
}

fn default_cache_dir() -> PathBuf {
    let base = match std::env::var("XDG_CACHE_HOME") {
        Ok(value) if !value.is_empty() => PathBuf::from(value),
        _ => match std::env::var("HOME") {
            Ok(home) if !home.is_empty() => PathBuf::from(home).join(".cache"),
            _ => std::env::temp_dir(),
        },
    };
    base.join(DEFAULT_CACHE_SUBDIR)
}

fn resolve(path: &Path) -> PathBuf {
    if let Ok(resolved) = std::fs::canonicalize(path) {
        return resolved;
    }
    // Resolve the nearest existing ancestor so non-existent cache directories
    // still normalize symlinked parents.
    let mut remaining: Vec<std::ffi::OsString> = Vec::new();
    let mut current = path.to_path_buf();
    loop {
        if let Ok(resolved) = std::fs::canonicalize(&current) {
            let mut out = resolved;
            for part in remaining.iter().rev() {
                out.push(part);
            }
            return out;
        }
        match current.file_name() {
            Some(name) => {
                remaining.push(name.to_os_string());
                if !current.pop() {
                    break;
                }
            }
            None => break,
        }
    }
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

fn expand_user(path: &str) -> PathBuf {
    if path == "~" {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home);
        }
    }
    if let Some(rest) = path.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(path)
}

fn resolve_cache_dir(root: &Path, cache_dir: Option<&str>) -> Result<PathBuf, String> {
    let root_path = resolve(root);
    let candidate = match cache_dir {
        Some(value) => expand_user(value),
        None => default_cache_dir(),
    };
    let resolved = resolve(&candidate);
    if resolved == root_path || resolved.starts_with(&root_path) {
        return Err(format!(
            "cache directory {} is inside the repository {}; stage writes only to a runner-local path outside the checkout",
            path_display(&resolved),
            path_display(&root_path)
        ));
    }
    Ok(resolved)
}

fn is_store_path_str(value: &str) -> bool {
    if !value.starts_with(STORE_PREFIX) {
        return false;
    }
    let leaf = &value[STORE_PREFIX.len()..];
    !leaf.is_empty() && !leaf.contains('/')
}

fn is_store_path_value(value: &Value) -> bool {
    value.as_str().map(is_store_path_str).unwrap_or(false)
}

fn path_exists(value: &str) -> bool {
    if let Ok(fake) = std::env::var("NIXTEST_STAGE_TEST_PATHS") {
        return fake.split(':').any(|entry| entry == value);
    }
    Path::new(value).exists()
}

fn store_path_exists(value: &str, nix_bin: &str, store: Option<&str>) -> bool {
    if !is_store_path_str(value) {
        return false;
    }
    match store {
        None => path_exists(value),
        Some(store_uri) => Command::new(nix_bin)
            .args(["--store", store_uri, "path-info", value])
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false),
    }
}

fn verify_store_path_value(
    value: &Value,
    label: &str,
    nix_bin: &str,
    store: Option<&str>,
) -> Result<(), String> {
    if !is_store_path_value(value) {
        return Err(format!(
            "{label} is not a Nix store path: {}",
            py_repr(value)
        ));
    }
    let text = value.as_str().unwrap();
    if !store_path_exists(text, nix_bin, store) {
        let target = store.unwrap_or("the worker store");
        return Err(format!("{label} is missing from {target}: {text}"));
    }
    Ok(())
}

fn verify_store_path(
    value: &str,
    label: &str,
    nix_bin: &str,
    store: Option<&str>,
) -> Result<(), String> {
    if !is_store_path_str(value) {
        return Err(format!(
            "{label} is not a Nix store path: {}",
            py_repr_str(value)
        ));
    }
    if !store_path_exists(value, nix_bin, store) {
        let target = store.unwrap_or("the worker store");
        return Err(format!("{label} is missing from {target}: {value}"));
    }
    Ok(())
}

fn urlencode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        let ch = byte as char;
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~') {
            out.push(ch);
        } else if ch == ' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn flake_ref(identity: &Value) -> Result<String, String> {
    let source_type = identity.get("type").cloned().unwrap_or(Value::Null);
    let source_text = source_type.as_str().unwrap_or("");
    if source_text != "github" && source_text != "gitlab" {
        return Err(format!(
            "cannot archive locked nixtest source type {}; only github and gitlab sources are supported",
            py_repr(&source_type)
        ));
    }
    let mut reference = format!(
        "{source_text}:{}/{}/{}",
        py_display(identity.get("owner").unwrap_or(&Value::Null)),
        py_display(identity.get("repo").unwrap_or(&Value::Null)),
        py_display(identity.get("rev").unwrap_or(&Value::Null)),
    );
    let mut params: Vec<(&str, String)> = Vec::new();
    if let Some(dir) = identity.get("dir").filter(|value| py_truthy(value)) {
        params.push(("dir", py_display(dir)));
    }
    if let Some(nar_hash) = identity.get("narHash").filter(|value| py_truthy(value)) {
        params.push(("narHash", py_display(nar_hash)));
    }
    if !params.is_empty() {
        reference.push('?');
        reference.push_str(
            &params
                .iter()
                .map(|(key, value)| format!("{key}={}", urlencode(value)))
                .collect::<Vec<_>>()
                .join("&"),
        );
    }
    Ok(reference)
}

fn excerpt(value: Option<&str>, limit: usize) -> String {
    let text = value.unwrap_or("").trim();
    let chars: Vec<char> = text.chars().collect();
    if chars.len() > limit {
        format!(
            "...{}",
            chars[chars.len() - limit..].iter().collect::<String>()
        )
    } else {
        text.to_string()
    }
}

fn run_nix(
    argv: &[String],
    nix_bin: &str,
    cwd: Option<&Path>,
    store: Option<&str>,
) -> Result<String, String> {
    let mut command = Command::new(nix_bin);
    if let Some(store) = store {
        if !store.is_empty() {
            command.args(["--store", store]);
        }
    }
    command.args(argv);
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let output = command
        .output()
        .map_err(|error| format!("cannot run nix ({nix_bin}): {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let detail = {
            let err_text = excerpt(Some(&stderr), 4000);
            if !err_text.is_empty() {
                err_text
            } else {
                let out_text = excerpt(Some(&stdout), 4000);
                if !out_text.is_empty() {
                    out_text
                } else {
                    "no output".to_string()
                }
            }
        };
        let command_text = argv.iter().take(2).cloned().collect::<Vec<_>>().join(" ");
        return Err(format!(
            "nix {command_text} failed (exit {}): {detail}",
            output.status.code().unwrap_or(-1)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

pub fn source_revision(
    root: &Path,
    nix_bin: &str,
    store: Option<&str>,
    offline: bool,
) -> Result<String, String> {
    let root_path = resolve(root);
    let mut argv = vec![
        "flake".to_string(),
        "metadata".to_string(),
        "--json".to_string(),
        "--no-write-lock-file".to_string(),
    ];
    if offline {
        argv.push("--offline".to_string());
    }
    argv.push(format!("path:{}", path_display(&root_path)));
    let stdout = run_nix(&argv, nix_bin, None, store)?;
    let metadata: Value = serde_json::from_str(&stdout)
        .map_err(|error| format!("nix flake metadata returned invalid JSON: {error}"))?;
    let revision = metadata
        .as_object()
        .and_then(|map| map.get("locked"))
        .and_then(Value::as_object)
        .and_then(|locked| locked.get("narHash"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    match revision {
        Some(revision) => Ok(revision),
        None => Err(format!(
            "nix flake metadata for {} did not report a source narHash",
            path_display(&root_path)
        )),
    }
}

fn last_line(value: &str) -> Result<String, String> {
    let lines: Vec<&str> = value
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    match lines.last() {
        Some(line) => Ok(line.to_string()),
        None => Err("nix returned no output".to_string()),
    }
}

pub fn stage_source(
    identity: &Value,
    offline: bool,
    nix_bin: &str,
    cwd: &Path,
    store: Option<&str>,
) -> Result<String, String> {
    let mut argv = vec![
        "flake".to_string(),
        "archive".to_string(),
        "--json".to_string(),
        "--no-write-lock-file".to_string(),
    ];
    if offline {
        argv.push("--offline".to_string());
    }
    if let Some(store) = store {
        if !store.is_empty() {
            argv.push("--to".to_string());
            argv.push(store.to_string());
        }
    }
    argv.push(flake_ref(identity)?);
    let stdout = run_nix(&argv, nix_bin, Some(cwd), None)?;
    let archive: Value = serde_json::from_str(&stdout)
        .map_err(|error| format!("nix flake archive returned invalid JSON: {error}"))?;
    let source = archive
        .as_object()
        .and_then(|map| map.get("path"))
        .cloned()
        .unwrap_or(Value::Null);
    verify_store_path_value(&source, "locked source", nix_bin, store)?;
    Ok(source.as_str().unwrap().to_string())
}

pub fn write_manifest(manifest: &Value, manifest_file: &Path) -> Result<(), String> {
    let parent = manifest_file
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    std::fs::create_dir_all(&parent).map_err(|error| {
        format!(
            "cannot write staged manifest {}: {error}",
            path_display(manifest_file)
        )
    })?;
    use std::io::Write;
    let counter = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let temporary = parent.join(format!(".manifest-{}-{counter}", std::process::id()));
    let result = (|| -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|error| error.to_string())?;
        file.write_all(format!("{}\n", pretty(manifest)).as_bytes())
            .map_err(|error| error.to_string())?;
        file.flush().map_err(|error| error.to_string())?;
        file.sync_all().map_err(|error| error.to_string())?;
        std::fs::rename(&temporary, manifest_file).map_err(|error| error.to_string())?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!(
            "cannot write staged manifest {}: {error}",
            path_display(manifest_file)
        ));
    }
    Ok(())
}

fn read_manifest(manifest_file: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(manifest_file).map_err(|error| {
        format!(
            "cannot read staged manifest {}: {error}",
            path_display(manifest_file)
        )
    })?;
    let manifest: Value = serde_json::from_str(&text).map_err(|error| {
        format!(
            "malformed staged input manifest {}: {error}",
            path_display(manifest_file)
        )
    })?;
    if !manifest.is_object() {
        return Err(format!(
            "malformed staged input manifest {}: expected a JSON object",
            path_display(manifest_file)
        ));
    }
    if manifest.get("schemaVersion") != Some(&json!(SCHEMA_VERSION)) {
        return Err(format!(
            "malformed staged input manifest {}: unsupported schemaVersion {}",
            path_display(manifest_file),
            py_repr(manifest.get("schemaVersion").unwrap_or(&Value::Null))
        ));
    }
    Ok(manifest)
}

fn find_stale_manifest(base: &Path, system: &str, expected_key: &str) -> Option<(PathBuf, Value)> {
    if !base.is_dir() {
        return None;
    }
    let mut entries: Vec<PathBuf> = std::fs::read_dir(base)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for directory in entries {
        if !directory.is_dir() {
            continue;
        }
        let manifest_file = directory.join("manifest.json");
        if !manifest_file.is_file() {
            continue;
        }
        let manifest: Value = match std::fs::read_to_string(&manifest_file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
        {
            Some(manifest) => manifest,
            None => continue,
        };
        if !manifest.is_object() || manifest.get("system").and_then(Value::as_str) != Some(system) {
            continue;
        }
        if manifest.get("cacheKey").and_then(Value::as_str) == Some(expected_key) {
            continue;
        }
        return Some((manifest_file, manifest));
    }
    None
}

fn verify_paths(
    manifest: &Value,
    manifest_file: &Path,
    system: &str,
    nix_bin: &str,
    store: Option<&str>,
) -> Result<(), String> {
    let required = match manifest.get("requiredPaths") {
        Some(Value::Array(items)) if !items.is_empty() => items.clone(),
        _ => {
            return Err(format!(
                "malformed staged input manifest {}: requiredPaths must be a nonempty JSON list",
                path_display(manifest_file)
            ))
        }
    };
    for (field, label) in [
        ("sourcePath", "staged source"),
        ("checkOutputPath", "staged check output"),
        ("appProgramPath", "staged app program"),
    ] {
        let value = manifest.get(field).cloned().unwrap_or(Value::Null);
        match &value {
            Value::String(text) if !text.is_empty() => {}
            _ => {
                return Err(format!(
                    "malformed staged input manifest {}: {field} is missing",
                    path_display(manifest_file)
                ))
            }
        }
        verify_store_path_value(
            &value,
            &format!("{label} for system {system}"),
            nix_bin,
            store,
        )?;
        if !required.contains(&value) {
            return Err(format!(
                "malformed staged input manifest {}: requiredPaths does not list {field}",
                path_display(manifest_file)
            ));
        }
    }
    for value in &required {
        verify_store_path_value(
            value,
            &format!("staged path for system {system}"),
            nix_bin,
            store,
        )?;
    }
    Ok(())
}

pub struct StageOptions {
    pub root: String,
    pub system: String,
    pub cache_dir: Option<String>,
    pub area: String,
    pub check_name: String,
    pub app_name: String,
    pub offline: bool,
    pub nix_bin: String,
    pub store: Option<String>,
}

pub fn stage(options: &StageOptions) -> Result<Value, String> {
    let root_path = resolve(Path::new(&options.root));
    let (root_identity, home_base_identity) = read_lock_identities(&root_path)?;
    let key = cache_key(&options.system, &root_identity, &home_base_identity);
    let manifest_file = resolve_cache_dir(&root_path, options.cache_dir.as_deref())?
        .join(&key)
        .join("manifest.json");
    let flake_source = format!(
        "path:{}?dir=flakes/{}",
        path_display(&root_path),
        options.area
    );
    let offline_flag: Vec<String> = if options.offline {
        vec!["--offline".to_string()]
    } else {
        Vec::new()
    };
    let store = options.store.as_deref().filter(|value| !value.is_empty());
    let revision = source_revision(&root_path, &options.nix_bin, store, options.offline)?;
    let source_path = stage_source(
        &root_identity,
        options.offline,
        &options.nix_bin,
        &root_path,
        store,
    )?;
    let check_ref = format!(
        "{flake_source}#checks.{}.{}",
        options.system, options.check_name
    );
    let mut build_argv = vec![
        "build".to_string(),
        "--no-link".to_string(),
        "--no-write-lock-file".to_string(),
        "--print-out-paths".to_string(),
    ];
    build_argv.extend(offline_flag.clone());
    build_argv.push(check_ref);
    let check_output_path = last_line(&run_nix(
        &build_argv,
        &options.nix_bin,
        Some(&root_path),
        store,
    )?)?;
    verify_store_path(
        &check_output_path,
        &format!("check output for system {}", options.system),
        &options.nix_bin,
        store,
    )?;
    let app_ref = format!(
        "{flake_source}#apps.{}.{}.program",
        options.system, options.app_name
    );
    let mut eval_argv = vec![
        "eval".to_string(),
        "--raw".to_string(),
        "--no-write-lock-file".to_string(),
    ];
    eval_argv.extend(offline_flag.clone());
    eval_argv.push(app_ref);
    let app_program_path = last_line(&run_nix(
        &eval_argv,
        &options.nix_bin,
        Some(&root_path),
        store,
    )?)?;
    let app_expression = format!(
        "let flake = builtins.getFlake {}; in (builtins.getAttr {} (builtins.getAttr {} flake.apps)).program",
        nix_string(&flake_source),
        nix_string(&options.app_name),
        nix_string(&options.system),
    );
    let mut app_build_argv = vec![
        "build".to_string(),
        "--no-link".to_string(),
        "--no-write-lock-file".to_string(),
        "--print-out-paths".to_string(),
        "--impure".to_string(),
    ];
    app_build_argv.extend(offline_flag);
    app_build_argv.push("--expr".to_string());
    app_build_argv.push(app_expression);
    let built_app = last_line(&run_nix(
        &app_build_argv,
        &options.nix_bin,
        Some(&root_path),
        store,
    )?)?;
    if built_app != app_program_path {
        return Err(format!(
            "built app program {built_app} does not match the app attribute program {app_program_path}"
        ));
    }
    verify_store_path(
        &app_program_path,
        &format!("app program for system {}", options.system),
        &options.nix_bin,
        store,
    )?;
    let manifest = json!({
        "schemaVersion": SCHEMA_VERSION,
        "system": options.system,
        "area": options.area,
        "check": options.check_name,
        "app": options.app_name,
        "cacheKey": key,
        "sourceRevision": revision,
        "rootLock": "flake.lock",
        "rootIdentity": root_identity,
        "homeBaseLock": "flakes/home-base/flake.lock",
        "homeBaseIdentity": home_base_identity,
        "sourcePath": source_path,
        "checkOutputPath": check_output_path,
        "appProgramPath": app_program_path,
        "requiredPaths": [source_path, check_output_path, app_program_path],
        "timestamp": utc_timestamp(),
    });
    write_manifest(&manifest, &manifest_file)?;
    Ok(manifest)
}

fn nix_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_string())
}

pub fn check(options: &StageOptions) -> Result<Value, String> {
    let root_path = resolve(Path::new(&options.root));
    let (root_identity, home_base_identity) = read_lock_identities(&root_path)?;
    let key = cache_key(&options.system, &root_identity, &home_base_identity);
    let base = resolve_cache_dir(&root_path, options.cache_dir.as_deref())?;
    let manifest_file = base.join(&key).join("manifest.json");
    let current_identity = describe_identity(&root_identity);
    let address = format!(
        "nix-config nixtest-stage-inputs stage --root {} --system {}",
        path_display(&root_path),
        options.system
    );
    if !manifest_file.is_file() {
        if let Some((stale_file, manifest)) = find_stale_manifest(&base, &options.system, &key) {
            let identity = manifest
                .get("rootIdentity")
                .filter(|value| py_truthy(value))
                .or_else(|| manifest.get("homeBaseIdentity"))
                .cloned()
                .unwrap_or(Value::Null);
            return Err(format!(
                "stale staged input for system {}: {} records lock identity {}; current lock identity is {current_identity}; re-run {address}",
                options.system,
                path_display(&stale_file),
                describe_identity(&identity),
            ));
        }
        return Err(format!(
            "missing staged input for system {} (lock identity {current_identity}); no manifest at {}; run {address}",
            options.system,
            path_display(&manifest_file)
        ));
    }
    let manifest = read_manifest(&manifest_file)?;
    if manifest.get("system").and_then(Value::as_str) != Some(options.system.as_str()) {
        return Err(format!(
            "stale staged input for system {}: {} records system {}; re-run {address}",
            options.system,
            path_display(&manifest_file),
            py_repr(manifest.get("system").unwrap_or(&Value::Null))
        ));
    }
    if manifest.get("cacheKey").and_then(Value::as_str) != Some(key.as_str()) {
        return Err(format!(
            "stale staged input for system {}: {} records cache key {}, expected {}; re-run {address}",
            options.system,
            path_display(&manifest_file),
            py_repr(manifest.get("cacheKey").unwrap_or(&Value::Null)),
            py_repr_str(&key)
        ));
    }
    let recorded_names: HashMap<&str, Value> = [
        ("area", manifest.get("area").cloned().unwrap_or(Value::Null)),
        (
            "check",
            manifest.get("check").cloned().unwrap_or(Value::Null),
        ),
        ("app", manifest.get("app").cloned().unwrap_or(Value::Null)),
    ]
    .into_iter()
    .collect();
    let expected_names: HashMap<&str, &str> = [
        ("area", options.area.as_str()),
        ("check", options.check_name.as_str()),
        ("app", options.app_name.as_str()),
    ]
    .into_iter()
    .collect();
    for field in ["area", "check", "app"] {
        if recorded_names[field] != json!(expected_names[field]) {
            return Err(format!(
                "stale staged input for system {}: {} records {field} {}, expected {}; re-run {address}",
                options.system,
                path_display(&manifest_file),
                py_repr(&recorded_names[field]),
                py_repr_str(expected_names[field])
            ));
        }
    }
    let recorded_root = manifest.get("rootIdentity").cloned().unwrap_or(Value::Null);
    let recorded_home_base = manifest
        .get("homeBaseIdentity")
        .cloned()
        .unwrap_or(Value::Null);
    if !recorded_root.is_object() || !recorded_home_base.is_object() {
        return Err(format!(
            "malformed staged input manifest {}: lock identities are missing",
            path_display(&manifest_file)
        ));
    }
    if recorded_root != root_identity || recorded_home_base != home_base_identity {
        return Err(format!(
            "stale staged input for system {}: {} records lock identity {}; current lock identity is {current_identity}; re-run {address}",
            options.system,
            path_display(&manifest_file),
            describe_identity(&recorded_root)
        ));
    }
    let store = options.store.as_deref().filter(|value| !value.is_empty());
    let revision = source_revision(&root_path, &options.nix_bin, store, options.offline)?;
    if manifest.get("sourceRevision").and_then(Value::as_str) != Some(revision.as_str()) {
        return Err(format!(
            "stale staged input for system {}: {} records source revision {}; current revision is {}; re-run {address}",
            options.system,
            path_display(&manifest_file),
            py_repr(manifest.get("sourceRevision").unwrap_or(&Value::Null)),
            py_repr_str(&revision)
        ));
    }
    verify_paths(
        &manifest,
        &manifest_file,
        &options.system,
        &options.nix_bin,
        store,
    )?;
    Ok(manifest)
}

pub fn main(argv: &[String]) -> i32 {
    let mut reader = ArgReader::new(argv);
    let command = match reader.next() {
        Some(Arg::Positional(value)) => value,
        _ => {
            eprintln!("usage: nixtest-stage-inputs <stage|check> [options]");
            return 2;
        }
    };
    if command != "stage" && command != "check" {
        eprintln!("nixtest-stage-inputs: unknown command '{command}'");
        return 2;
    }
    let mut options = StageOptions {
        root: String::new(),
        system: String::new(),
        cache_dir: None,
        area: DEFAULT_AREA.to_string(),
        check_name: DEFAULT_CHECK.to_string(),
        app_name: DEFAULT_APP.to_string(),
        offline: false,
        nix_bin: std::env::var("NIXTEST_NIX_BIN")
            .ok()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "nix".to_string()),
        store: None,
    };
    while let Some(arg) = reader.next() {
        match arg {
            Arg::Flag(flag) => match flag.as_str() {
                "--root" => options.root = reader.value("--root").unwrap_or_default(),
                "--system" => options.system = reader.value("--system").unwrap_or_default(),
                "--cache-dir" => options.cache_dir = reader.value("--cache-dir").ok(),
                "--area" => options.area = reader.value("--area").unwrap_or_default(),
                "--check" => options.check_name = reader.value("--check").unwrap_or_default(),
                "--app" => options.app_name = reader.value("--app").unwrap_or_default(),
                "--offline" => options.offline = true,
                "--nix-bin" => {
                    options.nix_bin = reader.value("--nix-bin").unwrap_or_default();
                }
                "--store" => options.store = reader.value("--store").ok(),
                other => {
                    eprintln!("nixtest-stage-inputs: unknown option {other}");
                    return 2;
                }
            },
            Arg::Positional(value) => {
                eprintln!("nixtest-stage-inputs: unexpected argument '{value}'");
                return 2;
            }
        }
    }
    let result = if command == "stage" {
        stage(&options).map(|manifest| {
            println!(
                "staged nixtest inputs for {} at {}",
                options.system,
                manifest["cacheKey"].as_str().unwrap_or("")
            )
        })
    } else {
        check(&options).map(|manifest| {
            println!(
                "staged nixtest inputs verified for {} ({})",
                options.system,
                manifest["cacheKey"].as_str().unwrap_or("")
            )
        })
    };
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("nixtest-stage-inputs: {error}");
            1
        }
    }
}
