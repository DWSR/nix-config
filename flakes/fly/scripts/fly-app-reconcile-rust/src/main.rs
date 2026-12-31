use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::blocking::Client;
use serde_json::{json, Map, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::Path,
    process::{Command, ExitCode, Stdio},
    sync::atomic::{AtomicI32, Ordering},
    thread,
    time::Duration,
};

const USAGE: &str = "usage: fly-app-reconcile --spec <secret-free-spec> --images <resolved-images>";
const MODULE_KEY: &str = "fly_app_module_key";
const LAUNCH_KEY: &str = "fly_process_group";
const MAX_SECRET_LINE_BYTES: usize = 60 * 1024;
const FLYCTL: &str = match option_env!("FLY_RECONCILE_FLYCTL") {
    Some(path) => path,
    None => "/nonexistent/flyctl",
};
const SOPS: &str = match option_env!("FLY_RECONCILE_SOPS_INSTALL_SECRETS") {
    Some(path) => path,
    None => "/nonexistent/sops-install-secrets",
};
static INTERRUPTED: AtomicI32 = AtomicI32::new(0);
extern "C" fn signal_handler(signal: libc::c_int) {
    INTERRUPTED.store(signal, Ordering::SeqCst);
}
fn interrupted() -> Option<i32> {
    match INTERRUPTED.load(Ordering::SeqCst) {
        0 => None,
        signal => Some(signal),
    }
}
fn install_signal_handlers() -> Result<(), String> {
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = signal_handler as *const () as usize;
        libc::sigemptyset(&mut action.sa_mask);
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            if libc::sigaction(signal, &action, std::ptr::null_mut()) != 0 {
                return err(format!(
                    "could not install signal handler: {}",
                    std::io::Error::last_os_error()
                ));
            }
        }
    }
    Ok(())
}
struct RuntimeDir(std::path::PathBuf);
impl Drop for RuntimeDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn run_child(command: &mut Command, input: Option<&str>) -> Result<std::process::Output, String> {
    if interrupted().is_some() {
        return err("interrupted before starting child process");
    }
    let mut child = command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    if let Some(input) = input {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    let out_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut std::io::BufReader::new(stdout), &mut bytes).map(|_| bytes)
    });
    let err_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut std::io::BufReader::new(stderr), &mut bytes).map(|_| bytes)
    });
    let status = loop {
        if interrupted().is_some() {
            let _ = child.kill();
            break child.wait().map_err(|e| e.to_string())?;
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        thread::sleep(Duration::from_millis(20));
    };
    let stdout = out_reader
        .join()
        .map_err(|_| "could not collect child output".to_string())?
        .map_err(|e| e.to_string())?;
    let stderr = err_reader
        .join()
        .map_err(|_| "could not collect child output".to_string())?
        .map_err(|e| e.to_string())?;
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}
fn err<T>(s: impl Into<String>) -> Result<T, String> {
    Err(s.into())
}
fn redact(s: &str, token: &str) -> String {
    let mut out = s.to_owned();
    for needle in [
        token.to_owned(),
        STANDARD.encode(token),
        STANDARD.encode(format!("x:{token}")),
    ] {
        if !needle.is_empty() {
            out = out.replace(&needle, "[REDACTED]")
        }
    }
    out
}
fn obj<'a>(v: &'a Value, label: &str) -> Result<&'a Map<String, Value>, String> {
    v.as_object()
        .ok_or_else(|| format!("{label} must be a JSON object"))
}
fn read_json(path: &str, label: &str) -> Result<Value, String> {
    let p = Path::new(path);
    if !p.is_file() {
        return err(format!("the {label} is not readable: {path}"));
    }
    let bytes = fs::read(p).map_err(|e| format!("could not read the {label}: {e}"))?;
    let v: Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("could not read the {label}: {e}"))?;
    obj(&v, label)?;
    Ok(v)
}
fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '\u{8}' => o.push_str("\\b"),
            '\t' => o.push_str("\\t"),
            '\n' => o.push_str("\\n"),
            '\u{c}' => o.push_str("\\f"),
            '\r' => o.push_str("\\r"),
            c if (c as u32) < 32 || c == '\u{7f}' => o.push_str(&format!("\\u{:04X}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}
fn key(s: &str) -> String {
    if !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        s.to_owned()
    } else {
        quote(s)
    }
}
fn toml_val(v: &Value, where_: &str) -> Result<String, String> {
    Ok(match v {
        Value::Null => {
            return err(format!(
                "app setting '{where_}' is null; TOML has no null value"
            ))
        }
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                if u > i64::MAX as u64 {
                    return err(format!(
                        "app setting '{where_}' is outside the TOML integer range"
                    ));
                }
                u.to_string()
            } else {
                let f = n.as_f64().ok_or("invalid number")?;
                if !f.is_finite() {
                    return err(format!(
                        "app setting '{where_}' is not a finite TOML number"
                    ));
                }
                let mut x = n.to_string();
                if !x.contains('.') && !x.to_lowercase().contains('e') {
                    x.push_str(".0")
                }
                x
            }
        }
        Value::String(s) => quote(s),
        Value::Array(a) => {
            if a.iter().any(Value::is_object) {
                return err(format!(
                    "app setting '{where_}' mixes table elements with plain array values"
                ));
            }
            let mut items = vec![];
            for v in a {
                items.push(toml_val(v, &format!("{where_}[]"))?)
            }
            format!("[{}]", items.join(", "))
        }
        Value::Object(_) => {
            return err(format!(
                "app setting '{where_}' must be rendered as a TOML table, not a scalar"
            ))
        }
    })
}
fn table(lines: &mut Vec<String>, path: &[String], value: &Value) -> Result<(), String> {
    let m = obj(value, &format!("app setting '{}'", path.join(".")))?;
    let mut children = vec![];
    for (k, v) in m {
        if v.is_object()
            || v.as_array()
                .is_some_and(|a| !a.is_empty() && a.iter().all(Value::is_object))
        {
            children.push((k.clone(), v));
            continue;
        }
        if v.as_array().is_some_and(|a| a.iter().any(Value::is_object)) {
            return err(format!(
                "app setting '{}.{}' mixes table elements with plain array values",
                path.join("."),
                k
            ));
        }
        let at = path
            .iter()
            .chain([k])
            .cloned()
            .collect::<Vec<_>>()
            .join(".");
        lines.push(format!("{} = {}", key(k), toml_val(v, &at)?));
    }
    for (k, v) in children {
        let mut p = path.to_vec();
        p.push(k.clone());
        if let Some(a) = v.as_array() {
            for item in a {
                if !lines.is_empty() && lines.last().is_some_and(|s| !s.is_empty()) {
                    lines.push(String::new())
                }
                lines.push(format!(
                    "[[{}]]",
                    p.iter().map(|s| key(s)).collect::<Vec<_>>().join(".")
                ));
                table(lines, &p, item)?
            }
        } else {
            if !lines.is_empty() && lines.last().is_some_and(|s| !s.is_empty()) {
                lines.push(String::new())
            }
            lines.push(format!(
                "[{}]",
                p.iter().map(|s| key(s)).collect::<Vec<_>>().join(".")
            ));
            table(lines, &p, v)?
        }
    }
    Ok(())
}
fn toml(app: &str, settings: &Value) -> Result<String, String> {
    let mut lines = vec![format!("app = {}", quote(app))];
    table(&mut lines, &[], settings)?;
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    Ok(lines.join("\n") + "\n")
}
fn machine_map<'a>(
    m: &'a Map<String, Value>,
    key: &str,
    name: &str,
) -> Result<&'a Map<String, Value>, String> {
    m.get(key)
        .map(|v| obj(v, &format!("Machine '{name}' {key}")))
        .unwrap_or(Ok(empty_map()))
}
fn empty_map() -> &'static Map<String, Value> {
    static EMPTY: std::sync::OnceLock<Map<String, Value>> = std::sync::OnceLock::new();
    EMPTY.get_or_init(Map::new)
}
fn ref_image(entry: &Value, src: &Value, where_: &str) -> Result<String, String> {
    let m = obj(entry, &format!("resolved image data for {where_}"))?;
    let r = m
        .get("reference")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_whitespace))
        .ok_or_else(|| {
            format!("resolved image data for {where_} has no valid registry reference")
        })?;
    let declared = obj(src, &format!("{where_} image source"))?;
    let existing = declared.get("existingImage");
    let deriv = declared.get("derivation");
    if existing.is_some() == deriv.is_some() {
        return err(format!(
            "{where_} must declare exactly one of existingImage or derivation"
        ));
    }
    if let Some(x) = existing {
        if m.get("kind").and_then(Value::as_str) != Some("existingImage")
            || m.get("source") != Some(x)
            || m.get("reference") != Some(x)
        {
            return err(format!(
                "resolved image data for {where_} does not match the declared image source"
            ));
        }
    } else if m.get("kind").and_then(Value::as_str) != Some("derivation")
        || m.get("source") != deriv
    {
        return err(format!(
            "resolved image data for {where_} does not match the declared image source"
        ));
    }
    Ok(r.into())
}
fn select(
    app: &str,
    machines: &Map<String, Value>,
    resolved: &Map<String, Value>,
) -> Result<String, String> {
    let (mut explicit, mut implicit) = (vec![], vec![]);
    for (name, mv) in machines {
        let m = obj(mv, &format!("Machine '{name}'"))?;
        let rm=resolved.get(name).ok_or_else(||format!("resolved image data for Machine '{name}' is missing; publish the selected app specification before reconciling"))?;
        let r = obj(rm, "resolved Machine")?;
        let c = machine_map(m, "containers", name)?;
        if let Some(d) = m.get("deployContainer").and_then(Value::as_str) {
            let cm = c
                .get(d)
                .ok_or_else(|| format!("Machine '{name}' selects an unknown deployContainer"))?;
            let ce = obj(cm, "container")?;
            let rc = r
                .get("containers")
                .and_then(Value::as_object)
                .and_then(|x| x.get(d))
                .ok_or_else(|| {
                    format!(
                        "resolved image data for container '{d}' of Machine '{name}' is missing"
                    )
                })?;
            explicit.push((
                name.clone(),
                ref_image(
                    rc,
                    ce.get("image").unwrap_or(&Value::Null),
                    &format!("container '{d}' of Machine '{name}'"),
                )?,
            ));
        } else if !c.is_empty() {
            if c.len() != 1 {
                return err(format!(
                    "Machine '{name}' has multiple containers and must declare deployContainer"
                ));
            }
            let (d, cm) = c.iter().next().unwrap();
            let rc = r
                .get("containers")
                .and_then(Value::as_object)
                .and_then(|x| x.get(d))
                .ok_or_else(|| {
                    format!(
                        "resolved image data for container '{d}' of Machine '{name}' is missing"
                    )
                })?;
            implicit.push((
                name.clone(),
                ref_image(
                    rc,
                    obj(cm, "container")?.get("image").unwrap_or(&Value::Null),
                    &format!("container '{d}' of Machine '{name}'"),
                )?,
            ));
        } else {
            let src = m
                .get("image")
                .ok_or_else(|| format!("Machine '{name}' has no image-bearing declaration"))?;
            let re = r
                .get("image")
                .ok_or_else(|| format!("resolved image data for Machine '{name}' is missing"))?;
            implicit.push((
                name.clone(),
                ref_image(re, src, &format!("Machine '{name}'"))?,
            ));
        }
    }
    let c = if explicit.is_empty() {
        implicit
    } else {
        explicit
    };
    if c.is_empty() {
        return err(format!(
            "no declared Machine provides a deploy image for app '{app}'"
        ));
    }
    let refs = c.iter().map(|x| x.1.clone()).collect::<BTreeSet<_>>();
    if refs.len() != 1 {
        return err(format!(
            "cannot select a single primary deploy image for app '{app}'; {}",
            c.iter()
                .map(|(n, r)| format!("{n}={r}"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    refs.into_iter()
        .next()
        .ok_or_else(|| format!("no declared Machine provides a deploy image for app '{app}'"))
}
#[derive(Clone)]
struct Machine {
    id: String,
    config: Value,
    region: Option<String>,
}
fn records(v: &Value, app: &str) -> Result<Vec<Machine>, String> {
    let a = v
        .get("machines")
        .unwrap_or(v)
        .as_array()
        .ok_or_else(|| format!("Fly returned an invalid Machine list for app '{app}'"))?;
    a.iter()
        .map(|m| {
            let id = m
                .get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    format!("Fly returned a Machine without a stable ID for app '{app}'")
                })?;
            let c = m.get("config").filter(|x| x.is_object()).ok_or_else(|| {
                format!("Fly returned a Machine without a configuration for app '{app}': {id}")
            })?;
            Ok(Machine {
                id: id.into(),
                config: c.clone(),
                region: m.get("region").and_then(Value::as_str).map(str::to_owned),
            })
        })
        .collect()
}
fn identity(m: &Machine) -> Result<Option<String>, String> {
    let Some(v) = m.config.get("metadata") else {
        return Ok(None);
    };
    let meta = obj(v, "Fly Machine identity metadata")?;
    for k in [MODULE_KEY, LAUNCH_KEY] {
        if let Some(v) = meta.get(k) {
            let s = v
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or("Fly returned invalid identity metadata")?;
            return Ok(Some(s.into()));
        }
    }
    Ok(None)
}
type MachineMatches = (BTreeMap<String, String>, Vec<String>, Vec<String>);
fn match_set(
    app: &str,
    declared: &Map<String, Value>,
    machines: &[Machine],
) -> Result<MachineMatches, String> {
    let mut hits: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let (mut surplus, mut unmanaged) = (vec![], vec![]);
    for m in machines {
        if let Some(id) = identity(m)? {
            if !declared.contains_key(&id) {
                surplus.push((m.id.clone(), id))
            } else {
                hits.entry(id).or_default().push(m.id.clone())
            }
        } else {
            unmanaged.push(m.id.clone())
        }
    }
    let amb=hits.iter().filter(|(_,v)|v.len()>1).map(|(k,v)|format!("ambiguous matches for declared Machine '{k}': {} (surplus duplicates are never deleted)",v.join(", "))).collect::<Vec<_>>();
    let sur=surplus.iter().map(|(id,k)|format!("surplus module-managed Machine '{id}' with identity '{k}' (this reconciler never deletes Machines)")).collect::<Vec<_>>();
    if !amb.is_empty() || !sur.is_empty() {
        return err(format!(
            "cannot reconcile the Machine set for app '{app}': {}",
            [amb, sur].concat().join("; ")
        ));
    }
    let found = hits
        .into_iter()
        .map(|(k, v)| (k, v[0].clone()))
        .collect::<BTreeMap<_, _>>();
    let missing = declared
        .keys()
        .filter(|k| !found.contains_key(*k))
        .cloned()
        .collect();
    Ok((found, missing, unmanaged))
}
fn client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())
}
fn api(
    app: &str,
    suffix: &str,
    resource: &str,
    method: reqwest::Method,
    body: Option<Value>,
    token: &str,
) -> Result<Value, String> {
    if interrupted().is_some() {
        return err("interrupted before starting Fly Machines API request");
    }
    let base = env::var("FLY_MACHINES_API")
        .unwrap_or_else(|_| "https://api.machines.dev".into())
        .trim_end_matches('/')
        .to_owned();
    if base.is_empty() {
        return err("the Fly Machines API base URL must not be empty");
    }
    let url = format!("{base}/v1/apps/{}/{resource}{suffix}", url_encode(app));
    let c = client()?;
    let mut q = c
        .request(method.clone(), url)
        .bearer_auth(token)
        .header("Accept", "application/json");
    if let Some(v) = body {
        q = q
            .header("Content-Type", "application/json")
            .body(serde_json::to_vec(&v).map_err(|e| e.to_string())?)
    }
    let r = q
        .send()
        .map_err(|e| format!("could not reach the Fly Machines API for app '{app}': {e}"))?;
    if interrupted().is_some() {
        return err("interrupted while waiting for Fly Machines API response");
    }
    let status = r.status();
    let text = r.text().unwrap_or_default();
    if status == 401 || status == 403 {
        return err(format!(
            "Fly Machines API authentication failed for app '{app}'; check FLY_API_TOKEN"
        ));
    }
    if !status.is_success() {
        let action = if method == reqwest::Method::POST {
            if suffix.is_empty() {
                "create"
            } else {
                "update"
            }
        } else {
            "read"
        };
        return err(redact(
            &format!(
                "Fly Machines API {action} request for app '{app}' failed with HTTP {}{}",
                status.as_u16(),
                if text.is_empty() {
                    String::new()
                } else {
                    format!(": {text}")
                }
            ),
            token,
        ));
    }
    if text.is_empty() {
        Ok(Value::Null)
    } else {
        serde_json::from_str(&text)
            .map_err(|_| format!("Fly Machines API returned invalid JSON for app '{app}'"))
    }
}
fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}
fn api_machines(app: &str, token: &str) -> Result<Vec<Machine>, String> {
    records(
        &api(app, "", "machines", reqwest::Method::GET, None, token)?,
        app,
    )
}
fn cli(flyctl: &str, args: &[&str], token: &str) -> Result<std::process::Output, String> {
    let o = run_child(Command::new(flyctl).args(args), None)
        .map_err(|e| format!("could not run pinned Fly CLI: {e}"))?;
    if !o.status.success() {
        return err(redact(
            format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            )
            .trim(),
            token,
        ));
    }
    Ok(o)
}
fn list_cli(flyctl: &str, app: &str, token: &str) -> Result<Vec<Machine>, String> {
    let o = cli(flyctl, &["machine", "list", "--app", app, "--json"], token)
        .map_err(|e| format!("could not list Fly Machines for app '{app}': {e}"))?;
    records(
        &serde_json::from_slice(&o.stdout)
            .map_err(|_| format!("Fly returned an invalid Machine list for app '{app}'"))?,
        app,
    )
}
fn desired(name: &str, mv: &Value, rv: &Value, existing: Option<&Value>) -> Result<Value, String> {
    let m = obj(mv, &format!("Machine '{name}'"))?;
    let r = obj(rv, "resolved image data")?;
    let c = m.get("config").cloned().unwrap_or(json!({}));
    let cm = obj(&c, &format!("Machine '{name}' config"))?;
    let mut config = cm.clone();
    let containers = machine_map(m, "containers", name)?;
    if !containers.is_empty() {
        config.remove("image");
        let mut result = vec![];
        for (n, cv) in containers {
            let c = obj(cv, "container")?;
            let rc = r
                .get("containers")
                .and_then(Value::as_object)
                .and_then(|x| x.get(n))
                .ok_or_else(|| {
                    format!(
                        "resolved image data for container '{n}' of Machine '{name}' is missing"
                    )
                })?;
            let mut entry = c.get("config").cloned().unwrap_or(json!({}));
            let e = entry
                .as_object_mut()
                .ok_or("container config must be a JSON object")?;
            e.insert("name".into(), json!(n));
            e.insert(
                "image".into(),
                json!(ref_image(
                    rc,
                    c.get("image").unwrap_or(&Value::Null),
                    &format!("container '{n}' of Machine '{name}'")
                )?),
            );
            result.push(entry)
        }
        config.insert("containers".into(), json!(result));
    } else {
        config.remove("containers");
        let re = r
            .get("image")
            .ok_or_else(|| format!("resolved image data for Machine '{name}' is missing"))?;
        config.insert(
            "image".into(),
            json!(ref_image(
                re,
                m.get("image").unwrap_or(&Value::Null),
                &format!("Machine '{name}'")
            )?),
        );
    }
    let mut metadata = config
        .get("metadata")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(ec) = existing
        .and_then(|x| x.get("metadata"))
        .and_then(Value::as_object)
    {
        for (k, v) in ec {
            if k.starts_with("fly_") && k != MODULE_KEY {
                metadata.insert(k.clone(), v.clone());
            }
        }
    }
    metadata.insert(MODULE_KEY.into(), json!(name));
    config.insert("metadata".into(), Value::Object(metadata));
    Ok(Value::Object(config))
}
fn compare(expected: &Value, actual: &Value, path: &str, problems: &mut Vec<String>) {
    let (Some(a), Some(b)) = (expected.as_object(), actual.as_object()) else {
        problems.push(format!("{path} is not an object"));
        return;
    };
    for (k, w) in a {
        let p = if path.is_empty() {
            k.clone()
        } else {
            format!("{path}.{k}")
        };
        let Some(g) = b.get(k) else {
            problems.push(format!("missing {p}"));
            continue;
        };
        if k == "containers" && w.is_array() {
            if g != w {
                problems.push(format!("{p} does not match the declared containers"))
            }
        } else if let (Some(wa), Some(ga)) = (w.as_array(), g.as_array()) {
            if wa.len() != ga.len() {
                problems.push(format!("{p} differs from the declaration"))
            } else {
                for (i, (x, y)) in wa.iter().zip(ga).enumerate() {
                    if x.is_object() {
                        compare(x, y, &format!("{p}[{i}]"), problems)
                    } else if x != y {
                        problems.push(format!("{p}[{i}] differs from the declaration"))
                    }
                }
            }
        } else if w.is_object() {
            compare(w, g, &p, problems)
        } else if w != g {
            problems.push(format!("{p} differs from the declaration"))
        }
    }
}
fn resolve_volumes(
    app: &str,
    wanted: &mut BTreeMap<String, Value>,
    existing: &BTreeMap<String, Value>,
    token: &str,
) -> Result<(), String> {
    if !wanted.values().any(|c| {
        c.get("mounts")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
    }) {
        return Ok(());
    }
    let payload = api(app, "", "volumes", reqwest::Method::GET, None, token)?;
    let vols = payload
        .as_array()
        .or_else(|| payload.get("volumes").and_then(Value::as_array))
        .ok_or_else(|| {
            format!("Fly Machines API returned an invalid volume list for app '{app}'")
        })?;
    let mut names: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut ids = BTreeSet::new();
    for v in vols {
        let id = v
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                format!("Fly Machines API returned a volume without an ID for app '{app}'")
            })?;
        let name = v
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                format!("Fly Machines API returned a volume without a name for app '{app}'")
            })?;
        ids.insert(id.to_owned());
        names
            .entry(name.to_owned())
            .or_default()
            .push(id.to_owned());
    }
    for (machine, config) in wanted.iter_mut() {
        let Some(mounts) = config.get_mut("mounts").and_then(Value::as_array_mut) else {
            continue;
        };
        for mount in mounts {
            let m = mount
                .as_object_mut()
                .ok_or_else(|| format!("Machine '{machine}' config has an invalid mount entry"))?;
            let declared = m
                .get("volume")
                .or_else(|| m.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            if declared.is_empty() || ids.contains(&declared) {
                continue;
            }
            let candidates = names.get(&declared).cloned().unwrap_or_default();
            if candidates.is_empty() {
                continue;
            }
            if candidates.len() == 1 {
                m.insert("volume".into(), json!(candidates[0]));
                continue;
            }
            let path = m.get("path");
            let old = existing
                .get(machine)
                .and_then(|c| c.get("mounts"))
                .and_then(Value::as_array)
                .and_then(|a| a.iter().find(|x| x.get("path") == path));
            let oldvol = old
                .and_then(|x| x.get("volume").or_else(|| x.get("name")))
                .and_then(Value::as_str);
            if oldvol.is_some_and(|v| candidates.iter().any(|c| c == v)) {
                m.insert("volume".into(), json!(oldvol.unwrap()));
                continue;
            }
            return err(format!("Machine '{machine}' for app '{app}' declares the volume name '{declared}' but Fly reports multiple volumes with that name: {}; declare the volume ID instead",candidates.join(", ")));
        }
    }
    Ok(())
}
fn mounted_ids(config: &Value) -> Result<Vec<String>, String> {
    let Some(a) = config.get("mounts") else {
        return Ok(vec![]);
    };
    let a = a
        .as_array()
        .ok_or("Machine config has an invalid mounts property")?;
    let mut out = vec![];
    for m in a {
        let id = m
            .get("volume")
            .or_else(|| m.get("name"))
            .and_then(Value::as_str)
            .ok_or("Machine has a mount entry without a volume identity")?;
        out.push(id.to_owned())
    }
    out.sort();
    Ok(out)
}
fn verify(
    app: &str,
    declared: &Map<String, Value>,
    wanted: &BTreeMap<String, Value>,
    token: &str,
) -> Result<BTreeMap<String, String>, String> {
    // ponytail: 5x100ms propagation window; increase if Fly remains stale longer.
    for attempt in 0..5 {
        let ms = api_machines(app, token)?;
        let (matches, missing, _) = match_set(app, declared, &ms)?;
        let problem = if !missing.is_empty() {
            Some(format!(
                "the Machines API reconciliation did not create declared Machines for app '{app}': {}",
                missing.join(" ")
            ))
        } else {
            let mut problems = vec![];
            for (k, id) in &matches {
                let actual = ms.iter().find(|m| &m.id == id).unwrap();
                compare(&wanted[k], &actual.config, k, &mut problems)
            }
            (!problems.is_empty()).then(|| {
                format!("the Machines API reconciliation for app '{app}' did not retain the declared configuration: {}",problems.join("; "))
            })
        };
        if let Some(problem) = problem {
            if attempt == 4 {
                return err(problem);
            }
            thread::sleep(Duration::from_millis(100));
        } else {
            return Ok(matches);
        }
    }
    unreachable!()
}
fn valid_secret_name(s: &str) -> bool {
    let mut b = s.bytes();
    matches!(b.next(), Some(b'A'..=b'Z' | b'a'..=b'z' | b'_'))
        && b.all(|x| x.is_ascii_alphanumeric() || x == b'_')
}
fn secret_values(
    sops: &Value,
    settings: &Map<String, Value>,
    machines: &Map<String, Value>,
) -> Result<(String, Map<String, Value>), String> {
    let s = obj(sops, "the app specification sops value")?;
    let file = s
        .get("defaultSopsFile")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or("a SOPS-enabled app must declare defaultSopsFile")?;
    if !Path::new(file).is_absolute() {
        return err("the SOPS defaultSopsFile must be an absolute path");
    }
    let secrets = s
        .get("secrets")
        .and_then(Value::as_object)
        .filter(|s| !s.is_empty())
        .ok_or("a SOPS-enabled app must declare at least one secret")?;
    let mut names = BTreeSet::new();
    for (n, k) in secrets {
        if !valid_secret_name(n) {
            return err(format!(
                "the SOPS secret name '{n}' is not a valid environment variable name"
            ));
        }
        if !k.as_str().is_some_and(|x| !x.is_empty()) {
            return err(format!(
                "the SOPS secret '{n}' must declare a non-empty key"
            ));
        }
        names.insert(n.clone());
    }
    let mut envnames = vec![];
    fn env_obj(v: Option<&Value>, path: &str, out: &mut Vec<(String, String)>) {
        if let Some(m) = v.and_then(Value::as_object) {
            out.extend(m.keys().map(|name| (name.clone(), path.to_owned())))
        }
    }
    env_obj(settings.get("env"), "settings.env", &mut envnames);
    for (name, machine) in machines {
        if let Some(machine) = machine.as_object() {
            env_obj(
                machine.get("config").and_then(|x| x.get("env")),
                &format!("machines.{name}.config.env"),
                &mut envnames,
            );
            if let Some(containers) = machine.get("containers").and_then(Value::as_object) {
                for (container, value) in containers {
                    env_obj(
                        value.get("config").and_then(|x| x.get("env")),
                        &format!("machines.{name}.containers.{container}.config.env"),
                        &mut envnames,
                    );
                }
            }
        }
    }
    if let Some((name, path)) = envnames.iter().find(|(name, _)| names.contains(name)) {
        return err(format!(
            "the SOPS secret '{name}' overlaps the plaintext environment value at {path}"
        ));
    }
    Ok((file.into(), secrets.clone()))
}
fn secret_payload(values: &BTreeMap<String, String>) -> Result<String, String> {
    let mut lines = vec![];
    for (n, v) in values {
        if v.contains('\0') {
            return err(format!("the SOPS secret '{n}' contains a NUL byte"));
        }
        if v.contains('\r') {
            return err(format!("the SOPS secret '{n}' contains a carriage return, which the pinned Fly import parser drops"));
        }
        let split = v.split('\n').collect::<Vec<_>>();
        if split.iter().any(|l| l.len() > MAX_SECRET_LINE_BYTES) {
            return err(format!(
                "the SOPS secret '{n}' exceeds the Fly import line limit"
            ));
        }
        if split[0].contains('#')
            && split[0].split('#').next().unwrap().matches('"').count() % 2 == 1
        {
            return err(format!("the SOPS secret '{n}' contains a '#' that the pinned Fly import parser would treat as a comment"));
        }
        if split.len() > 1
            && split[..split.len() - 1]
                .iter()
                .any(|l| l.ends_with("\"\"\""))
        {
            return err(format!("the SOPS secret '{n}' contains a line ending in three double quotes, which the pinned Fly import parser would treat as a multiline terminator"));
        }
        let mut entry = format!("{n}=\"\"\"{}", split[0]);
        if split.len() > 1 {
            entry.push('\n');
            entry.push_str(&split[1..split.len() - 1].join("\n"));
            entry.push('\n');
            entry.push_str(split.last().unwrap());
            entry.push_str("\"\"\"")
        } else {
            entry.push_str("\"\"\"")
        }
        lines.push(entry)
    }
    Ok(lines.join("\n") + "\n")
}
fn stage(
    flyctl: &str,
    app: &str,
    file: &str,
    secrets: &Map<String, Value>,
    runtime: &Path,
    token: &str,
) -> Result<Vec<String>, String> {
    let age = env::var("FLY_APP_SOPS_AGE_KEY_FILE").unwrap_or_default();
    if age.is_empty() {
        return err("FLY_APP_SOPS_AGE_KEY_FILE is required to decrypt the declared app secrets");
    }
    if !Path::new(&age).is_absolute() {
        return err("FLY_APP_SOPS_AGE_KEY_FILE must be an absolute path");
    }
    let meta = fs::symlink_metadata(&age)
        .map_err(|e| format!("the SOPS age key file is not readable: {e}"))?;
    if !meta.file_type().is_file() {
        return err("the SOPS age key file must be a regular file, not a symlink");
    }
    if meta.permissions().mode() & 0o077 != 0 {
        return err("the SOPS age key file must not be accessible by group or others");
    }
    let sm =
        fs::metadata(&file).map_err(|e| format!("the encrypted SOPS file is not readable: {e}"))?;
    if !sm.is_file() {
        return err("the encrypted SOPS file must be a regular file");
    }
    if !Path::new(SOPS).is_file() {
        return err("the pinned SOPS installer is unavailable");
    }
    let sr = runtime.join("sops-runtime");
    fs::create_dir(&sr).map_err(|e| e.to_string())?;
    fs::set_permissions(&sr, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    let uid = unsafe { libc::getuid() };
    let gid = unsafe { libc::getgid() };
    let manifest = json!({"secrets":secrets.iter().map(|(n,k)|json!({"format":"yaml","gid":gid,"key":k,"mode":"0400","name":n,"path":"%r/fly-secrets/".to_owned()+n,"sopsFile":file,"uid":uid})).collect::<Vec<_>>(),"templates":[],"placeholderBySecretName":{},"secretsMountPoint":"%r/secrets.d","symlinkPath":"%r/secrets","keepGenerations":0,"sshKeyPaths":[],"gnupgHome":"","ageKeyFile":age,"ageSshKeyFile":"","ageSshKeyCmd":"","ageSshKeyPaths":[],"useTmpfs":false,"userMode":true,"logging":{"keyImport":false,"secretChanges":false}});
    fs::write(
        sr.join("manifest.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    let mut command = Command::new(SOPS);
    command
        .arg(sr.join("manifest.json"))
        .env("XDG_RUNTIME_DIR", &sr)
        .env_remove("FLY_API_TOKEN")
        .env_remove("FLY_APP_SOPS_AGE_KEY_FILE");
    let out = run_child(&mut command, None)?;
    if let Some(signal) = interrupted() {
        return err(format!("interrupted by signal {signal}"));
    }
    if !out.status.success() {
        return err(format!(
            "SOPS secret materialization failed (sops-install-secrets exit status {}): {}",
            out.status.code().unwrap_or(1),
            redact(
                &format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                ),
                token
            )
        ));
    }
    let mut values = BTreeMap::new();
    for n in secrets.keys() {
        let p = sr.join("fly-secrets").join(n);
        let m = fs::metadata(&p)
            .map_err(|e| format!("SOPS did not materialize the secret '{n}': {e}"))?;
        if !m.is_file() || m.permissions().mode() & 0o777 != 0o400 {
            return err(format!(
                "SOPS materialized the secret '{n}' with incorrect file type or permissions"
            ));
        }
        let v = fs::read_to_string(p)
            .map_err(|e| format!("the SOPS secret '{n}' is not valid UTF-8: {e}"))?;
        values.insert(n.clone(), v);
    }
    let payload = secret_payload(&values)?;
    fs::remove_dir_all(&sr).ok();
    let out = run_child(
        Command::new(flyctl)
            .args(["secrets", "import", "--stage", "--app", app])
            .env("FLY_API_TOKEN", token),
        Some(&payload),
    )?;
    if !out.status.success() {
        let mut diag = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        for v in values.values() {
            if !v.is_empty() {
                diag = diag.replace(v, "[REDACTED]")
            }
        }
        return err(format!("staging app secrets failed (flyctl exit status {}): {}. Deployment stopped before flyctl deploy; no rollback was attempted.",out.status.code().unwrap_or(1),redact(&diag,token)));
    }
    eprintln!(
        "fly-app-reconcile: staged {} declared secrets for app '{app}'",
        values.len()
    );
    Ok(values.into_values().collect())
}
fn valid_app_name(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 63
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && (b[b.len() - 1].is_ascii_lowercase() || b[b.len() - 1].is_ascii_digit())
        && b.iter()
            .all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || *x == b'-')
}
fn run(args: &[String]) -> Result<i32, String> {
    let token = env::var("FLY_API_TOKEN").unwrap_or_default();
    if token.is_empty() {
        return err("FLY_API_TOKEN is required");
    }
    if token.contains('\n') || token.contains('\r') {
        return err("FLY_API_TOKEN must not contain line breaks");
    }
    if args.len() != 4
        || args[0] != "--spec"
        || args[2] != "--images"
        || args[1].is_empty()
        || args[3].is_empty()
    {
        eprintln!("fly-app-reconcile: {USAGE}");
        return Ok(2);
    }
    let spec = read_json(&args[1], "app specification")?;
    let s = obj(&spec, "app specification")?;
    let app = s
        .get("name")
        .and_then(Value::as_str)
        .ok_or("the app specification must declare a valid Fly app name")?;
    if !valid_app_name(app) {
        return err("the app specification must declare a valid Fly app name");
    }
    let settings = s.get("settings").unwrap_or(&Value::Null);
    let settings = obj(settings, "the app specification settings")?;
    let machines = s.get("machines").unwrap_or(&Value::Null);
    let machines = obj(machines, "the app specification machines")?;
    let sops = s
        .get("sops")
        .map(|sops| secret_values(sops, settings, machines))
        .transpose()?;
    if settings.contains_key("app") {
        return err("app setting 'app' must not override the declared Fly app identity");
    }
    if settings.contains_key("build") {
        return err("app setting 'build' is not supported; image sources are declared on Machines");
    }
    let img = read_json(&args[3], "resolved image payload")?;
    let im = obj(&img, "resolved image payload")?;
    if im.get("app").and_then(Value::as_str) != Some(app) {
        return err("the resolved image payload targets a different app than the specification");
    }
    let resolved = obj(
        im.get("machines")
            .ok_or("the resolved image payload machines must be a JSON object")?,
        "resolved image payload machines",
    )?;
    let reference = select(app, machines, resolved)?;
    let rendered = toml(app, &Value::Object(settings.clone()))?;
    let flyctl = FLYCTL;
    if !Path::new(flyctl).is_file() {
        return err("the pinned Fly CLI is unavailable");
    }
    let mut temp = env::temp_dir();
    temp.push(format!("fly-app-reconcile.{}", std::process::id()));
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&temp)
        .map_err(|e| format!("runtime failure: {e}"))?;
    let temp = RuntimeDir(temp);
    let result = (|| {
        let conf = temp.0.join("fly.toml");
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&conf)
            .map_err(|e| e.to_string())?;
        f.write_all(rendered.as_bytes())
            .map_err(|e| e.to_string())?;
        let before = list_cli(flyctl, app, &token)?;
        let first = !before.iter().any(|m| identity(m).ok().flatten().is_some());
        let staged = if let Some((file, secrets)) = &sops {
            stage(flyctl, app, file, secrets, &temp.0, &token)?
        } else {
            vec![]
        };
        let mut cmd = Command::new(flyctl);
        cmd.args([
            "deploy",
            "--app",
            app,
            "--config",
            conf.to_str().unwrap(),
            "--image",
            &reference,
            "--now",
            "--ha=false",
            "--yes",
        ]);
        if !first {
            cmd.arg("--update-only");
        }
        let out =
            run_child(&mut cmd, None).map_err(|e| format!("could not run pinned Fly CLI: {e}"))?;
        let diag = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        if !diag.trim().is_empty() {
            eprintln!("{}", redact(&diag, &token))
        }
        if !out.status.success() {
            if !staged.is_empty() {
                eprintln!("fly-app-reconcile: The declared secrets were staged but the rollout is incomplete; a later deploy may apply them and no rollback was attempted.")
            }
            return Err(format!(
                "Fly rejected deployment for app '{app}' (flyctl exit status {})",
                out.status.code().unwrap_or(1)
            ));
        }
        list_cli(flyctl, app, &token)?;
        let api_list = api_machines(app, &token)?;
        let (matches, missing, unmanaged) = match_set(app, machines, &api_list)?;
        eprintln!(
            "fly-app-reconcile: matched Machines for app '{}': {}",
            app,
            if matches.is_empty() {
                "none".to_owned()
            } else {
                matches
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            }
        );
        if !missing.is_empty() {
            eprintln!("fly-app-reconcile: missing declared Machines for app '{}': {}; creating them through the Machines API",app,missing.join(" "))
        }
        if !unmanaged.is_empty() {
            eprintln!(
                "fly-app-reconcile: ignoring unmanaged Machines for app '{}': {}",
                app,
                unmanaged.join(" ")
            )
        }
        let mut wanted = BTreeMap::new();
        for (k, m) in machines {
            wanted.insert(
                k.clone(),
                desired(
                    k,
                    m,
                    resolved.get(k).unwrap_or(&Value::Null),
                    matches
                        .get(k)
                        .and_then(|id| api_list.iter().find(|m| &m.id == id))
                        .map(|m| &m.config),
                )?,
            );
        }
        let existing_configs = api_list
            .iter()
            .map(|m| (m.id.clone(), m.config.clone()))
            .collect::<BTreeMap<_, _>>();
        let by_name = matches
            .iter()
            .filter_map(|(name, id)| existing_configs.get(id).map(|c| (name.clone(), c.clone())))
            .collect::<BTreeMap<_, _>>();
        resolve_volumes(app, &mut wanted, &by_name, &token)?;
        for (k, id) in &matches {
            let old = &api_list.iter().find(|m| &m.id == id).unwrap().config;
            let oldv = mounted_ids(old)?;
            let newv = mounted_ids(&wanted[k])?;
            if oldv != newv {
                return Err(format!("replacement-required: Machine '{k}' for app '{app}' requires replacement: the immutable 'mounts' volume set cannot be attached, detached, or swapped on an existing Machine (declared volumes: {}; existing volumes: {}). This reconciler never deletes or recreates Machines; declare a new logical Machine key or remove the Machine manually.",newv.join(", "),oldv.join(", ")));
            }
        }
        let region = api_list.iter().find_map(|m| m.region.clone());
        for k in machines.keys() {
            if let Some(id) = matches.get(k) {
                api(
                    app,
                    &format!("/{}", url_encode(id)),
                    "machines",
                    reqwest::Method::POST,
                    Some(json!({"config":wanted[k]})),
                    &token,
                ).map_err(|e| format!("Machine '{k}' for app '{app}' could not be updated: {e}; the deployment is incomplete and no rollback was attempted; retry to reconcile the same Machines"))?;
                eprintln!("fly-app-reconcile: updated Machine '{k}' for app '{app}' ({id})")
            } else {
                let mut payload = json!({"config":wanted[k]});
                if let Some(r) = &region {
                    payload["region"] = json!(r)
                }
                let created = api(
                    app,
                    "",
                    "machines",
                    reqwest::Method::POST,
                    Some(payload),
                    &token,
                ).map_err(|e| format!("Machine '{k}' for app '{app}' could not be created: {e}; the deployment is incomplete and no rollback was attempted"))?;
                let id = created
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or("the Fly Machines API did not return an ID for created Machine")?;
                eprintln!("fly-app-reconcile: created Machine '{k}' for app '{app}' as {id}")
            }
        }
        let verified = verify(app, machines, &wanted, &token)?;
        eprintln!(
            "fly-app-reconcile: verified {} module-managed Machines for app '{}': {}",
            verified.len(),
            app,
            verified
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
        eprintln!("fly-app-reconcile: deployed app '{app}' with image '{reference}'");
        Ok(0)
    })();
    result
}
fn main() -> ExitCode {
    if let Err(e) = install_signal_handlers() {
        eprintln!("fly-app-reconcile: {e}");
        return ExitCode::from(1);
    }
    let args = env::args().skip(1).collect::<Vec<_>>();
    let result = run(&args);
    if let Some(signal) = interrupted() {
        return ExitCode::from((128 + signal) as u8);
    }
    match result {
        Ok(code) => ExitCode::from(code as u8),
        Err(e) => {
            let token = env::var("FLY_API_TOKEN").unwrap_or_default();
            eprintln!("fly-app-reconcile: {}", redact(&e, &token));
            let status = e
                .rsplit_once("flyctl exit status ")
                .and_then(|(_, n)| n.trim_end_matches(')').parse::<u8>().ok())
                .filter(|_| e.contains("Fly rejected deployment"))
                .unwrap_or(1);
            ExitCode::from(status)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::valid_app_name;

    #[test]
    fn app_name_matches_fly_name_boundaries() {
        assert!(valid_app_name("1app"));
        assert!(valid_app_name("a"));
        assert!(valid_app_name(&format!("a{}z", "b".repeat(61))));
        let too_long = format!("a{}", "b".repeat(63));
        for invalid in ["", "-app", "app-", "a_b", "App", &too_long] {
            assert!(
                !valid_app_name(invalid),
                "accepted invalid app name: {invalid}"
            );
        }
    }
}
