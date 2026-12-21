use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

fn err(message: impl AsRef<str>) -> ! {
    eprintln!("fly contract smoke: {}", message.as_ref());
    std::process::exit(1)
}
fn usage() -> ! {
    eprintln!("usage: FLY_API_TOKEN=<token> FLY_SMOKE_CONFIRM_APP=<app> fly-contract-smoke <app> <registry.fly.io/app:tag-or-@sha256:digest>");
    eprintln!("       FLY_API_TOKEN=<token> FLY_SMOKE_CONFIRM_APP=<app> fly-contract-smoke --spec <spec.json> --deploy <fly-app-deploy> [--failures] <app>");
    std::process::exit(2)
}
fn valid_app(app: &str) -> bool {
    !app.is_empty()
        && app.len() <= 63
        && app.as_bytes()[0].is_ascii_alphanumeric()
        && app
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
fn parse_timeout(raw: &str) -> Result<u64, &'static str> {
    raw.parse::<u64>()
        .ok()
        .filter(|n| (1..=3600).contains(n))
        .ok_or("FLY_SMOKE_BOOT_TIMEOUT_SECONDS must be an integer from 1 through 3600")
}
fn validate_confirmation(
    app: &str,
    confirmed: Option<&str>,
    token: Option<&str>,
) -> Result<(), &'static str> {
    if confirmed != Some(app) {
        return Err("set FLY_SMOKE_CONFIRM_APP to the exact existing disposable app name");
    }
    let token = token
        .filter(|value| !value.is_empty())
        .ok_or("FLY_API_TOKEN is required")?;
    if token.contains(['\r', '\n']) {
        return Err("FLY_API_TOKEN must not contain line breaks");
    }
    Ok(())
}
fn timeout() -> u64 {
    let raw = env::var("FLY_SMOKE_BOOT_TIMEOUT_SECONDS").unwrap_or_else(|_| "300".into());
    parse_timeout(&raw).unwrap_or_else(|message| err(message))
}
fn client() -> Client {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .unwrap_or_else(|_| err("could not initialize Fly API client"))
}
fn api_get(client: &Client, token: &str, url: &str) -> Result<Value, String> {
    let response = client
        .get(url)
        .bearer_auth(token)
        .send()
        .map_err(|_| "Fly API request failed".to_string())?;
    if !response.status().is_success() {
        return Err(format!("Fly API returned HTTP {}", response.status()));
    }
    response
        .json()
        .map_err(|_| "Fly API returned invalid JSON".into())
}
#[derive(Clone)]
struct Endpoints {
    api: String,
    registry: String,
}
impl Endpoints {
    fn production() -> Self {
        Self {
            api: "https://api.machines.dev".into(),
            registry: "https://registry.fly.io".into(),
        }
    }
}
fn machines(
    client: &Client,
    token: &str,
    app: &str,
    endpoints: &Endpoints,
) -> Result<Vec<Value>, String> {
    api_get(
        client,
        token,
        &format!("{}/v1/apps/{app}/machines", endpoints.api),
    )?
    .as_array()
    .cloned()
    .ok_or_else(|| "Fly returned an invalid Machines response".into())
}
fn registry(
    client: &Client,
    token: &str,
    app: &str,
    reference: &str,
    endpoints: &Endpoints,
) -> Result<u16, String> {
    let auth = STANDARD.encode(format!("x:{token}"));
    let response = client.get(format!("{}/v2/{app}/manifests/{reference}", endpoints.registry))
        .header("authorization", format!("Basic {auth}"))
        .header("accept", "application/vnd.oci.image.index.v1+json, application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.docker.distribution.manifest.v2+json")
        .send().map_err(|_| "Fly registry request failed".to_string())?;
    Ok(response.status().as_u16())
}
#[cfg(unix)]
fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}
#[cfg(not(unix))]
fn executable(path: &Path) -> bool {
    path.is_file()
}

struct TempCleanup(PathBuf);
impl Drop for TempCleanup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn private_dir(path: &Path) -> Result<(), String> {
    fs::create_dir(path).map_err(|_| "could not create private temporary directory".to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .map_err(|_| "could not secure private temporary directory".to_string())?;
    }
    Ok(())
}

fn command(args: &[String], token: &str, state: Option<&Path>) -> Result<(), String> {
    let (program, rest) = args.split_first().ok_or("missing command")?;
    let mut cmd = Command::new(program);
    cmd.args(rest)
        .env("FLY_API_TOKEN", token)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(path) = state {
        cmd.env("FLY_APP_STATE_DIR", path);
    }
    let output = cmd
        .output()
        .map_err(|_| format!("could not execute {program}"))?;
    if output.status.success() {
        return Ok(());
    }
    let scrub = |bytes: &[u8]| redact(&String::from_utf8_lossy(bytes), token);
    Err(format!(
        "{}{}",
        scrub(&output.stdout),
        scrub(&output.stderr)
    ))
}
fn redact(text: &str, token: &str) -> String {
    text.replace(token, "[REDACTED]")
        .replace(&STANDARD.encode(token), "[REDACTED]")
        .replace(&STANDARD.encode(format!("x:{token}")), "[REDACTED]")
}
fn contains(want: &Value, have: &Value) -> bool {
    match (want, have) {
        (Value::Object(w), Value::Object(h)) => w
            .iter()
            .all(|(k, v)| h.get(k).is_some_and(|x| contains(v, x))),
        (Value::Array(w), Value::Array(h)) => w.iter().all(|v| h.iter().any(|x| contains(v, x))),
        (Value::Number(w), Value::String(h)) => h == &format!("{w}s"),
        (Value::String(w), Value::Number(h)) => w == &format!("{h}s"),
        _ => want == have,
    }
}
fn source_reference(app: &str, source: &Value) -> Result<String, String> {
    if !source.is_object() || source.as_object().is_some_and(|o| o.len() != 1) {
        return Err("image source must declare exactly one source".into());
    }
    if let Some(image) = source.get("existingImage").and_then(Value::as_str) {
        if image.is_empty() || image.chars().any(char::is_whitespace) {
            return Err("invalid existing image reference".into());
        }
        return Ok(image.into());
    }
    let path = source
        .get("derivation")
        .and_then(Value::as_str)
        .ok_or("invalid image source")?;
    let rest = path
        .strip_prefix("/nix/store/")
        .ok_or("invalid derivation store path")?;
    let (hash, _) = rest
        .split_once('-')
        .ok_or("invalid derivation store path")?;
    if hash.len() != 32
        || !hash
            .bytes()
            .all(|c| b"0123456789abcdfghijklmnpqrsvwxyz".contains(&c))
    {
        return Err("invalid derivation store path".into());
    }
    Ok(format!("registry.fly.io/{app}:nix-{hash}"))
}
fn validate_spec(spec: &Value, app: &str) -> Result<Vec<String>, String> {
    if !spec.is_object() {
        return Err("the spec must be a JSON object".into());
    }
    let name = spec["name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("the spec must declare a Fly app name")?;
    if name != app {
        return Err(format!("the spec targets app '{name}' instead of '{app}'"));
    }
    let settings = spec
        .get("settings")
        .filter(|v| !v.is_null())
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !settings.is_object() {
        return Err("the spec settings must be a JSON object".into());
    }
    if settings.get("app").is_some() {
        return Err("app setting 'app' must not override the declared Fly app identity".into());
    }
    if settings.get("build").is_some() {
        return Err("app setting 'build' is not supported".into());
    }
    let declared = spec["machines"]
        .as_object()
        .filter(|m| !m.is_empty())
        .ok_or("the spec must declare at least one Machine")?;
    let mut multi = false;
    let mut derived = false;
    let mut refs = BTreeSet::new();
    for (key, machine) in declared {
        if key.is_empty() || key.chars().any(char::is_whitespace) {
            return Err("Machine names must be non-empty and contain no whitespace".into());
        }
        if !machine.is_object() {
            return Err(format!("Machine '{key}' must be a JSON object"));
        }
        if machine.get("config").is_some_and(|x| !x.is_object()) {
            return Err(format!("Machine '{key}' config must be a JSON object"));
        }
        let containers = machine.get("containers").and_then(Value::as_object);
        if machine.get("containers").is_some_and(|x| !x.is_object()) {
            return Err(format!("Machine '{key}' containers must be a JSON object"));
        }
        if let Some(containers) = containers.filter(|c| !c.is_empty()) {
            multi |= containers.len() > 1;
            if machine.get("image").is_some() {
                return Err(format!(
                    "Machine '{key}' cannot mix Machine and container image declarations"
                ));
            }
            if containers.len() > 1 && machine.get("deployContainer").is_none() {
                return Err(format!(
                    "Machine '{key}' must select a deployContainer when it has multiple containers"
                ));
            }
            if machine
                .get("deployContainer")
                .and_then(Value::as_str)
                .is_some_and(|n| !containers.contains_key(n))
            {
                return Err(format!(
                    "Machine '{key}' selects an unknown deployContainer"
                ));
            }
            for container in containers.values() {
                let source = container.get("image").ok_or_else(|| {
                    format!(
                        "Machine '{key}' must declare exactly one image source for each container"
                    )
                })?;
                let reference = source_reference(app, source)?;
                if source.get("derivation").is_some() {
                    refs.insert(reference);
                }
                derived |= source.get("derivation").is_some();
            }
        } else {
            let source = machine
                .get("image")
                .ok_or_else(|| format!("Machine '{key}' must declare exactly one image source"))?;
            let reference = source_reference(app, source)?;
            if source.get("derivation").is_some() {
                refs.insert(reference);
            }
            derived |= source.get("derivation").is_some();
        }
    }
    if !multi {
        return Err("the spec must declare a multi-container Machine".into());
    }
    if !derived {
        return Err("the spec must declare a derivation image source for the hybrid image".into());
    }
    Ok(refs.into_iter().collect())
}
fn expected_config(app: &str, key: &str, machine: &Value) -> Result<Value, String> {
    let mut config = machine
        .get("config")
        .filter(|v| v.is_object())
        .cloned()
        .unwrap_or_else(|| json!({}));
    let map = config.as_object_mut().unwrap();
    if machine
        .get("containers")
        .and_then(Value::as_object)
        .is_some_and(|c| !c.is_empty())
    {
        let containers = machine["containers"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(name, c)| {
                let mut value = c
                    .get("config")
                    .filter(|v| v.is_object())
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let obj = value.as_object_mut().unwrap();
                obj.insert("name".into(), json!(name));
                obj.insert("image".into(), json!(source_reference(app, &c["image"])?));
                Ok(value)
            })
            .collect::<Result<Vec<_>, String>>()?;
        map.remove("image");
        map.insert("containers".into(), json!(containers));
    } else {
        map.remove("containers");
        map.insert(
            "image".into(),
            json!(source_reference(app, &machine["image"])?),
        );
    }
    let mut metadata = map
        .get("metadata")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    metadata.insert("fly_app_module_key".into(), json!(key));
    map.insert("metadata".into(), Value::Object(metadata));
    Ok(config)
}
fn verify_machines(spec: &Value, live: &[Value], app: &str) -> Result<Vec<String>, String> {
    let declared = spec["machines"].as_object().unwrap();
    let managed: Vec<_> = live
        .iter()
        .filter(|m| {
            m.pointer("/config/metadata/fly_app_module_key").is_some()
                || m.pointer("/config/metadata/fly_process_group").is_some()
        })
        .collect();
    if managed.len() != declared.len() {
        return Err(format!(
            "managed Machine count {} does not match the {} declared Machines",
            managed.len(),
            declared.len()
        ));
    }
    if managed
        .iter()
        .any(|m| m.pointer("/config/metadata/fly_app_module_key").is_none())
    {
        return Err(
            "managed Machine set contains a Fly Launch process group without a module identity"
                .into(),
        );
    }
    let mut ids = Vec::new();
    let mut keys = BTreeSet::new();
    for (key, machine) in declared {
        let matches: Vec<_> = managed
            .iter()
            .filter(|m| {
                m.pointer("/config/metadata/fly_app_module_key")
                    .and_then(Value::as_str)
                    == Some(key)
            })
            .collect();
        if matches.len() != 1 {
            return Err(format!(
                "declared Machine '{key}' has {} module-managed matches",
                matches.len()
            ));
        }
        let live = matches[0];
        let live_key = live
            .pointer("/config/metadata/fly_app_module_key")
            .and_then(Value::as_str)
            .ok_or("managed Machine is missing its module identity")?;
        if !keys.insert(live_key) {
            return Err("managed Machine identities are not unique".into());
        }
        if live["state"] != "started" {
            return Err(format!(
                "Machine '{key}' is not started (state: {})",
                live["state"].as_str().unwrap_or("unknown")
            ));
        }
        if let Some(containers) = machine
            .get("containers")
            .and_then(Value::as_object)
            .filter(|c| !c.is_empty())
        {
            let names: BTreeSet<_> = live
                .pointer("/config/containers")
                .and_then(Value::as_array)
                .ok_or("could not verify the Fly Machines against the declaration")?
                .iter()
                .filter_map(|c| c["name"].as_str())
                .collect();
            let wanted: BTreeSet<_> = containers.keys().map(String::as_str).collect();
            if names != wanted {
                return Err(format!(
                    "Machine '{key}' containers {} do not match the declaration {}",
                    names.into_iter().collect::<Vec<_>>().join(", "),
                    wanted.into_iter().collect::<Vec<_>>().join(", ")
                ));
            }
        }
        if !contains(&expected_config(app, key, machine)?, &live["config"]) {
            return Err(format!(
                "Machine '{key}' full config does not contain the declared configuration"
            ));
        }
        ids.push(
            live["id"]
                .as_str()
                .ok_or("Machine response is missing an id")?
                .to_string(),
        );
    }
    ids.sort();
    Ok(ids)
}
fn settings_check(spec: &Value, app: &str, token: &str) -> Result<(), String> {
    let output = Command::new("flyctl")
        .args(["config", "show", "--app", app])
        .env("FLY_API_TOKEN", token)
        .output()
        .map_err(|_| "could not execute flyctl config show".to_string())?;
    if !output.status.success() {
        let encoded = STANDARD.encode(token);
        let registry_auth = STANDARD.encode(format!("x:{token}"));
        return Err(String::from_utf8_lossy(&output.stderr)
            .replace(token, "[REDACTED]")
            .replace(&encoded, "[REDACTED]")
            .replace(&registry_auth, "[REDACTED]"));
    }
    let live: Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| "the Fly CLI returned an invalid app configuration")?;
    if spec
        .get("settings")
        .is_some_and(|s| s.as_object().is_some_and(|m| !m.is_empty()))
        && !contains(&spec["settings"], &live)
    {
        return Err("the live app configuration does not contain the declared settings".into());
    }
    Ok(())
}
#[allow(clippy::too_many_arguments)]
fn run_failure_checks(
    client: &Client,
    spec: &Value,
    deploy: &str,
    app: &str,
    token: &str,
    state: &Path,
    refs: &[String],
    endpoints: &Endpoints,
) -> Result<(), String> {
    let missing = "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz";
    let mut missing_spec = spec.clone();
    for machine in missing_spec["machines"]
        .as_object_mut()
        .unwrap()
        .values_mut()
    {
        if let Some(containers) = machine.get_mut("containers").and_then(Value::as_object_mut) {
            for container in containers.values_mut() {
                if container["image"].get("derivation").is_some() {
                    container["image"]["derivation"] =
                        json!(format!("/nix/store/{missing}-fly-smoke-missing-image"));
                }
            }
        } else if machine["image"].get("derivation").is_some() {
            machine["image"]["derivation"] =
                json!(format!("/nix/store/{missing}-fly-smoke-missing-image"));
        }
    }
    let missing_ref = format!("registry.fly.io/{app}:nix-{missing}");
    let status = registry(client, token, app, &format!("nix-{missing}"), endpoints)?;
    if status != 404 {
        return Err(format!("could not confirm the fabricated missing image is absent from the Fly registry (HTTP {status})"));
    }
    let missing_state = state.join("missing-state");
    private_dir(&missing_state)?;
    let missing_state_file = missing_state.join(format!("{app}.json"));
    let missing_state_data = json!({"version":1,"app":app,"images":{missing:{"identity":missing,"reference":missing_ref,"digest":format!("sha256:{}", "0".repeat(64))}}}).to_string();
    fs::write(&missing_state_file, &missing_state_data)
        .map_err(|_| "could not seed missing-image publication state")?;
    let missing_path = state.join("missing-spec.json");
    fs::write(&missing_path, serde_json::to_vec(&missing_spec).unwrap())
        .map_err(|_| "could not write missing-image specification")?;
    let failed = command(
        &[
            deploy.into(),
            "--spec".into(),
            missing_path.display().to_string(),
        ],
        token,
        Some(&missing_state),
    )
    .err()
    .ok_or("Fly failure scenario missing-image unexpectedly succeeded")?;
    if !failed.contains("missing from the Fly registry")
        || !failed.contains("refusing to republish")
    {
        return Err(format!(
            "Fly failure scenario missing-image did not report expected failure: {failed}"
        ));
    }
    if failed.contains("fly-app-publish: publishing") {
        return Err("Fly failure scenario missing-image republished an image".into());
    }
    println!("Fly failure missing-image: ok (nonzero, no image republished)");
    if fs::read_to_string(&missing_state_file)
        .map_err(|_| "could not reread missing-image state")?
        != missing_state_data
    {
        return Err("the missing-image failure changed the publication state".into());
    }
    if registry(client, token, app, &format!("nix-{missing}"), endpoints)? != 404 {
        return Err("the missing-image failure did not leave the fabricated image absent".into());
    }
    let mut reject_spec = spec.clone();
    let settings = reject_spec["settings"]
        .as_object_mut()
        .ok_or("spec settings must be an object for failure checks")?;
    settings.insert("kill_timeout".into(), json!("fly-smoke-invalid-duration"));
    settings.insert("http_service".into(), json!("fly-smoke-invalid-service"));
    settings.insert("services".into(), json!("fly-smoke-invalid-services"));
    let reject_path = state.join("rejection-spec.json");
    fs::write(&reject_path, serde_json::to_vec(&reject_spec).unwrap())
        .map_err(|_| "could not write Fly rejection specification")?;
    let state_file = state.join(format!("{app}.json"));
    let before = fs::read(&state_file)
        .map_err(|_| "the successful deployments did not record publication state")?;
    let failed = command(
        &[
            deploy.into(),
            "--spec".into(),
            reject_path.display().to_string(),
        ],
        token,
        Some(state),
    )
    .err()
    .ok_or("Fly failure scenario fly-rejection unexpectedly succeeded")?;
    if !failed.contains("Fly rejected deployment") || !failed.contains("not republishing") {
        return Err(format!(
            "Fly failure scenario fly-rejection did not report expected failure: {failed}"
        ));
    }
    if failed.contains("fly-app-publish: publishing") {
        return Err("Fly failure scenario fly-rejection republished an image".into());
    }
    if fs::read(&state_file).map_err(|_| "could not reread publication state")? != before {
        return Err("the Fly rejection changed the publication state".into());
    }
    for reference in refs {
        let suffix = reference.split_once(':').map(|x| x.1).unwrap_or(reference);
        if registry(client, token, app, suffix, endpoints)? != 200 {
            return Err("the requested image is not readable from the Fly registry; check the image reference and token".into());
        }
    }
    println!("Fly failure fly-rejection: ok (nonzero, no image republished)");
    let failed = command(
        &[
            deploy.into(),
            "--spec".into(),
            reject_path.display().to_string(),
        ],
        token,
        Some(state),
    )
    .err()
    .ok_or("the caller script reported success for a rejected Fly deployment")?;
    if !failed.contains("Fly rejected deployment")
        || !failed.contains("not republishing")
        || failed.contains("fly-app-publish: publishing")
    {
        return Err("the caller script did not observe the Fly rejection safely".into());
    }
    if fs::read(&state_file).map_err(|_| "could not reread publication state")? != before {
        return Err("the caller-script failure changed the publication state".into());
    }
    println!("Fly caller-script failure propagation: ok (nonzero)");
    println!("Fly live failure compatibility: ok (missing image and Fly rejection failed without republishing; caller script observed nonzero)");
    Ok(())
}

fn newly_booted(machine: &Value, before: &[Value], image: &str) -> bool {
    machine["state"] == "started"
        && machine.pointer("/config/image").and_then(Value::as_str) == Some(image)
        && !before
            .iter()
            .any(|old| old["id"] == machine["id"] && old["version"] == machine["version"])
}

fn image_reference(app: &str, image: &str) -> Result<String, String> {
    let prefix = format!("registry.fly.io/{app}");
    let suffix = image
        .strip_prefix(&prefix)
        .filter(|s| s.starts_with(':') || s.starts_with("@sha256:"));
    let suffix = suffix.ok_or(
        "image must be an app-scoped registry.fly.io reference with a tag or sha256 digest",
    )?;
    let valid_tag = suffix.strip_prefix(':').is_some_and(|tag| {
        !tag.is_empty()
            && tag.len() <= 128
            && tag.as_bytes()[0].is_ascii_alphanumeric()
            && tag
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
    });
    let digest = suffix
        .strip_prefix("@sha256:")
        .is_some_and(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
    if !valid_tag && !digest {
        return Err(
            "image must be an app-scoped registry.fly.io reference with a tag or sha256 digest"
                .into(),
        );
    }
    Ok(suffix.strip_prefix('@').unwrap_or(&suffix[1..]).to_string())
}

fn main_result() -> Result<(), String> {
    main_result_with(env::args().skip(1).collect(), &Endpoints::production())
}
fn main_result_with(args: Vec<String>, endpoints: &Endpoints) -> Result<(), String> {
    let (deploy_mode, failures, app, image, spec_path, deploy) =
        if args.first().is_some_and(|s| s == "--spec") {
            if ![5, 6].contains(&args.len())
                || args.get(2).map(String::as_str) != Some("--deploy")
                || (args.len() == 6 && args[4] != "--failures")
            {
                usage();
            }
            (
                true,
                args.len() == 6,
                args.last().unwrap().clone(),
                String::new(),
                Some(args[1].clone()),
                Some(args[3].clone()),
            )
        } else {
            if args.len() != 2 {
                usage();
            }
            (false, false, args[0].clone(), args[1].clone(), None, None)
        };
    if !valid_app(&app) {
        return Err("app name must be 1-63 lowercase letters, digits, or hyphens and start with a letter or digit".into());
    }
    let confirmed = env::var("FLY_SMOKE_CONFIRM_APP").ok();
    let token = env::var("FLY_API_TOKEN").ok();
    validate_confirmation(&app, confirmed.as_deref(), token.as_deref()).map_err(str::to_string)?;
    let token = token.unwrap();
    let seconds = timeout();
    let client = client();
    let app_data = api_get(&client, &token, &format!("{}/v1/apps/{app}", endpoints.api))?;
    if app_data["name"] != app {
        return Err("Fly did not confirm the requested existing app".into());
    }
    println!("Fly app exists: ok");
    if !deploy_mode {
        let reference = image_reference(&app, &image)?;
        if registry(&client, &token, &app, &reference, endpoints)? != 200 {
            return Err("the requested image is not readable from the Fly registry; check the image reference and token".into());
        }
        println!("Fly registry image: ok");
        let before = machines(&client, &token, &app, endpoints)?;
        let config =
            env::temp_dir().join(format!("fly-contract-{}-{}.toml", std::process::id(), app));
        fs::write(&config, format!("app = \"{app}\"\n"))
            .map_err(|_| "could not create temporary Fly config")?;
        let status = Command::new("flyctl")
            .args([
                "deploy",
                "--app",
                &app,
                "--config",
                config.to_str().unwrap(),
                "--image",
                &image,
                "--now",
                "--ha=false",
                "--yes",
            ])
            .env("FLY_API_TOKEN", &token)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|_| "could not execute flyctl deploy")?;
        let _ = fs::remove_file(config);
        if !status.success() {
            return Err(
                "Fly rejected the image deployment; command diagnostics were suppressed".into(),
            );
        }
        println!("Fly image deploy: accepted");
        let start = Instant::now();
        loop {
            let current = machines(&client, &token, &app, endpoints)?;
            if current.iter().any(|m| newly_booted(m, &before, &image)) {
                println!("Fly Machine boot: ok (newly created or updated Machine is running the requested image)");
                return Ok(());
            }
            if start.elapsed().as_secs() >= seconds {
                return Err(format!("no newly created or updated Machine using the requested image appeared within {seconds} seconds"));
            }
            thread::sleep(
                Duration::from_secs(5)
                    .min(Duration::from_secs(seconds).saturating_sub(start.elapsed())),
            );
        }
    }
    let spec_path = spec_path.unwrap();
    let deploy = deploy.unwrap();
    if !Path::new(&spec_path).is_file() {
        return Err(format!("spec is not readable: {spec_path}"));
    }
    if !executable(Path::new(&deploy)) {
        return Err(format!("deployment program is not executable: {deploy}"));
    }
    let spec: Value = serde_json::from_slice(
        &fs::read(&spec_path).map_err(|_| format!("spec is not readable: {spec_path}"))?,
    )
    .map_err(|_| "the spec is not valid JSON")?;
    let refs = validate_spec(&spec, &app)?;
    let state = env::temp_dir().join(format!("fly-contract-smoke-{}", std::process::id()));
    let _ = fs::remove_dir_all(&state);
    private_dir(&state)?;
    let _cleanup = TempCleanup(state.clone());
    let baseline = machines(&client, &token, &app, endpoints)?;
    let mut stable: Option<Vec<String>> = None;
    for run in 1..=2 {
        let result = command(
            &[deploy.clone(), "--spec".into(), spec_path.clone()],
            &token,
            Some(&state),
        );
        if let Err(error) = result {
            let _ = fs::remove_dir_all(&state);
            return Err(format!("Fly deployment {run}/2 failed: {error}"));
        }
        println!("Fly deployment {run}/2: accepted");
        let start = Instant::now();
        let found = loop {
            let live = machines(&client, &token, &app, endpoints)?;
            if let Ok(ids) = verify_machines(&spec, &live, &app) {
                break (live, ids);
            }
            if start.elapsed().as_secs() >= seconds {
                return Err(verify_machines(&spec, &live, &app)
                    .err()
                    .unwrap_or_else(|| {
                        "no started Machine set matching the declaration appeared before timeout"
                            .into()
                    }));
            }
            thread::sleep(
                Duration::from_secs(5)
                    .min(Duration::from_secs(seconds).saturating_sub(start.elapsed())),
            );
        };
        println!(
            "Fly Machine set {run}/2: ok ({} module-managed Machines match the declaration)",
            found.1.len()
        );
        if run == 1 {
            for r in &refs {
                let suffix = r.split_once(':').map(|x| x.1).unwrap_or(r);
                if registry(&client, &token, &app, suffix, endpoints)? != 200 {
                    return Err("the requested image is not readable from the Fly registry; check the image reference and token".into());
                }
            }
            println!(
                "Fly hybrid image publication: ok ({} derivation-backed references)",
                refs.len()
            );
            println!("Fly hybrid image boot: ok (the declared derivation-backed references run on the managed Machines)");
            stable = Some(found.1.clone());
        } else if stable.as_ref() != Some(&found.1) {
            return Err("the second deployment replaced the module-managed Machines".into());
        }
        let _ = baseline;
        settings_check(&spec, &app, &token)?;
        println!("Fly app settings {run}/2: ok");
    }
    if failures {
        run_failure_checks(
            &client, &spec, &deploy, &app, &token, &state, &refs, endpoints,
        )?;
    }
    let _ = fs::remove_dir_all(&state);
    println!("Fly live compatibility: ok (two deployments preserved the declared app and Machine configuration)");
    Ok(())
}
fn main() {
    if let Err(e) = main_result() {
        err(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    #[test]
    fn local_http_seam_exercises_app_machines_and_registry_requests() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0; 4096];
                let len = stream.read(&mut request).unwrap();
                let request = String::from_utf8_lossy(&request[..len]);
                let (status, body) = if request.starts_with("GET /v1/apps/demo/machines") {
                    ("200 OK", "[]")
                } else if request.starts_with("GET /v1/apps/demo ") {
                    ("200 OK", r#"{"name":"demo"}"#)
                } else if request.starts_with("GET /v2/demo/manifests/smoke") {
                    ("404 Not Found", "")
                } else {
                    panic!("unexpected request: {request}")
                };
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let endpoints = Endpoints {
            api: base.clone(),
            registry: base,
        };
        let client = Client::new();
        assert_eq!(
            api_get(
                &client,
                "test-token",
                &format!("{}/v1/apps/demo", endpoints.api)
            )
            .unwrap()["name"],
            "demo"
        );
        assert!(machines(&client, "test-token", "demo", &endpoints)
            .unwrap()
            .is_empty());
        assert_eq!(
            registry(&client, "test-token", "demo", "smoke", &endpoints).unwrap(),
            404
        );
        server.join().unwrap();
        assert_eq!(Endpoints::production().api, "https://api.machines.dev");
        assert_eq!(Endpoints::production().registry, "https://registry.fly.io");
    }

    #[cfg(unix)]
    #[test]
    fn main_result_with_checks_module_deployments_and_rejects_changed_ids() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
            os::unix::fs::PermissionsExt,
        };
        let _lock = TEST_ENV_LOCK.lock().unwrap();
        let root = env::temp_dir().join(format!("fly-orchestration-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let _cleanup = TempCleanup(root.clone());
        let deploy = root.join("deploy");
        let flyctl = root.join("flyctl");
        fs::write(&deploy, "#!/bin/sh\nexit 0\n").unwrap();
        fs::write(
            &flyctl,
            "#!/bin/sh\nprintf '%s' '{\"release_command\":\"echo ok\",\"primary_region\":\"ord\"}'\n",
        )
        .unwrap();
        for path in [&deploy, &flyctl] {
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let spec = json!({
            "name":"demo",
            "settings":{"primary_region":"ord","release_command":"echo ok"},
            "machines":{
                "web":{
                    "config":{"guest":{"cpu_kind":"shared","cpus":1,"memory_mb":256},"metadata":{"role":"web"}},
                    "deployContainer":"app",
                    "containers":{
                        "app":{"image":{"derivation":"/nix/store/0123456789abcdfghijklmnpqrsvwxyz-demo"},"config":{"env":{"MODE":"test"}}},
                        "sidecar":{"image":{"existingImage":"registry.fly.io/demo:sidecar"},"config":{"env":{"SIDE":"yes"}}}
                    }
                },
                "worker":{"config":{"guest":{"cpu_kind":"shared","cpus":1,"memory_mb":512}},"image":{"existingImage":"registry.fly.io/demo:worker"}}
            }
        });
        let spec_path = root.join("spec.json");
        fs::write(&spec_path, serde_json::to_vec(&spec).unwrap()).unwrap();
        let refs = validate_spec(&spec, "demo").unwrap();
        let machines_for = |suffix: &str| {
            ["web", "worker"]
                .into_iter()
                .map(|key| {
                    let config = expected_config("demo", key, &spec["machines"][key]).unwrap();
                    json!({"id":format!("{suffix}-{key}"),"state":"started","config":config})
                })
                .collect::<Vec<_>>()
        };
        let previous = [
            ("FLY_API_TOKEN", env::var_os("FLY_API_TOKEN")),
            (
                "FLY_SMOKE_CONFIRM_APP",
                env::var_os("FLY_SMOKE_CONFIRM_APP"),
            ),
            (
                "FLY_SMOKE_BOOT_TIMEOUT_SECONDS",
                env::var_os("FLY_SMOKE_BOOT_TIMEOUT_SECONDS"),
            ),
            ("PATH", env::var_os("PATH")),
        ];
        struct Restore(Vec<(&'static str, Option<std::ffi::OsString>)>);
        impl Drop for Restore {
            fn drop(&mut self) {
                for (key, value) in &self.0 {
                    if let Some(value) = value {
                        env::set_var(key, value);
                    } else {
                        env::remove_var(key);
                    }
                }
            }
        }
        let _restore = Restore(previous.into_iter().collect());
        env::set_var("FLY_API_TOKEN", "offline-test-token");
        env::set_var("FLY_SMOKE_CONFIRM_APP", "demo");
        env::set_var("FLY_SMOKE_BOOT_TIMEOUT_SECONDS", "1");
        env::set_var(
            "PATH",
            format!(
                "{}:{}",
                root.display(),
                env::var("PATH").unwrap_or_default()
            ),
        );

        for (changed, expected_ok) in [(false, true), (true, false)] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let web1 = machines_for("one");
            let web2 = machines_for(if changed { "two" } else { "one" });
            let (web1, web2) = (web1, web2);
            let server = thread::spawn(move || {
                let mut machine_reads = 0;
                let mut registry_reads = 0;
                loop {
                    let Ok((mut stream, _)) = listener.accept() else {
                        break;
                    };
                    let mut request = [0; 4096];
                    let len = stream.read(&mut request).unwrap();
                    let request = String::from_utf8_lossy(&request[..len]);
                    let (status, body, done) = if request.starts_with("GET /v1/apps/demo ") {
                        ("200 OK", json!({"name":"demo"}).to_string(), false)
                    } else if request.starts_with("GET /v1/apps/demo/machines") {
                        machine_reads += 1;
                        let body = match machine_reads {
                            1 => json!([]),
                            2 => json!(web1),
                            3 => json!(web2),
                            _ => panic!("unexpected Machine request #{machine_reads}"),
                        };
                        ("200 OK", body.to_string(), machine_reads == 3)
                    } else if request.starts_with("GET /v2/demo/manifests/") {
                        registry_reads += 1;
                        ("200 OK", "{}".into(), false)
                    } else {
                        panic!("unexpected request: {request}")
                    };
                    write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                    if done {
                        break;
                    }
                }
                (machine_reads, registry_reads)
            });
            let endpoints = Endpoints {
                api: base.clone(),
                registry: base,
            };
            let result = main_result_with(
                vec![
                    "--spec".into(),
                    spec_path.display().to_string(),
                    "--deploy".into(),
                    deploy.display().to_string(),
                    "demo".into(),
                ],
                &endpoints,
            );
            assert_eq!(result.is_ok(), expected_ok, "{result:?}");
            if changed {
                assert_eq!(
                    result.unwrap_err(),
                    "the second deployment replaced the module-managed Machines"
                );
            }
            assert_eq!(server.join().unwrap(), (3, refs.len()));
        }
    }

    #[cfg(unix)]
    #[test]
    fn main_result_with_failures_checks_no_republish_and_propagates_rejection() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
            os::unix::fs::PermissionsExt,
        };
        let _lock = TEST_ENV_LOCK.lock().unwrap();
        let root = env::temp_dir().join(format!("fly-failures-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let _cleanup = TempCleanup(root.clone());
        let deploy = root.join("deploy");
        let flyctl = root.join("flyctl");
        fs::write(
            &deploy,
            "#!/bin/sh\nif grep -q zzzzzzzzzzzzzzzzzzzzzzzzzz \"$2\"; then echo 'missing from the Fly registry; refusing to republish' >&2; exit 1; fi\nif grep -q fly-smoke-invalid-duration \"$2\"; then echo 'Fly rejected deployment; not republishing' >&2; exit 1; fi\nmkdir -p \"$FLY_APP_STATE_DIR\"\nprintf '%s' '{\"version\":1,\"app\":\"demo\",\"images\":{}}' > \"$FLY_APP_STATE_DIR/demo.json\"\n",
        )
        .unwrap();
        fs::write(
            &flyctl,
            "#!/bin/sh\nprintf '%s' '{\"release_command\":\"echo ok\",\"primary_region\":\"ord\"}'\n",
        )
        .unwrap();
        for path in [&deploy, &flyctl] {
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let spec = json!({
            "name":"demo",
            "settings":{"primary_region":"ord"},
            "machines":{"web":{"config":{"guest":{"cpu_kind":"shared","cpus":1,"memory_mb":256}},"deployContainer":"app","containers":{"app":{"image":{"derivation":"/nix/store/0123456789abcdfghijklmnpqrsvwxyz-demo"}},"sidecar":{"image":{"existingImage":"registry.fly.io/demo:sidecar"}}}}}
        });
        let spec_path = root.join("spec.json");
        fs::write(&spec_path, serde_json::to_vec(&spec).unwrap()).unwrap();
        let machine = json!({
            "id":"web-1",
            "state":"started",
            "config":expected_config("demo", "web", &spec["machines"]["web"]).unwrap()
        });
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let mut machine_reads = 0;
            let mut registry_reads = Vec::new();
            for _ in 0..8 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0; 4096];
                let len = stream.read(&mut request).unwrap();
                let request = String::from_utf8_lossy(&request[..len]);
                let (status, body) = if request.starts_with("GET /v1/apps/demo ") {
                    ("200 OK", json!({"name":"demo"}).to_string())
                } else if request.starts_with("GET /v1/apps/demo/machines") {
                    machine_reads += 1;
                    let body = if machine_reads == 1 {
                        json!([])
                    } else {
                        json!([machine])
                    };
                    ("200 OK", body.to_string())
                } else if request.starts_with("GET /v2/demo/manifests/") {
                    let reference = request
                        .split("/manifests/")
                        .nth(1)
                        .unwrap()
                        .split_whitespace()
                        .next()
                        .unwrap();
                    registry_reads.push(reference.to_string());
                    if reference.contains("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz") {
                        ("404 Not Found", String::new())
                    } else {
                        ("200 OK", "{}".into())
                    }
                } else {
                    panic!("unexpected request: {request}")
                };
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
            (machine_reads, registry_reads)
        });
        let previous = [
            ("FLY_API_TOKEN", env::var_os("FLY_API_TOKEN")),
            (
                "FLY_SMOKE_CONFIRM_APP",
                env::var_os("FLY_SMOKE_CONFIRM_APP"),
            ),
            (
                "FLY_SMOKE_BOOT_TIMEOUT_SECONDS",
                env::var_os("FLY_SMOKE_BOOT_TIMEOUT_SECONDS"),
            ),
            ("PATH", env::var_os("PATH")),
        ];
        struct Restore(Vec<(&'static str, Option<std::ffi::OsString>)>);
        impl Drop for Restore {
            fn drop(&mut self) {
                for (key, value) in &self.0 {
                    if let Some(value) = value {
                        env::set_var(key, value);
                    } else {
                        env::remove_var(key);
                    }
                }
            }
        }
        let _restore = Restore(previous.into_iter().collect());
        env::set_var("FLY_API_TOKEN", "offline-test-token");
        env::set_var("FLY_SMOKE_CONFIRM_APP", "demo");
        env::set_var("FLY_SMOKE_BOOT_TIMEOUT_SECONDS", "1");
        env::set_var(
            "PATH",
            format!(
                "{}:{}",
                root.display(),
                env::var("PATH").unwrap_or_default()
            ),
        );
        let endpoints = Endpoints {
            api: base.clone(),
            registry: base,
        };
        let result = main_result_with(
            vec![
                "--spec".into(),
                spec_path.display().to_string(),
                "--deploy".into(),
                deploy.display().to_string(),
                "--failures".into(),
                "demo".into(),
            ],
            &endpoints,
        );
        assert!(result.is_ok(), "{result:?}");
        let (machine_reads, registry_reads) = server.join().unwrap();
        assert_eq!(machine_reads, 3);
        assert_eq!(registry_reads.len(), 4);
        assert_eq!(
            registry_reads
                .iter()
                .filter(|r| r.contains("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"))
                .count(),
            2
        );
        assert_eq!(
            registry_reads
                .iter()
                .filter(|r| !r.contains("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"))
                .count(),
            2
        );
    }

    #[cfg(unix)]
    #[test]
    fn command_seam_runs_fake_deploy_and_redacts_failure_output() {
        use std::os::unix::fs::PermissionsExt;
        let root = env::temp_dir().join(format!("fly-command-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let program = root.join("deploy");
        fs::write(&program, "#!/bin/sh\necho token-secret >&2\nexit 7\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        let result = command(
            &[program.display().to_string()],
            "token-secret",
            Some(&root),
        )
        .unwrap_err();
        assert_eq!(result, "[REDACTED]\n");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn confirmation_token_and_timeout_gates_fail_closed() {
        assert!(validate_confirmation("demo", Some("demo"), Some("token")).is_ok());
        assert!(validate_confirmation("demo", Some("other"), Some("token")).is_err());
        assert!(validate_confirmation("demo", Some("demo"), None).is_err());
        assert!(validate_confirmation("demo", Some("demo"), Some("a\nb")).is_err());
        assert_eq!(parse_timeout("0001"), Ok(1));
        assert_eq!(parse_timeout("0003600"), Ok(3600));
        for invalid in ["0", "3601", "18446744073709551616", "no"] {
            assert!(parse_timeout(invalid).is_err());
        }
    }
    #[test]
    fn diagnostics_redact_raw_and_encoded_token_forms() {
        let token = "private-token";
        let text = format!(
            "{token} {} {}",
            STANDARD.encode(token),
            STANDARD.encode(format!("x:{token}"))
        );
        let scrubbed = redact(&text, token);
        assert!(!scrubbed.contains(token));
        assert!(!scrubbed.contains(&STANDARD.encode(token)));
        assert!(!scrubbed.contains(&STANDARD.encode(format!("x:{token}"))));
        assert_eq!(scrubbed.matches("[REDACTED]").count(), 3);
    }
    #[test]
    fn boot_detection_accepts_new_or_updated_but_not_stale_machine() {
        let before =
            vec![json!({"id":"m1","version":2,"state":"started","config":{"image":"img"}})];
        assert!(newly_booted(
            &json!({"id":"m2","version":1,"state":"started","config":{"image":"img"}}),
            &before,
            "img"
        ));
        assert!(newly_booted(
            &json!({"id":"m1","version":3,"state":"started","config":{"image":"img"}}),
            &before,
            "img"
        ));
        assert!(!newly_booted(&before[0], &before, "img"));
        assert!(!newly_booted(
            &json!({"id":"m2","version":1,"state":"stopped","config":{"image":"img"}}),
            &before,
            "img"
        ));
    }
    #[test]
    fn app_confirmation_grammar() {
        assert!(valid_app("demo-2"));
        assert!(!valid_app("-demo"));
        assert!(!valid_app("Demo"));
        assert!(!valid_app(&"a".repeat(64)));
    }
    #[test]
    fn registry_image_reference_is_app_scoped_and_typed() {
        assert_eq!(
            image_reference("demo", "registry.fly.io/demo:smoke").unwrap(),
            "smoke"
        );
        assert_eq!(
            image_reference(
                "demo",
                &format!("registry.fly.io/demo@sha256:{}", "a".repeat(64))
            )
            .unwrap(),
            format!("sha256:{}", "a".repeat(64))
        );
        assert!(image_reference("demo", "registry.fly.io/other:smoke").is_err());
        assert!(image_reference("demo", "registry.fly.io/demo:").is_err());
    }
    #[test]
    fn image_source_reference_is_validated() {
        assert_eq!(
            source_reference(
                "demo",
                &json!({"derivation":"/nix/store/00000000000000000000000000000000-app"})
            )
            .unwrap(),
            "registry.fly.io/demo:nix-00000000000000000000000000000000"
        );
        assert!(source_reference("demo", &json!({"derivation":"/bad"})).is_err());
    }
    #[test]
    fn declared_configuration_and_ids_are_verified() {
        let spec = json!({"name":"demo","machines":{"web":{"containers":{"app":{"image":{"existingImage":"x"}},"side":{"image":{"derivation":"/nix/store/00000000000000000000000000000000-app"}}}}}});
        let conf = expected_config("demo", "web", &spec["machines"]["web"]).unwrap();
        let live = vec![json!({"id":"m1","state":"started","config":conf})];
        assert_eq!(verify_machines(&spec, &live, "demo").unwrap(), vec!["m1"]);
    }
    #[test]
    fn spec_requires_hybrid_and_multi_container() {
        let spec = json!({"name":"demo","machines":{"m":{"containers":{"one":{"image":{"derivation":"/nix/store/00000000000000000000000000000000-app"}}}}}});
        assert!(validate_spec(&spec, "demo")
            .unwrap_err()
            .contains("multi-container"));
    }
    #[test]
    fn spec_rejects_mismatched_app_and_ambiguous_image_source() {
        let mut spec = json!({"name":"other","machines":{"m":{"image":{"derivation":"/nix/store/00000000000000000000000000000000-app"}}}});
        assert!(validate_spec(&spec, "demo")
            .unwrap_err()
            .contains("targets app 'other'"));
        spec["name"] = json!("demo");
        spec["machines"]["m"]
            .as_object_mut()
            .unwrap()
            .remove("image");
        spec["machines"]["m"]["deployContainer"] = json!("a");
        spec["machines"]["m"]["containers"] = json!({"a":{"image":{"existingImage":"a","derivation":"/nix/store/00000000000000000000000000000000-app"}},"b":{"image":{"existingImage":"b"}}});
        assert!(validate_spec(&spec, "demo")
            .unwrap_err()
            .contains("exactly one source"));
    }
    #[test]
    fn machine_verifier_catches_count_and_full_configuration_drift() {
        let spec = json!({"name":"demo","machines":{"web":{"image":{"derivation":"/nix/store/00000000000000000000000000000000-app"}}}});
        let empty: Vec<Value> = vec![];
        assert!(verify_machines(&spec, &empty, "demo")
            .unwrap_err()
            .contains("managed Machine count"));
        let mut live = vec![
            json!({"id":"m1","state":"started","config":{"image":"wrong","metadata":{"fly_app_module_key":"web"}}}),
        ];
        assert!(verify_machines(&spec, &live, "demo")
            .unwrap_err()
            .contains("full config"));
        live[0]["state"] = json!("stopped");
        assert!(verify_machines(&spec, &live, "demo")
            .unwrap_err()
            .contains("not started"));
    }
}
