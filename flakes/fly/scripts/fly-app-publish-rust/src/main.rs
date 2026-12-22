use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::blocking::Client;
use ring::digest::{digest, SHA256};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

const USAGE: &str = "fly-app-publish: usage: fly-app-publish --spec <secret-free-spec>";
const ACCEPT: &str = "application/vnd.oci.image.index.v1+json, application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.docker.distribution.manifest.v2+json";

fn redact(text: &str, token: &str) -> String {
    let mut out = text.to_owned();
    for secret in [
        token.to_owned(),
        STANDARD.encode(token),
        STANDARD.encode(format!("x:{token}")),
    ] {
        if !secret.is_empty() {
            out = out.replace(&secret, "[REDACTED]");
        }
    }
    out
}
fn fail<T>(message: impl Into<String>) -> Result<T, String> {
    Err(message.into())
}
fn state_dir() -> Result<PathBuf, String> {
    if let Some(path) = env::var_os("FLY_APP_STATE_DIR").filter(|s| !s.is_empty()) {
        return Ok(path.into());
    }
    if let Some(path) = env::var_os("XDG_STATE_HOME").filter(|s| !s.is_empty()) {
        return Ok(PathBuf::from(path).join("fly-app"));
    }
    env::var_os("HOME")
        .map(|p| PathBuf::from(p).join(".local/state/fly-app"))
        .ok_or_else(|| {
            "cannot determine the publication state directory; set FLY_APP_STATE_DIR".into()
        })
}
struct Lock(fs::File);
impl Lock {
    fn app(dir: &Path, app: &str) -> Result<Self, String> {
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(dir)
            .map_err(|e| {
                format!(
                    "could not open the publication lock '{}': {e}",
                    dir.display()
                )
            })?;
        let path = dir.join(format!("{app}.lock"));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&path)
            .map_err(|e| {
                format!(
                    "could not open the publication lock '{}': {e}",
                    path.display()
                )
            })?;
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
            return fail(format!(
                "could not acquire the publication lock '{}': {}",
                path.display(),
                io::Error::last_os_error()
            ));
        }
        let _ = file.set_len(0);
        Ok(Self(file))
    }
}
impl Drop for Lock {
    fn drop(&mut self) {
        unsafe {
            libc::flock(self.0.as_raw_fd(), libc::LOCK_UN);
        }
    }
}
fn load_state(dir: &Path, app: &str) -> Result<Map<String, Value>, String> {
    let path = dir.join(format!("{app}.json"));
    let doc: Value = match fs::read(&path) {
        Ok(b) => match serde_json::from_slice(&b) {
            Ok(v) => v,
            Err(_) => {
                eprintln!(
                    "fly-app-publish: ignoring malformed publication state {}",
                    path.display()
                );
                return Ok(Map::new());
            }
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => {
            return fail(format!(
                "could not read publication state '{}': {e}",
                path.display()
            ))
        }
    };
    if doc.get("version") != Some(&json!(1))
        || doc.get("app").and_then(Value::as_str) != Some(app)
        || !doc.get("images").is_some_and(Value::is_object)
    {
        eprintln!(
            "fly-app-publish: ignoring incompatible publication state {}",
            path.display()
        );
        return Ok(Map::new());
    }
    Ok(doc["images"]
        .as_object()
        .unwrap()
        .iter()
        .filter_map(|(id, r)| {
            let valid = r.get("identity").and_then(Value::as_str) == Some(id)
                && r.get("reference").is_some_and(Value::is_string)
                && r.get("digest")
                    .and_then(Value::as_str)
                    .is_some_and(valid_digest);
            valid.then(|| (id.clone(), r.clone()))
        })
        .collect())
}
fn valid_digest(s: &str) -> bool {
    s.len() == 71
        && s.starts_with("sha256:")
        && s[7..]
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn save_state(dir: &Path, app: &str, records: &Map<String, Value>) -> Result<(), String> {
    let path = dir.join(format!("{app}.json"));
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = dir.join(format!(".{app}.{}.{nonce}.tmp", std::process::id()));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)
        .map_err(|e| {
            format!(
                "could not persist publication state '{}': {e}",
                path.display()
            )
        })?;
    let result = (|| -> io::Result<()> {
        serde_json::to_writer_pretty(&mut f, &json!({"version":1,"app":app,"images":records}))?;
        f.write_all(b"\n")?;
        f.sync_all()?;
        fs::rename(&temp, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(|e| {
        format!(
            "could not persist publication state '{}': {e}",
            path.display()
        )
    })
}
fn inspect(
    client: &Client,
    app: &str,
    tag: &str,
    token: &str,
    host: &str,
    scheme: &str,
) -> Result<Option<String>, String> {
    let url = format!("{scheme}://{host}/v2/{app}/manifests/{tag}");
    let response = client
        .get(url)
        .header(
            "Authorization",
            format!("Basic {}", STANDARD.encode(format!("x:{token}"))),
        )
        .header("Accept", ACCEPT)
        .send()
        .map_err(|e| format!("could not reach the Fly registry while inspecting '{tag}': {e}"))?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if response.status() == reqwest::StatusCode::UNAUTHORIZED
        || response.status() == reqwest::StatusCode::FORBIDDEN
    {
        return fail(format!(
            "Fly registry authentication failed while inspecting '{tag}'; check FLY_API_TOKEN"
        ));
    }
    if response.status() != reqwest::StatusCode::OK {
        return fail(format!("Fly registry inspection of '{tag}' failed with HTTP {}; the image is not known to be absent", response.status()));
    }
    let header = response
        .headers()
        .get("Docker-Content-Digest")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let body = response
        .bytes()
        .map_err(|e| format!("could not read Fly registry manifest: {e}"))?;
    let digest = format!("sha256:{}", hex_sha256(&body));
    if let Some(header) = header {
        if !valid_digest(&header) || header != digest {
            return fail(format!(
                "Fly registry digest header for '{tag}' does not match the manifest content"
            ));
        }
    }
    Ok(Some(digest))
}
fn hex_sha256(bytes: &[u8]) -> String {
    digest(&SHA256, bytes)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
fn publish(
    archive: &str,
    reference: &str,
    token: &str,
    docker_config: &Path,
) -> Result<(), String> {
    if !Path::new(archive).is_file() {
        return fail(format!("image derivation '{archive}' is not realized as an OCI archive; build the app specification before deploying"));
    }
    let backend = option_env!("FLY_PUBLISH_TRANSPORT").unwrap_or("nix2container");
    let (program, args): (String, Vec<String>) = match backend {
        "nix2container" => {
            let p = option_env!("FLY_NIX2CONTAINER")
                .unwrap_or("/nonexistent/nix2container")
                .to_owned();
            (
                p,
                vec![
                    "push".into(),
                    "--ref".into(),
                    reference.into(),
                    archive.into(),
                ],
            )
        }
        "skopeo" => {
            let p = option_env!("FLY_SKOPEO")
                .unwrap_or("/nonexistent/skopeo")
                .to_owned();
            let policy = option_env!("FLY_SKOPEO_POLICY")
                .unwrap_or("/nonexistent/policy")
                .to_owned();
            if !Path::new(&policy).is_file() {
                return fail("the skopeo trust policy is unavailable");
            }
            let auth = docker_config.join("config.json");
            if !auth.is_file() {
                return fail("the private registry credentials are unavailable");
            }
            let mut a = vec![
                "--policy".into(),
                policy,
                "--override-os".into(),
                "linux".into(),
                "--override-arch".into(),
                "arm64".into(),
                "copy".into(),
            ];
            if option_env!("FLY_REGISTRY_SCHEME") == Some("http") {
                a.push("--dest-tls-verify=false".into());
            }
            a.extend([
                "--authfile".into(),
                auth.to_string_lossy().into_owned(),
                format!("oci-archive:{archive}"),
                format!("docker://{reference}"),
            ]);
            (p, a)
        }
        _ => return fail(format!("unknown image publication transport '{backend}'")),
    };
    if !Path::new(&program).is_file() {
        return fail(if backend == "skopeo" {
            "the pinned skopeo publisher is unavailable"
        } else {
            "the pinned nix-snapshotter publisher is unavailable"
        });
    }
    let mut cmd = Command::new(program);
    cmd.args(args)
        .env_remove("FLY_API_TOKEN")
        .env("DOCKER_CONFIG", docker_config);
    let out = cmd
        .output()
        .map_err(|_| "could not run image publisher".to_string())?;
    let diagnostics = redact(
        &format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
        token,
    )
    .trim()
    .to_owned();
    if !out.status.success() {
        return fail(format!(
            "image publication failed for '{reference}'{}",
            if diagnostics.is_empty() {
                String::new()
            } else {
                format!(": {diagnostics}")
            }
        ));
    }
    if !diagnostics.is_empty() {
        eprintln!("{diagnostics}");
    }
    Ok(())
}
fn app_name(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 63
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && (b[b.len() - 1].is_ascii_lowercase() || b[b.len() - 1].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}
fn source(value: &Value, where_: &str) -> Result<Value, String> {
    let image = value
        .get("image")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{where_} must declare exactly one image source"))?;
    let existing = image.get("existingImage");
    let deriv = image.get("derivation");
    if existing.is_some() == deriv.is_some() {
        return fail(format!(
            "{where_} must declare exactly one of existingImage or derivation"
        ));
    }
    if let Some(v) = existing {
        let s = v
            .as_str()
            .filter(|s| !s.is_empty() && !s.chars().any(char::is_whitespace))
            .ok_or_else(|| format!("{where_} has an invalid existing image reference"))?;
        return Ok(json!({"kind":"existingImage","source":s}));
    }
    let s = deriv
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{where_} has an invalid derivation image source"))?;
    let rest = s.strip_prefix("/nix/store/").ok_or_else(|| {
        format!("{where_} must use a realized /nix/store image derivation, got '{s}'")
    })?;
    let id = rest
        .get(..32)
        .filter(|id| {
            id.bytes()
                .all(|c| b"0123456789abcdfghijklmnpqrsvwxyz".contains(&c))
        })
        .ok_or_else(|| {
            format!("{where_} must use a realized /nix/store image derivation, got '{s}'")
        })?;
    if !rest[32..].starts_with('-') || rest[32..].contains('/') {
        return fail(format!(
            "{where_} must use a realized /nix/store image derivation, got '{s}'"
        ));
    }
    Ok(json!({"kind":"derivation","source":s,"identity":id,"tag":format!("nix-{id}")}))
}
struct RuntimeDir(PathBuf);
impl RuntimeDir {
    fn create() -> Result<Self, String> {
        let base = env::var_os("TMPDIR").unwrap_or_else(|| "/tmp".into());
        for attempt in 0..100 {
            let path = PathBuf::from(&base)
                .join(format!("fly-app-publish.{}.{attempt}", std::process::id()));
            match fs::DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(_) => return fail("could not create private registry credentials"),
            }
        }
        fail("could not create private registry credentials")
    }
}
impl Drop for RuntimeDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn credentials(dir: &Path, host: &str, token: &str) -> Result<(), String> {
    let docker = dir.join("docker");
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&docker)
        .map_err(|_| "could not create private registry credentials")?;
    let path = docker.join("config.json");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .map_err(|_| "could not create private registry credentials")?;
    serde_json::to_writer(
        &mut file,
        &json!({"auths":{host:{"auth":STANDARD.encode(format!("x:{token}"))}}}),
    )
    .map_err(|_| "could not create private registry credentials")?;
    Ok(())
}
fn run(spec_path: &Path, token: &str) -> Result<Value, String> {
    let spec: Value = serde_json::from_slice(
        &fs::read(spec_path).map_err(|e| format!("could not read the app specification: {e}"))?,
    )
    .map_err(|e| format!("could not read the app specification: {e}"))?;
    let obj = spec
        .as_object()
        .ok_or("the app specification must be a JSON object")?;
    let app = obj
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| app_name(s))
        .ok_or("the app specification must declare a valid Fly app name")?;
    let machines = obj.get("machines").cloned().unwrap_or(json!({}));
    let machines = machines
        .as_object()
        .ok_or("the app specification machines must be a JSON object")?;
    let mut entries = BTreeMap::<(String, String), Value>::new();
    let mut machine_images = Map::new();
    for (mn, m) in machines {
        let m = m
            .as_object()
            .ok_or_else(|| format!("machine '{mn}' must be a JSON object"))?;
        let containers = m.get("containers").cloned().unwrap_or(json!({}));
        let containers = containers
            .as_object()
            .ok_or_else(|| format!("machine '{mn}' containers must be a JSON object"))?;
        if m.contains_key("image") && !containers.is_empty() {
            return fail(format!(
                "machine '{mn}' cannot mix Machine and container image declarations"
            ));
        }
        let mut mi = json!({"containers":{}});
        if m.contains_key("image") {
            let e = source(&Value::Object(m.clone()), &format!("machine '{mn}'"))?;
            entries.insert(
                (
                    e["kind"].as_str().unwrap().into(),
                    e["source"].as_str().unwrap().into(),
                ),
                e.clone(),
            );
            mi["image"] = e;
        }
        for (cn, c) in containers {
            let e = source(c, &format!("container '{cn}' of machine '{mn}'"))?;
            entries.insert(
                (
                    e["kind"].as_str().unwrap().into(),
                    e["source"].as_str().unwrap().into(),
                ),
                e.clone(),
            );
            mi["containers"][cn] = e;
        }
        if !mi.get("image").is_some() && containers.is_empty() {
            return fail(format!("machine '{mn}' must declare at least one image"));
        }
        if let Some(dc) = m.get("deployContainer") {
            let d = dc
                .as_str()
                .filter(|d| mi["containers"].get(*d).is_some())
                .ok_or_else(|| format!("machine '{mn}' selects an unknown deployContainer"))?;
            mi["deployContainer"] = json!(d);
        }
        machine_images.insert(mn.clone(), mi);
    }
    let host = option_env!("FLY_REGISTRY_HOST")
        .unwrap_or("registry.fly.io")
        .to_owned();
    let scheme = option_env!("FLY_REGISTRY_SCHEME")
        .unwrap_or("https")
        .to_owned();
    let client = Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("could not initialize Fly registry HTTP client: {e}"))?;
    let runtime = if env::var_os("DOCKER_CONFIG")
        .filter(|p| !p.is_empty())
        .is_none()
    {
        Some(RuntimeDir::create()?)
    } else {
        None
    };
    let docker_config = if let Some(runtime) = &runtime {
        credentials(&runtime.0, &host, token)?;
        runtime.0.join("docker")
    } else {
        PathBuf::from(env::var_os("DOCKER_CONFIG").unwrap())
    };
    let has_deriv = entries.values().any(|e| e["kind"] == "derivation");
    let dir = if has_deriv { Some(state_dir()?) } else { None };
    let _lock = if let Some(d) = &dir {
        Some(Lock::app(d, app)?)
    } else {
        None
    };
    let mut records = if let Some(d) = &dir {
        load_state(d, app)?
    } else {
        Map::new()
    };
    let mut changed = false;
    let mut images = Vec::new();
    for ((kind, _), e) in &entries {
        if kind == "existingImage" {
            images.push(json!({"kind":"existingImage","source":e["source"],"reference":e["source"],"digest":null,"published":false}));
            continue;
        }
        let tag = e["tag"].as_str().unwrap();
        let reference = format!("{host}/{app}:{tag}");
        let id = e["identity"].as_str().unwrap();
        let mut digest = inspect(&client, app, tag, token, &host, &scheme)?;
        let recorded = records.get(id).filter(|r| r["reference"] == reference);
        let published = if let Some(r) = recorded {
            if digest.is_none() {
                return fail(format!("previously published image '{reference}' is missing from the Fly registry; refusing to republish"));
            }
            if digest.as_deref() != r["digest"].as_str() {
                return fail(format!("Fly registry digest for previously published image '{reference}' does not match the recorded publication digest; refusing to republish"));
            }
            eprintln!("fly-app-publish: image {reference} is unchanged and still available; not republishing");
            false
        } else {
            let did_publish = if digest.is_none() {
                eprintln!("fly-app-publish: publishing {reference}");
                publish(
                    e["source"].as_str().unwrap(),
                    &reference,
                    token,
                    &docker_config,
                )?;
                digest = inspect(&client, app, tag, token, &host, &scheme)?;
                if digest.is_none() {
                    return fail(format!(
                        "publication of '{reference}' was not confirmed by the Fly registry"
                    ));
                }
                true
            } else {
                eprintln!(
                    "fly-app-publish: adopting existing image {reference} without republishing"
                );
                false
            };
            records.insert(
                id.into(),
                json!({"identity":id,"reference":reference,"digest":digest}),
            );
            changed = true;
            did_publish
        };
        images.push(json!({"kind":"derivation","source":e["source"],"reference":reference,"digest":digest,"published":published}));
    }
    if changed {
        save_state(dir.as_ref().unwrap(), app, &records)?;
    }
    let lookup: BTreeMap<_, _> = images
        .iter()
        .map(|i| {
            (
                (
                    i["kind"].as_str().unwrap().to_owned(),
                    i["source"].as_str().unwrap().to_owned(),
                ),
                i.clone(),
            )
        })
        .collect();
    let mut resolved = Map::new();
    for (mn, m) in machine_images {
        let mut out = json!({"containers":{}});
        if let Some(e) = m.get("image") {
            out["image"] = lookup[&(
                e["kind"].as_str().unwrap().into(),
                e["source"].as_str().unwrap().into(),
            )]
                .clone();
        }
        for (cn, e) in m["containers"].as_object().unwrap() {
            out["containers"][cn] = lookup[&(
                e["kind"].as_str().unwrap().into(),
                e["source"].as_str().unwrap().into(),
            )]
                .clone();
        }
        if let Some(dc) = m.get("deployContainer") {
            out["deployImage"] = out["containers"][dc.as_str().unwrap()].clone();
        }
        resolved.insert(mn, out);
    }
    Ok(json!({"app":app,"registry":host,"images":images,"machines":resolved}))
}
fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() != 2 || args[0] != "--spec" || args[1].is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let token = env::var("FLY_API_TOKEN").unwrap_or_default();
    if token.is_empty() {
        eprintln!("fly-app-publish: FLY_API_TOKEN is required");
        return ExitCode::FAILURE;
    }
    if token.contains(['\n', '\r']) {
        eprintln!("fly-app-publish: FLY_API_TOKEN must not contain line breaks");
        return ExitCode::FAILURE;
    }
    match run(Path::new(&args[1]), &token) {
        Ok(value) => {
            if serde_json::to_writer_pretty(io::stdout(), &value).is_ok() {
                println!();
                ExitCode::SUCCESS
            } else {
                eprintln!("fly-app-publish: could not write resolved image payload");
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("fly-app-publish: {}", redact(&e, &token));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt;
    use std::thread;

    #[test]
    fn token_redaction_and_validation_are_strict() {
        let token = "sensitive-token";
        let text = format!(
            "{token} {} {}",
            STANDARD.encode(token),
            STANDARD.encode(format!("x:{token}"))
        );
        assert_eq!(redact(&text, token), "[REDACTED] [REDACTED] [REDACTED]");
        assert!(app_name("alpha-2"));
        assert!(app_name("7app"));
        assert!(!app_name("-alpha"));
        assert!(!app_name("Alpha"));
    }

    #[test]
    fn publication_state_round_trips_and_lock_is_per_app() {
        let root = env::temp_dir().join(format!("fly-publish-test-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let _lock = Lock::app(&root, "example").unwrap();
        let record = json!({"identity":"0123456789abcdfghijklmnpqrsvwxyz","reference":"registry.fly.io/example:nix-tag","digest":format!("sha256:{}", "a".repeat(64))});
        let records = Map::from_iter([(record["identity"].as_str().unwrap().to_owned(), record)]);
        save_state(&root, "example", &records).unwrap();
        assert_eq!(load_state(&root, "example").unwrap(), records);
        assert!(Lock::app(&root, "another").is_ok());
        assert_eq!(
            fs::metadata(root.join("example.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn image_sources_preserve_existing_references_and_derive_store_identity() {
        let existing = source(
            &json!({"image":{"existingImage":"registry.example/app:v1"}}),
            "machine",
        )
        .unwrap();
        assert_eq!(
            existing,
            json!({"kind":"existingImage","source":"registry.example/app:v1"})
        );
        let path = "/nix/store/0123456789abcdfghijklmnpqrsvwxyz-image";
        let derivation = source(&json!({"image":{"derivation":path}}), "machine").unwrap();
        assert_eq!(
            derivation,
            json!({"kind":"derivation","source":path,"identity":"0123456789abcdfghijklmnpqrsvwxyz","tag":"nix-0123456789abcdfghijklmnpqrsvwxyz"})
        );
        assert!(source(&json!({"image":{"derivation":"/tmp/image"}}), "machine").is_err());
    }

    #[test]
    fn state_write_failure_preserves_existing_state() {
        let root = env::temp_dir().join(format!("fly-publish-preserve-{}", std::process::id()));
        fs::create_dir_all(root.join("example.json")).unwrap();
        let sentinel = root.join("example.json/keep");
        fs::write(&sentinel, b"original").unwrap();
        let error = save_state(&root, "example", &Map::new()).unwrap_err();
        assert!(error.contains("could not persist publication state"));
        assert_eq!(fs::read(sentinel).unwrap(), b"original");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn existing_image_output_keeps_resolved_machine_compatibility() {
        let path = env::temp_dir().join(format!("fly-publish-spec-{}.json", std::process::id()));
        fs::write(&path, br#"{"name":"example","machines":{"web":{"containers":{"app":{"image":{"existingImage":"registry.example/app:v1"}}},"deployContainer":"app"}}}"#).unwrap();
        let output = run(&path, "unused-token").unwrap();
        assert_eq!(output["app"], "example");
        assert_eq!(
            output["images"][0],
            json!({"kind":"existingImage","source":"registry.example/app:v1","reference":"registry.example/app:v1","digest":null,"published":false})
        );
        assert_eq!(
            output["machines"]["web"]["deployImage"]["reference"],
            "registry.example/app:v1"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn manifest_digest_is_checked_against_content_and_header() {
        let body = br#"{"schemaVersion":2}"#;
        let digest_value = format!("sha256:{}", hex_sha256(body));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let digest_for_response = digest_value.clone();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 512];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                let count = stream.read(&mut chunk).unwrap();
                assert_ne!(count, 0, "request ended before headers");
                request.extend_from_slice(&chunk[..count]);
            }
            let request = String::from_utf8_lossy(&request);
            assert!(request.lines().any(|line| {
                line.to_ascii_lowercase().starts_with("authorization: ")
                    && line.ends_with("eDp0ZXN0LXRva2Vu")
            }));
            assert!(request.contains("/v2/example/manifests/nix-tag"));
            write!(stream, "HTTP/1.1 200 OK\r\nDocker-Content-Digest: {digest_for_response}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
            stream.write_all(body).unwrap();
        });
        let client = Client::builder()
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        assert_eq!(
            inspect(
                &client,
                "example",
                "nix-tag",
                "test-token",
                &address.to_string(),
                "http"
            )
            .unwrap(),
            Some(digest_value)
        );
        server.join().unwrap();
    }
}
