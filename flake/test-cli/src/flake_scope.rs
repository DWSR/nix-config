//! Validate area manifests, lock identities, and dependency manifest coverage,
//! and derive GitHub Actions area matrix rows.

use crate::util::{
    compact, get_obj, is_absolute_posix, normalize_path, path_display, pretty, py_display, py_repr,
    py_repr_str, py_truthy, read_json, rel_posix, Arg, ArgReader,
};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

const SCHEMA_VERSION: i64 = 1;
const ROOT_SYSTEMS: [&str; 2] = ["aarch64-darwin", "aarch64-linux"];
const COOLDOWN_DAYS: i64 = 7;
const AREA_PREFIX: &str = "area-";
const DEFAULT_RUNNERS: [(&str, &str); 2] = [
    ("aarch64-darwin", "macos-latest"),
    ("aarch64-linux", "ubuntu-24.04-arm"),
];
const MATRIX_LANE: &str = "area";
const DISTINCT_PINS: [&str; 3] = ["nixpkgs-image", "rsync34", "nix-stock"];
const LEGACY_REV_PINNED_SHARED_PINS: [&str; 0] = [];
const IDENTITY_KEYS: [&str; 7] = ["type", "owner", "repo", "url", "rev", "dir", "narHash"];
const NIXTEST_PIN: &str = "nixtest";
const FLY_FIXTURE_DIR: &str = "tests/fly-app/fixture";
const FLY_FIXTURE_CAPTURE: &str = "../../..";

fn read_inventory(path: &str, flag: &str) -> Result<Value, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("{flag} {path} is unreadable: {error}"))?;
    serde_json::from_str(&text).map_err(|error| format!("{flag} {path} is invalid JSON: {error}"))
}

fn pin_identity(node: &Value) -> Option<Value> {
    let locked = node.as_object()?.get("locked")?.as_object()?;
    if locked.get("type").and_then(Value::as_str) == Some("path") {
        return None;
    }
    let mut identity = Map::new();
    for key in IDENTITY_KEYS {
        if let Some(value) = locked.get(key) {
            if !value.is_null() {
                identity.insert(key.to_string(), Value::String(py_display(value)));
            }
        }
    }
    if identity.is_empty() {
        None
    } else {
        Some(Value::Object(identity))
    }
}

fn describe_identity(identity: Option<&Value>) -> String {
    let identity = match identity {
        Some(value) if py_truthy(value) => value,
        _ => return "no external identity".to_string(),
    };
    let source = identity
        .get("url")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| {
            let parts: Vec<&str> = ["owner", "repo"]
                .iter()
                .filter_map(|key| identity.get(*key).and_then(Value::as_str))
                .filter(|value| !value.is_empty())
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join("/"))
            }
        })
        .or_else(|| {
            identity
                .get("type")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "unknown".to_string());
    let mut details = vec![source];
    for key in ["rev", "dir", "narHash"] {
        if let Some(value) = identity.get(key).and_then(Value::as_str) {
            if !value.is_empty() {
                details.push(format!("{key}={value}"));
            }
        }
    }
    details.join(" ")
}

fn resolve_value(
    lock: &Value,
    value: &Value,
    trail: &[(String, String)],
) -> Result<String, String> {
    let empty = Map::new();
    let nodes = get_obj(lock, "nodes").unwrap_or(&empty);
    match value {
        Value::String(name) => {
            if nodes.contains_key(name) {
                Ok(name.clone())
            } else {
                Err(format!("missing pin node '{name}'"))
            }
        }
        Value::Array(chain) => {
            let mut current = lock
                .get("root")
                .and_then(Value::as_str)
                .unwrap_or("root")
                .to_string();
            for name in chain {
                let name = match name.as_str() {
                    Some(name) => name,
                    None => return Err(format!("invalid follows chain {}", py_repr(value))),
                };
                let node = match nodes.get(&current).and_then(Value::as_object) {
                    Some(node) => node,
                    None => {
                        return Err(format!(
                            "follows chain {} visits missing node '{current}'",
                            py_repr(value)
                        ))
                    }
                };
                let inputs = node.get("inputs").and_then(Value::as_object);
                let edge = inputs.and_then(|inputs| inputs.get(name));
                let edge = match edge {
                    Some(edge) => edge,
                    None => {
                        return Err(format!(
                            "follows chain {} has no input '{name}' on node '{current}'",
                            py_repr(value)
                        ))
                    }
                };
                let key = (current.clone(), name.to_string());
                if trail.contains(&key) {
                    return Err(format!("follows chain cycle at '{current}' input '{name}'"));
                }
                let mut next_trail = trail.to_vec();
                next_trail.push(key);
                current = resolve_value(lock, edge, &next_trail)?;
            }
            Ok(current)
        }
        other => Err(format!("invalid input edge {}", py_repr(other))),
    }
}

fn resolve_input(lock: &Value, owner: &str, input_name: &str) -> Value {
    let empty = Map::new();
    let nodes = get_obj(lock, "nodes").unwrap_or(&empty);
    let node = match nodes.get(owner).and_then(Value::as_object) {
        Some(node) => node,
        None => return json!({"error": format!("missing node '{owner}'")}),
    };
    let inputs = node.get("inputs").and_then(Value::as_object);
    let edge = inputs.and_then(|inputs| inputs.get(input_name));
    let edge = match edge {
        Some(edge) => edge,
        None => return json!({"error": format!("node '{owner}' has no input '{input_name}'")}),
    };
    let trail = vec![(owner.to_string(), input_name.to_string())];
    let target = match resolve_value(lock, edge, &trail) {
        Ok(target) => target,
        Err(error) => return json!({"error": error}),
    };
    let root = lock.get("root").and_then(Value::as_str).unwrap_or("root");
    if target == root {
        return json!({
            "error": format!("input '{input_name}' on '{owner}' depends on root"),
            "dependsOnRoot": true,
        });
    }
    let target_node = nodes.get(&target).cloned().unwrap_or(Value::Null);
    let locked = target_node
        .get("locked")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    json!({
        "node": target,
        "identity": pin_identity(&target_node),
        "local": locked.get("type").and_then(Value::as_str) == Some("path"),
        "path": locked.get("path").cloned().unwrap_or(Value::Null),
        "parent": target_node.get("parent").cloned().unwrap_or(Value::Null),
    })
}

fn direct_inputs(lock: &Value) -> Map<String, Value> {
    let root = lock.get("root").and_then(Value::as_str).unwrap_or("root");
    let nodes = get_obj(lock, "nodes");
    let node = nodes.and_then(|nodes| nodes.get(root));
    get_obj(node.unwrap_or(&Value::Null), "inputs")
        .cloned()
        .unwrap_or_default()
}

fn node_consumers(lock: &Value) -> HashMap<String, Vec<Vec<String>>> {
    let empty = Map::new();
    let nodes = get_obj(lock, "nodes").unwrap_or(&empty);
    let root = lock
        .get("root")
        .and_then(Value::as_str)
        .unwrap_or("root")
        .to_string();
    let mut consumers: HashMap<String, Vec<Vec<String>>> = HashMap::new();
    let mut stack: Vec<(String, Vec<String>)> = vec![(root.clone(), vec![])];
    while let Some((current, path)) = stack.pop() {
        let node = match nodes.get(&current).and_then(Value::as_object) {
            Some(node) => node,
            None => continue,
        };
        let empty_inputs = Map::new();
        let inputs = node
            .get("inputs")
            .and_then(Value::as_object)
            .unwrap_or(&empty_inputs);
        for value in inputs.values() {
            let target = match value.as_str() {
                Some(target) if target != root && nodes.contains_key(target) => target.to_string(),
                _ => continue,
            };
            let entry = consumers.entry(target.clone()).or_default();
            if !entry.contains(&path) {
                entry.push(path.clone());
                let mut next = path.clone();
                next.push(target.clone());
                stack.push((target, next));
            }
        }
    }
    consumers
}

fn graph_errors(lock: &Value, label: &str) -> Vec<String> {
    let nodes = match get_obj(lock, "nodes") {
        Some(nodes) => nodes,
        None => return vec![format!("{label}: root node is missing")],
    };
    let root = match lock.get("root").and_then(Value::as_str) {
        Some(root) if nodes.contains_key(root) => root.to_string(),
        _ => return vec![format!("{label}: root node is missing")],
    };
    let mut errors = Vec::new();
    let consumers = node_consumers(lock);
    let mut names: Vec<&String> = nodes.keys().collect();
    names.sort();
    for node_name in names {
        let node = &nodes[node_name];
        if !node.is_object() {
            errors.push(format!("{label}: node '{node_name}' is not an object"));
            continue;
        }
        if node_name != &root && !node.get("locked").map(Value::is_object).unwrap_or(false) {
            errors.push(format!(
                "{label}: missing pin '{node_name}' (node has no locked identity)"
            ));
        }
        let empty_inputs = Map::new();
        let inputs = node
            .get("inputs")
            .and_then(Value::as_object)
            .unwrap_or(&empty_inputs);
        let mut input_names: Vec<&String> = inputs.keys().collect();
        input_names.sort();
        for input_name in input_names {
            let result = resolve_input(lock, node_name, input_name);
            if let Some(error) = result.get("error").and_then(Value::as_str) {
                errors.push(format!("{label}: {error}"));
            }
        }
        let locked = node.get("locked").and_then(Value::as_object);
        if locked
            .and_then(|locked| locked.get("type"))
            .and_then(Value::as_str)
            == Some("path")
        {
            let parent = node.get("parent").cloned().unwrap_or(Value::Null);
            let claims = consumers.get(node_name).cloned().unwrap_or_default();
            let parent_is_list = parent.is_array();
            let matches = claims.len() == 1
                && parent_is_list
                && parent
                    == Value::Array(claims[0].iter().map(|p| Value::String(p.clone())).collect());
            if !matches {
                let claim_repr = if claims.len() == 1 {
                    let claimed: Vec<Value> =
                        claims[0].iter().map(|p| Value::String(p.clone())).collect();
                    py_repr(&Value::Array(claimed))
                } else {
                    let all: Vec<Value> = claims
                        .iter()
                        .map(|path| {
                            Value::Array(path.iter().map(|p| Value::String(p.clone())).collect())
                        })
                        .collect();
                    py_repr(&Value::Array(all))
                };
                errors.push(format!(
                    "{label}: ambiguous local edge for '{node_name}': parent {} does not match the unique consumer path {claim_repr}",
                    py_repr(&parent)
                ));
            }
        }
    }
    errors
}

fn registered_area_inputs(root_lock: &Value) -> (Map<String, Value>, Vec<String>) {
    let mut registered = Map::new();
    let mut errors = Vec::new();
    let empty = Map::new();
    let nodes = get_obj(root_lock, "nodes").unwrap_or(&empty);
    let root = root_lock.get("root").and_then(Value::as_str);
    let root_node = root
        .and_then(|root| nodes.get(root))
        .and_then(Value::as_object);
    let root_node = match root_node {
        Some(node) => node,
        None => {
            return (
                registered,
                vec!["root flake.lock: root node is missing".to_string()],
            )
        }
    };
    let empty_inputs = Map::new();
    let inputs = root_node
        .get("inputs")
        .and_then(Value::as_object)
        .unwrap_or(&empty_inputs);
    let mut names: Vec<&String> = inputs.keys().collect();
    names.sort();
    for name in names {
        if !name.starts_with(AREA_PREFIX) {
            continue;
        }
        let area_id = &name[AREA_PREFIX.len()..];
        let value = &inputs[name];
        let node_name = match value.as_str() {
            Some(node_name) => node_name,
            None => {
                errors.push(format!(
                    "root flake.lock: ambiguous local edge for input '{name}' (expected one path node, got follows chain {})",
                    py_repr(value)
                ));
                continue;
            }
        };
        let node = match nodes.get(node_name).and_then(Value::as_object) {
            Some(node) => node,
            None => {
                errors.push(format!(
                    "root flake.lock: missing pin '{node_name}' for registered area input '{name}'"
                ));
                continue;
            }
        };
        let locked = node.get("locked").cloned().unwrap_or(json!({}));
        let path = if locked
            .as_object()
            .and_then(|m| m.get("type"))
            .and_then(Value::as_str)
            == Some("path")
        {
            normalize_path(locked.as_object().and_then(|m| m.get("path")))
        } else {
            None
        };
        let expected = format!("flakes/{area_id}");
        if path.as_deref() != Some(expected.as_str()) {
            let rendered = match &path {
                Some(path) => path.clone(),
                None => py_repr(&locked),
            };
            errors.push(format!(
                "root flake.lock: registered input '{name}' points to {rendered}, expected '{expected}'"
            ));
        }
        let parent = node.get("parent").cloned().unwrap_or(Value::Null);
        if parent != json!([]) {
            errors.push(format!(
                "root flake.lock: ambiguous local edge for '{}': parent {}, expected []",
                name,
                py_repr(&parent)
            ));
        }
        registered.insert(
            area_id.to_string(),
            json!({
                "input": name,
                "node": node_name,
                "path": path,
            }),
        );
    }
    (registered, errors)
}

fn validate_area_manifest(
    area_id: &str,
    manifest: &Value,
    checks: Option<&Value>,
    registered: &Map<String, Value>,
    systems: &[String],
) -> Vec<String> {
    if !manifest.is_object() {
        return vec![format!("area '{area_id}': area.json is not an object")];
    }
    let mut errors = Vec::new();
    let declared_id = manifest.get("id").cloned().unwrap_or(Value::Null);
    if declared_id != json!(area_id) {
        errors.push(format!(
            "area '{area_id}': area.json id {} does not match directory '{area_id}'",
            py_repr(&declared_id)
        ));
    }
    let raw_systems = match manifest.get("systems") {
        Some(Value::Array(items)) if !items.is_empty() => items.clone(),
        _ => {
            errors.push(format!(
                "area '{area_id}': area.json systems must be a nonempty list"
            ));
            Vec::new()
        }
    };
    let invalid: Vec<Value> = raw_systems
        .iter()
        .filter(|value| !value.is_string())
        .cloned()
        .collect();
    if !invalid.is_empty() {
        errors.push(format!(
            "area '{area_id}': area.json systems contain non-string values {}",
            py_repr(&Value::Array(invalid))
        ));
    }
    let system_list: Vec<String> = raw_systems
        .iter()
        .filter_map(|value| value.as_str().map(str::to_string))
        .collect();
    let unique: HashSet<&String> = system_list.iter().collect();
    if unique.len() != system_list.len() {
        errors.push(format!(
            "area '{area_id}': area.json systems must not repeat a system"
        ));
    }
    let unsupported: Vec<&str> = system_list
        .iter()
        .filter(|value| !systems.iter().any(|system| system == *value))
        .map(String::as_str)
        .collect();
    if !unsupported.is_empty() {
        errors.push(format!(
            "area '{area_id}': area.json declares unsupported system(s) {}; root supports {}",
            unsupported.join(", "),
            systems.join(", ")
        ));
    }
    if !registered.contains_key(area_id) {
        errors.push(format!(
            "area '{area_id}' is an unregistered production area; root flake.lock must register input '{AREA_PREFIX}{area_id}'"
        ));
    }
    let checks = match checks {
        None => {
            errors.push(format!(
                "area '{area_id}': no checks inventory provided; pass --checks once areas exist (task 9/11 supplies the inventory) to validate area.json systems against checks"
            ));
            return errors;
        }
        Some(value) => value,
    };
    let checks_map = match checks.as_object() {
        Some(map) => map,
        None => {
            errors.push(format!(
                "area '{area_id}': checks inventory is not an object"
            ));
            return errors;
        }
    };
    let declared: HashSet<&str> = system_list.iter().map(String::as_str).collect();
    for system in &system_list {
        match checks_map.get(system) {
            Some(Value::Array(names)) if !names.is_empty() => {
                if names
                    .iter()
                    .any(|name| name.as_str().map(|s| s.is_empty()).unwrap_or(true))
                {
                    errors.push(format!(
                        "area '{area_id}': checks for system '{system}' contain an empty or non-string name"
                    ));
                }
            }
            _ => errors.push(format!(
                "area '{area_id}': area.json declares system '{system}' but checks has no checks there"
            )),
        }
    }
    for (system, names) in checks_map {
        if py_truthy(names) && !declared.contains(system.as_str()) {
            errors.push(format!(
                "area '{area_id}': checks exposes system '{system}' but area.json does not declare it"
            ));
        }
    }
    errors
}

fn policy_text(value: Option<&Value>) -> bool {
    value
        .and_then(Value::as_str)
        .map(|text| !text.trim().is_empty())
        .unwrap_or(false)
}

fn policy_omission_detail(errors: &mut Vec<String>, label: &str, entry: &Map<String, Value>) {
    let coverage = entry.get("coverage");
    let reason = entry.get("reason");
    if !policy_text(coverage) && !policy_text(reason) {
        errors.push(format!(
            "{label}: omission requires a coverage destination or reason"
        ));
        return;
    }
    for (key, value) in [("coverage", coverage), ("reason", reason)] {
        if let Some(value) = value.filter(|value| !value.is_null()) {
            if !policy_text(Some(value)) {
                errors.push(format!("{label}: {key} must be a nonempty string"));
            }
        }
    }
}

fn validate_policy(
    policy: Option<&Value>,
    areas: &[Value],
    checks: Option<&Value>,
    systems: &[String],
) -> (Vec<String>, Value) {
    let mut errors = Vec::new();
    let mut normalized = json!({"systems": {}, "checks": {}});
    let policy = match policy.and_then(Value::as_object) {
        Some(policy) => policy,
        None => return (vec!["area policy is not an object".to_string()], normalized),
    };
    let known_top: HashSet<&str> = ["schemaVersion", "areas"].into_iter().collect();
    let unknown: Vec<&String> = policy
        .keys()
        .filter(|key| !known_top.contains(key.as_str()))
        .collect();
    if !unknown.is_empty() {
        let mut sorted = unknown.clone();
        sorted.sort();
        errors.push(format!(
            "area policy has unknown top-level key(s) {}",
            sorted
                .iter()
                .map(|key| key.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if policy.get("schemaVersion") != Some(&json!(1)) {
        errors.push("area policy schemaVersion must be 1".to_string());
    }
    let entries = match policy.get("areas").and_then(Value::as_object) {
        Some(entries) => entries,
        None => {
            errors.push("area policy areas must be an object".to_string());
            return (errors, normalized);
        }
    };
    let area_by_id: BTreeMap<String, Value> = areas
        .iter()
        .filter_map(|area| {
            area.get("id")
                .and_then(Value::as_str)
                .map(|id| (id.to_string(), area.clone()))
        })
        .collect();
    let area_keys: HashSet<&str> = ["systems", "checks"].into_iter().collect();
    let system_keys: HashSet<&str> = ["run", "coverage", "reason"].into_iter().collect();
    let check_keys: HashSet<&str> = ["run", "triggers", "coverage", "reason"]
        .into_iter()
        .collect();
    let checks_empty = Map::new();
    let checks_map = checks.map(|_| ()).and_then(|_| None::<&Map<String, Value>>);
    let _ = (checks_empty, checks_map);
    let mut area_ids: Vec<&String> = entries.keys().collect();
    area_ids.sort();
    for area_id in area_ids {
        let entry = &entries[area_id];
        let label = format!("area policy '{area_id}'");
        let area = match area_by_id.get(area_id) {
            Some(area) => area,
            None => {
                errors.push(format!("{label} is not a registered area"));
                continue;
            }
        };
        let entry_map = match entry.as_object() {
            Some(map) => map,
            None => {
                errors.push(format!("{label} is not an object"));
                continue;
            }
        };
        let unknown: Vec<&String> = entry_map
            .keys()
            .filter(|key| !area_keys.contains(key.as_str()))
            .collect();
        if !unknown.is_empty() {
            let mut sorted = unknown;
            sorted.sort();
            errors.push(format!(
                "{} has unknown key(s) {}",
                label,
                sorted
                    .iter()
                    .map(|key| key.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let declared: HashSet<String> = area
            .get("systems")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|value| value.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let area_checks: Map<String, Value> = checks
            .and_then(|checks| checks.as_object())
            .and_then(|map| map.get(area_id))
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let empty_entries = Map::new();
        let system_entries = match entry_map.get("systems") {
            Some(value) if py_truthy(value) => match value.as_object() {
                Some(map) => map,
                None => {
                    errors.push(format!("{label} systems must be an object"));
                    &empty_entries
                }
            },
            _ => &empty_entries,
        };
        let mut omitted_systems: BTreeSet<String> = BTreeSet::new();
        let mut system_names: Vec<&String> = system_entries.keys().collect();
        system_names.sort();
        for system in system_names {
            let disposition = &system_entries[system];
            let system_label = format!("{label} system '{system}'");
            if !systems.iter().any(|value| value == system) {
                errors.push(format!("{system_label} is not a supported root system"));
                continue;
            }
            if !declared.contains(system) {
                errors.push(format!("{system_label} is not declared by the area"));
                continue;
            }
            let disposition_map = match disposition.as_object() {
                Some(map) => map,
                None => {
                    errors.push(format!("{system_label} is not an object"));
                    continue;
                }
            };
            let unknown: Vec<&String> = disposition_map
                .keys()
                .filter(|key| !system_keys.contains(key.as_str()))
                .collect();
            if !unknown.is_empty() {
                let mut sorted = unknown;
                sorted.sort();
                errors.push(format!(
                    "{} has unknown key(s) {}",
                    system_label,
                    sorted
                        .iter()
                        .map(|key| key.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            let run = match disposition_map.get("run") {
                Some(Value::Bool(flag)) => *flag,
                _ => {
                    errors.push(format!("{system_label} run must be a boolean"));
                    continue;
                }
            };
            if run {
                for key in ["coverage", "reason"] {
                    if let Some(value) = disposition_map.get(key).filter(|value| !value.is_null()) {
                        if !policy_text(Some(value)) {
                            errors.push(format!("{system_label} {key} must be a nonempty string"));
                        }
                    }
                }
            } else {
                policy_omission_detail(&mut errors, &system_label, disposition_map);
                omitted_systems.insert(system.clone());
            }
            let system_record = json!({
                "run": run,
                "coverage": disposition_map.get("coverage").cloned().unwrap_or(Value::Null),
                "reason": disposition_map.get("reason").cloned().unwrap_or(Value::Null),
            });
            normalized["systems"]
                .as_object_mut()
                .unwrap()
                .entry(area_id.clone())
                .or_insert_with(|| json!({}))
                .as_object_mut()
                .unwrap()
                .insert(system.clone(), system_record);
        }
        let empty_checks = Map::new();
        let check_entries = match entry_map.get("checks") {
            Some(value) if py_truthy(value) => match value.as_object() {
                Some(map) => map,
                None => {
                    errors.push(format!("{label} checks must be an object"));
                    &empty_checks
                }
            },
            _ => &empty_checks,
        };
        let mut check_system_names: Vec<&String> = check_entries.keys().collect();
        check_system_names.sort();
        for system in check_system_names {
            let system_label = format!("{label} system '{system}'");
            if omitted_systems.contains(system) {
                errors.push(format!(
                    "{system_label} is omitted at the system level and must not declare check dispositions"
                ));
                continue;
            }
            if !systems.iter().any(|value| value == system) {
                errors.push(format!("{system_label} is not a supported root system"));
                continue;
            }
            if !declared.contains(system) {
                errors.push(format!("{system_label} is not declared by the area"));
                continue;
            }
            let inventory = area_checks.get(system);
            let inventory_names: Vec<String> = match inventory {
                Some(Value::Array(items)) if !items.is_empty() => items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect(),
                _ => {
                    errors.push(format!("{system_label} has no checks in the inventory"));
                    continue;
                }
            };
            let dispositions = match check_entries[system].as_object() {
                Some(map) => map,
                None => {
                    errors.push(format!(
                        "{system_label} check dispositions must be an object"
                    ));
                    continue;
                }
            };
            let mut check_names: Vec<&String> = dispositions.keys().collect();
            check_names.sort();
            for check in check_names {
                let disposition = &dispositions[check];
                let check_label = format!("{system_label} check '{check}'");
                if !inventory_names.iter().any(|name| name == check) {
                    errors.push(format!("{check_label} is not in the checks inventory"));
                    continue;
                }
                let disposition_map = match disposition.as_object() {
                    Some(map) => map,
                    None => {
                        errors.push(format!("{check_label} is not an object"));
                        continue;
                    }
                };
                let unknown: Vec<&String> = disposition_map
                    .keys()
                    .filter(|key| !check_keys.contains(key.as_str()))
                    .collect();
                if !unknown.is_empty() {
                    let mut sorted = unknown;
                    sorted.sort();
                    errors.push(format!(
                        "{} has unknown key(s) {}",
                        check_label,
                        sorted
                            .iter()
                            .map(|key| key.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
                let run = match disposition_map.get("run") {
                    Some(Value::Bool(flag)) => *flag,
                    _ => {
                        errors.push(format!("{check_label} run must be a boolean"));
                        continue;
                    }
                };
                let triggers = disposition_map
                    .get("triggers")
                    .filter(|value| !value.is_null());
                let mut trigger_list: Vec<Value> = Vec::new();
                if let Some(triggers) = triggers {
                    if run {
                        errors.push(format!(
                            "{check_label} triggers are only allowed for an omitted check"
                        ));
                    } else if !triggers
                        .as_array()
                        .map(|items| !items.is_empty())
                        .unwrap_or(false)
                    {
                        errors.push(format!(
                            "{check_label} triggers must be a nonempty list of path globs"
                        ));
                    } else if triggers
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|trigger| !policy_text(Some(trigger)))
                    {
                        errors.push(format!("{check_label} triggers must be nonempty strings"));
                    } else {
                        trigger_list = triggers.as_array().unwrap().clone();
                    }
                }
                if !run {
                    policy_omission_detail(&mut errors, &check_label, disposition_map);
                }
                let record = json!({
                    "run": run,
                    "triggers": trigger_list,
                    "coverage": disposition_map.get("coverage").cloned().unwrap_or(Value::Null),
                    "reason": disposition_map.get("reason").cloned().unwrap_or(Value::Null),
                });
                normalized["checks"]
                    .as_object_mut()
                    .unwrap()
                    .entry(area_id.clone())
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
                    .unwrap()
                    .entry(system.clone())
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
                    .unwrap()
                    .insert(check.clone(), record);
            }
        }
    }
    for (area_id, area) in &area_by_id {
        let area_checks: Map<String, Value> = checks
            .and_then(|checks| checks.as_object())
            .and_then(|map| map.get(area_id))
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut area_systems: Vec<String> = area
            .get("systems")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|value| value.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        area_systems.sort();
        for system in area_systems {
            if !systems.iter().any(|value| value == &system) {
                continue;
            }
            let system_run = normalized["systems"]
                .get(area_id)
                .and_then(|value| value.get(&system))
                .and_then(|value| value.get("run"))
                .cloned();
            if system_run == Some(Value::Bool(false)) {
                continue;
            }
            let names: Vec<String> = match area_checks.get(&system) {
                Some(Value::Array(items)) if !items.is_empty() => items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect(),
                _ => continue,
            };
            let dispositions = normalized["checks"]
                .get(area_id)
                .and_then(|value| value.get(&system))
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let remaining: Vec<String> = names
                .into_iter()
                .filter(|name| {
                    let disposition = dispositions.get(name).and_then(Value::as_object);
                    let run_false = disposition
                        .and_then(|map| map.get("run"))
                        .map(|value| *value == Value::Bool(false))
                        .unwrap_or(false);
                    let has_triggers = disposition
                        .and_then(|map| map.get("triggers"))
                        .map(py_truthy)
                        .unwrap_or(false);
                    !(run_false && !has_triggers)
                })
                .collect();
            if remaining.is_empty() {
                errors.push(format!(
                    "area policy '{area_id}' system '{system}' has no scheduled checks after policy; omit the system or keep at least one check"
                ));
            }
        }
    }
    (errors, normalized)
}

fn shared_pin_errors(area_id: &str, area_lock: &Value, root_lock: &Value) -> Vec<String> {
    let mut errors = Vec::new();
    let root_inputs = direct_inputs(root_lock);
    let mut names: Vec<String> = direct_inputs(area_lock).keys().cloned().collect();
    names.sort();
    let area_root = area_lock
        .get("root")
        .and_then(Value::as_str)
        .unwrap_or("root");
    let root_root = root_lock
        .get("root")
        .and_then(Value::as_str)
        .unwrap_or("root");
    for name in names {
        if name.starts_with(AREA_PREFIX)
            || DISTINCT_PINS.contains(&name.as_str())
            || !root_inputs.contains_key(&name)
        {
            continue;
        }
        let standalone = resolve_input(area_lock, area_root, &name);
        let root_pin = resolve_input(root_lock, root_root, &name);
        if standalone.get("error").is_some() || root_pin.get("error").is_some() {
            continue;
        }
        let standalone_identity = standalone.get("identity").cloned().unwrap_or(Value::Null);
        let root_identity = root_pin.get("identity").cloned().unwrap_or(Value::Null);
        if standalone_identity.is_null() || root_identity.is_null() {
            continue;
        }
        if standalone_identity != root_identity {
            errors.push(format!(
                "area '{}': shared pin '{}' drift between standalone ({}) and root ({}) identity",
                area_id,
                name,
                describe_identity(Some(&standalone_identity)),
                describe_identity(Some(&root_identity))
            ));
        }
    }
    errors
}

fn original_spec(lock: &Value, node_name: &str) -> Option<Value> {
    let node = get_obj(lock, "nodes")?.get(node_name)?;
    node.get("original")
        .filter(|value| value.is_object())
        .cloned()
}

fn rev_pinned_shared_pin_errors(
    area_id: &str,
    area_lock: &Value,
    root_lock: &Value,
) -> Vec<String> {
    let mut errors = Vec::new();
    let root_inputs = direct_inputs(root_lock);
    let mut names: Vec<String> = direct_inputs(area_lock).keys().cloned().collect();
    names.sort();
    let area_root = area_lock
        .get("root")
        .and_then(Value::as_str)
        .unwrap_or("root");
    let root_root = root_lock
        .get("root")
        .and_then(Value::as_str)
        .unwrap_or("root");
    for name in names {
        if name.starts_with(AREA_PREFIX)
            || DISTINCT_PINS.contains(&name.as_str())
            || !root_inputs.contains_key(&name)
            || LEGACY_REV_PINNED_SHARED_PINS.contains(&name.as_str())
        {
            continue;
        }
        let standalone = resolve_input(area_lock, area_root, &name);
        let root_pin = resolve_input(root_lock, root_root, &name);
        if standalone.get("error").is_some() || root_pin.get("error").is_some() {
            continue;
        }
        let standalone_node = standalone.get("node").and_then(Value::as_str);
        let root_node = root_pin.get("node").and_then(Value::as_str);
        let area_spec = standalone_node.and_then(|node| original_spec(area_lock, node));
        let root_spec = root_node.and_then(|node| original_spec(root_lock, node));
        let (area_spec, root_spec) = match (area_spec, root_spec) {
            (Some(area_spec), Some(root_spec))
                if py_truthy(&area_spec) && py_truthy(&root_spec) =>
            {
                (area_spec, root_spec)
            }
            _ => continue,
        };
        let rev = area_spec.get("rev").cloned().unwrap_or(Value::Null);
        if !py_truthy(&rev) || py_truthy(&root_spec.get("rev").cloned().unwrap_or(Value::Null)) {
            continue;
        }
        errors.push(format!(
            "area '{area_id}': shared pin '{name}' pins rev '{}' in its standalone input while root tracks '{name}' without a rev; use the root input spec (bare ref or ref) so one lock update moves both",
            py_display(&rev)
        ));
    }
    errors
}

fn composed_shared_pin_errors(area_id: &str, root_lock: &Value, node_name: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let root_name = root_lock
        .get("root")
        .and_then(Value::as_str)
        .unwrap_or("root");
    let root_inputs = direct_inputs(root_lock);
    let empty = Map::new();
    let nodes = get_obj(root_lock, "nodes").unwrap_or(&empty);
    let node = nodes
        .get(node_name)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let empty_inputs = Map::new();
    let inputs = node
        .get("inputs")
        .and_then(Value::as_object)
        .unwrap_or(&empty_inputs);
    let mut names: Vec<&String> = inputs.keys().collect();
    names.sort();
    for name in names {
        if name.starts_with(AREA_PREFIX)
            || DISTINCT_PINS.contains(&name.as_str())
            || !root_inputs.contains_key(name)
        {
            continue;
        }
        let composed = resolve_input(root_lock, node_name, name);
        let root_pin = resolve_input(root_lock, root_name, name);
        if composed.get("error").is_some() || root_pin.get("error").is_some() {
            continue;
        }
        let composed_identity = composed.get("identity").cloned().unwrap_or(Value::Null);
        let root_identity = root_pin.get("identity").cloned().unwrap_or(Value::Null);
        if composed_identity.is_null() || root_identity.is_null() {
            continue;
        }
        if composed_identity != root_identity {
            errors.push(format!(
                "area '{}': shared pin '{}' drift in root composition ({}) against root ({}) identity",
                area_id,
                name,
                describe_identity(Some(&composed_identity)),
                describe_identity(Some(&root_identity))
            ));
        }
    }
    errors
}

fn nixtest_identity(lock: &Value) -> Option<Value> {
    if !direct_inputs(lock).contains_key(NIXTEST_PIN) {
        return None;
    }
    let root = lock.get("root").and_then(Value::as_str).unwrap_or("root");
    resolve_input(lock, root, NIXTEST_PIN)
        .get("identity")
        .cloned()
        .filter(|value| !value.is_null())
}

fn nixtest_pin_errors(
    area_id: &str,
    area_lock: &Value,
    root_lock: &Value,
    node_name: &str,
) -> Vec<String> {
    if nixtest_identity(area_lock).is_none() {
        return Vec::new();
    }
    if nixtest_identity(root_lock).is_none() {
        return vec![format!(
            "area '{area_id}': declares '{NIXTEST_PIN}' but root flake.lock has no '{NIXTEST_PIN}' pin"
        )];
    }
    let node = get_obj(root_lock, "nodes").and_then(|nodes| nodes.get(node_name));
    let edge = node
        .and_then(|node| node.get("inputs"))
        .and_then(Value::as_object)
        .and_then(|inputs| inputs.get(NIXTEST_PIN))
        .cloned()
        .unwrap_or(Value::Null);
    if edge != json!([NIXTEST_PIN]) {
        return vec![format!(
            "area '{area_id}': root composition input '{NIXTEST_PIN}' must follow root '{NIXTEST_PIN}' (found {})",
            py_repr(&edge)
        )];
    }
    Vec::new()
}

fn fly_fixture_pin(root: &Path, root_lock: &Value) -> (Option<Value>, Vec<String>) {
    let root_pin = match nixtest_identity(root_lock) {
        Some(identity) => identity,
        None => return (None, Vec::new()),
    };
    let fixture = root.join(FLY_FIXTURE_DIR).join("flake.lock");
    let fixture_display = path_display(&fixture);
    let mut record =
        json!({"path": fixture_display.clone(), "capture": Value::Null, "identity": Value::Null});
    if !fixture.is_file() {
        return (
            Some(record),
            vec![format!(
                "Fly consumer fixture {fixture_display} is missing; the consumer must capture the full source tree"
            )],
        );
    }
    let fixture_lock = match read_json(&fixture) {
        Ok(value) => value,
        Err(error) => {
            return (
                Some(record),
                vec![format!(
                    "Fly consumer fixture {fixture_display} is unreadable: {error}"
                )],
            )
        }
    };
    let nodes = get_obj(&fixture_lock, "nodes");
    if !fixture_lock.is_object() || nodes.is_none() {
        return (
            Some(record),
            vec![format!(
                "Fly consumer fixture {fixture_display} is not a lock graph"
            )],
        );
    }
    let nodes = nodes.unwrap();
    let mut errors = Vec::new();
    let fixture_root = fixture_lock
        .get("root")
        .and_then(Value::as_str)
        .unwrap_or("root");
    let capture = {
        let source = resolve_input(&fixture_lock, fixture_root, "repoSource");
        if source.get("error").is_none() {
            source
        } else {
            resolve_input(&fixture_lock, fixture_root, "repo")
        }
    };
    if let Some(error) = capture.get("error").and_then(Value::as_str) {
        errors.push(format!("Fly consumer fixture {fixture_display}: {error}"));
    } else {
        let capture_path = normalize_path(capture.get("path"));
        record["capture"] = json!(capture_path);
        if capture_path.as_deref() != Some(FLY_FIXTURE_CAPTURE) {
            errors.push(format!(
                "Fly consumer fixture {fixture_display} must capture the full source tree ({FLY_FIXTURE_CAPTURE}), found {}",
                py_repr(record.get("capture").unwrap())
            ));
        }
    }
    // The fixture may either carry its own captured pin (legacy/test fixtures)
    // or delegate input resolution to the root lock by omitting it.
    let identity = match nodes.get(NIXTEST_PIN).map(pin_identity).unwrap_or(None) {
        Some(identity) => identity,
        None => root_pin.clone(),
    };
    record["identity"] = identity.clone();
    if identity != root_pin {
        errors.push(format!(
            "Fly consumer fixture {fixture_display} {NIXTEST_PIN} pin drift: capture ({}) does not match root ({})",
            describe_identity(Some(&identity)),
            describe_identity(Some(&root_pin))
        ));
    }
    (Some(record), errors)
}

fn area_lock_edges(
    area_id: &str,
    lock: &Value,
    area_ids: &[String],
) -> (BTreeSet<String>, Vec<String>) {
    let mut deps = BTreeSet::new();
    let mut errors = Vec::new();
    let root = lock.get("root").and_then(Value::as_str).unwrap_or("root");
    let known: HashSet<&String> = area_ids.iter().collect();
    let mut names: Vec<String> = direct_inputs(lock).keys().cloned().collect();
    names.sort();
    for input_name in names {
        let result = resolve_input(lock, root, &input_name);
        if result.get("error").is_some() || !py_truthy(result.get("local").unwrap_or(&Value::Null))
        {
            continue;
        }
        let raw = result.get("path").cloned().unwrap_or(Value::Null);
        let path = match normalize_path(Some(&raw)) {
            Some(path) => path,
            None => continue,
        };
        if raw.as_str().map(is_absolute_posix).unwrap_or(false) {
            errors.push(format!(
                "area '{area_id}': input '{input_name}' has absolute local path '{}'; local inputs must stay inside the area tree or point at '../<registered-area>'",
                raw.as_str().unwrap()
            ));
            continue;
        }
        if path == "." || !path.starts_with("..") {
            continue;
        }
        if path == ".." || path == "../.." || path.starts_with("../../") {
            errors.push(format!(
                "area '{area_id}': input '{input_name}' depends on root ({path}); reversed area->root edge"
            ));
            continue;
        }
        let parts: Vec<&str> = path.split('/').collect();
        if parts.len() == 2 && known.contains(&parts[1].to_string()) {
            deps.insert(parts[1].to_string());
        } else {
            errors.push(format!(
                "area '{area_id}': input '{input_name}' points to '{path}', which is not a registered area"
            ));
        }
    }
    (deps, errors)
}

fn composed_area_edges(
    area_id: &str,
    lock: &Value,
    node_name: &str,
    registered: &Map<String, Value>,
) -> (BTreeSet<String>, Vec<String>) {
    let mut deps = BTreeSet::new();
    let mut errors = Vec::new();
    let empty = Map::new();
    let nodes = get_obj(lock, "nodes").unwrap_or(&empty);
    let node = nodes
        .get(node_name)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let empty_inputs = Map::new();
    let inputs = node
        .get("inputs")
        .and_then(Value::as_object)
        .unwrap_or(&empty_inputs);
    let mut names: Vec<&String> = inputs.keys().collect();
    names.sort();
    for input_name in names {
        if !input_name.starts_with(AREA_PREFIX) {
            continue;
        }
        let dep = &input_name[AREA_PREFIX.len()..];
        let result = resolve_input(lock, node_name, input_name);
        if result.get("error").is_some() {
            continue;
        }
        if !py_truthy(result.get("local").unwrap_or(&Value::Null)) {
            errors.push(format!(
                "area '{area_id}': dependency input '{input_name}' is not a local path edge"
            ));
            continue;
        }
        let path = normalize_path(result.get("path"));
        let expected = format!("flakes/{dep}");
        if path.as_deref() != Some(expected.as_str()) {
            let rendered = match &path {
                Some(path) => py_repr_str(path),
                None => "None".to_string(),
            };
            errors.push(format!(
                "area '{area_id}': input '{input_name}' points to {rendered}, expected '{expected}'"
            ));
        }
        if !registered.contains_key(dep) {
            errors.push(format!(
                "area '{area_id}': dependency '{dep}' is not a registered production area"
            ));
        }
        deps.insert(dep.to_string());
    }
    (deps, errors)
}

fn dag_errors(edges: &BTreeMap<String, BTreeSet<String>>, dag: Option<&Value>) -> Vec<String> {
    let mut errors = Vec::new();
    let declared = dag.and_then(Value::as_object);
    for (owner, deps) in edges {
        let allowed: HashSet<String> = declared
            .and_then(|map| map.get(owner))
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        for dep in deps {
            if allowed.contains(dep) {
                continue;
            }
            let reverse: HashSet<String> = declared
                .and_then(|map| map.get(dep))
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            if reverse.contains(owner) {
                errors.push(format!(
                    "area '{owner}' depends on '{dep}', which reverses the declared DAG ('{dep}' -> '{owner}' is declared)"
                ));
            } else {
                errors.push(format!(
                    "area '{owner}' depends on '{dep}', which is not a declared sibling dependency"
                ));
            }
        }
    }
    errors
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    let chars: Vec<char> = value.chars().collect();
    if chars.len() >= 2
        && chars[0] == chars[chars.len() - 1]
        && (chars[0] == '\'' || chars[0] == '"')
    {
        chars[1..chars.len() - 1].iter().collect()
    } else {
        value.to_string()
    }
}

#[derive(Default)]
struct DependabotEntry {
    ecosystem: String,
    directories: Vec<String>,
    directory: Option<String>,
    cooldown: HashMap<String, String>,
}

fn parse_dependabot_entries(text: &str) -> Vec<DependabotEntry> {
    let mut entries: Vec<DependabotEntry> = Vec::new();
    let mut section: Option<String> = None;
    let mut in_entry = false;
    for raw in text.lines() {
        if raw.trim().is_empty() || raw.trim_start().starts_with('#') {
            continue;
        }
        let trimmed_start = raw.trim_start();
        let indent = raw.chars().count() - trimmed_start.chars().count();
        let line = raw.trim();
        if let Some(item) = line.strip_prefix("- ") {
            let item = item.trim();
            if indent == 2 && item.starts_with("package-ecosystem:") {
                let value = item.splitn(2, ':').nth(1).unwrap_or("");
                entries.push(DependabotEntry {
                    ecosystem: unquote(value),
                    ..Default::default()
                });
                in_entry = true;
                section = None;
            } else if indent == 6 && section.as_deref() == Some("directories") && in_entry {
                if let Some(entry) = entries.last_mut() {
                    entry.directories.push(unquote(item));
                }
            }
            continue;
        }
        if !in_entry {
            continue;
        }
        let (key, value) = match line.split_once(':') {
            Some((key, value)) => (key.trim().to_string(), unquote(value)),
            None => (line.trim().to_string(), String::new()),
        };
        if indent == 4 {
            if !value.is_empty() {
                if key == "directory" && entries.last().is_some() {
                    entries.last_mut().unwrap().directory = Some(value);
                }
                section = None;
            } else {
                section = Some(key);
            }
        } else if indent == 6 && section.as_deref() == Some("cooldown") {
            if let Some(entry) = entries.last_mut() {
                entry.cooldown.insert(key, value);
            }
        }
    }
    entries
}

fn normalize_directory(value: Option<&str>) -> String {
    let value = value.unwrap_or("").trim();
    if value.is_empty() {
        return String::new();
    }
    let value = if value.starts_with('/') {
        value.to_string()
    } else {
        format!("/{value}")
    };
    if value == "/" {
        value
    } else {
        value.trim_end_matches('/').to_string()
    }
}

fn directory_coverage_errors(
    wanted: &[(String, String)],
    dependabot_text: &str,
    cooldown_days: i64,
) -> Vec<String> {
    let entries: Vec<DependabotEntry> = parse_dependabot_entries(dependabot_text)
        .into_iter()
        .filter(|entry| entry.ecosystem == "nix")
        .collect();
    let mut sorted: Vec<&(String, String)> = wanted.iter().collect();
    sorted.sort();
    let mut errors = Vec::new();
    for (label, directory) in sorted {
        let mut found: Option<&DependabotEntry> = None;
        for candidate in &entries {
            let mut covered: HashSet<String> = candidate
                .directories
                .iter()
                .map(|value| normalize_directory(Some(value)))
                .collect();
            if let Some(single) = &candidate.directory {
                if !single.is_empty() {
                    covered.insert(normalize_directory(Some(single)));
                }
            }
            if covered.contains(directory.as_str()) {
                found = Some(candidate);
                break;
            }
        }
        let entry = match found {
            Some(entry) => entry,
            None => {
                errors.push(format!(
                    "{label}: {directory} is not covered by a Dependabot nix entry"
                ));
                continue;
            }
        };
        let days = entry.cooldown.get("default-days");
        let days = match days {
            Some(value) => value,
            None => {
                errors.push(format!(
                    "{label}: Dependabot nix entry for {directory} has no cooldown; expected at least {cooldown_days} days"
                ));
                continue;
            }
        };
        let parsed = days.trim().parse::<i64>();
        let parsed = match parsed {
            Ok(value) => value,
            Err(_) => {
                errors.push(format!(
                    "{label}: Dependabot nix entry for {directory} has non-numeric cooldown {}",
                    py_repr(&Value::String(days.clone()))
                ));
                continue;
            }
        };
        if parsed < cooldown_days {
            errors.push(format!(
                "{label}: Dependabot nix entry for {directory} cools down for {parsed} days, expected at least {cooldown_days} days"
            ));
        }
    }
    errors
}

fn manifest_coverage_errors(area_ids: &[String], dependabot_text: &str) -> Vec<String> {
    let wanted: Vec<(String, String)> = area_ids
        .iter()
        .map(|area_id| (format!("area '{area_id}'"), format!("/flakes/{area_id}")))
        .collect();
    directory_coverage_errors(&wanted, dependabot_text, COOLDOWN_DAYS)
}

fn area_directories(root: &Path) -> Vec<PathBuf> {
    let base = root.join("flakes");
    if !base.is_dir() {
        return Vec::new();
    }
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&base)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.is_dir() && path.join("area.json").is_file())
                .collect()
        })
        .unwrap_or_default();
    paths.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    paths
}

fn lock_directories(root: &Path) -> Vec<PathBuf> {
    let base = root.join("flakes");
    if !base.is_dir() {
        return Vec::new();
    }
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&base)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.join("flake.lock").exists())
                .collect()
        })
        .unwrap_or_default();
    paths.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    paths
}

fn collect_lock_dirs(base: &Path, current: &Path, out: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(current) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    if current.join("flake.lock").exists() && current.join("flake.nix").is_file() {
        out.push(current.to_path_buf());
    }
    let mut children: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    children.sort();
    for child in children {
        if child != base {
            collect_lock_dirs(base, &child, out);
        }
    }
}

fn lock_manifest_directories(root: &Path) -> Vec<PathBuf> {
    let base = root.join("flakes");
    if !base.is_dir() {
        return Vec::new();
    }
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut children: Vec<PathBuf> = std::fs::read_dir(&base)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect()
        })
        .unwrap_or_default();
    children.sort();
    for child in children {
        collect_lock_dirs(&base, &child, &mut dirs);
    }
    dirs.sort_by(|a, b| {
        let ra = a
            .strip_prefix(&base)
            .unwrap_or(a)
            .to_string_lossy()
            .replace('\\', "/");
        let rb = b
            .strip_prefix(&base)
            .unwrap_or(b)
            .to_string_lossy()
            .replace('\\', "/");
        ra.cmp(&rb)
    });
    dirs
}

fn system_list_from(manifest: &Value) -> Vec<String> {
    manifest
        .get("systems")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|value| value.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
fn matrix_rows(
    root: &str,
    checks: &Value,
    dag: Option<&Value>,
    systems: &[String],
    runners: Option<&Value>,
    lanes: Option<&Value>,
    exceptions: Option<&Value>,
    policy: Option<&Value>,
) -> Value {
    let validation = validate_repo(root, Some(checks), dag, systems, None, None);
    let mut failures: Vec<String> = validation["failures"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let default_runners: Map<String, Value> = DEFAULT_RUNNERS
        .iter()
        .map(|(system, runner)| (system.to_string(), json!(runner)))
        .collect();
    let runner_map: Map<String, Value> = match runners {
        None => default_runners,
        Some(value) => value
            .as_object()
            .cloned()
            .unwrap_or_else(|| default_runners.clone()),
    };
    let exception_map: Map<String, Value> = match exceptions {
        None => Map::new(),
        Some(value) => value.as_object().cloned().unwrap_or_default(),
    };
    let lane_map: Map<String, Value> = lanes
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut rows: Vec<Value> = Vec::new();
    let mut exceptions_out: Vec<Value> = Vec::new();
    let mut omissions: Vec<Value> = Vec::new();
    let mut conditional: Vec<Value> = Vec::new();
    let mut areas: BTreeMap<String, Value> = BTreeMap::new();
    for area in validation["areas"].as_array().cloned().unwrap_or_default() {
        if let Some(id) = area.get("id").and_then(Value::as_str) {
            areas.insert(id.to_string(), area);
        }
    }
    if areas.is_empty() {
        failures
            .push("no registered areas have a CI matrix row; refusing an empty matrix".to_string());
    }
    if let Some(checks_map) = checks.as_object() {
        let mut unknown: Vec<&String> = checks_map
            .keys()
            .filter(|key| !areas.contains_key(key.as_str()))
            .collect();
        unknown.sort();
        for name in unknown {
            failures.push(format!("checks inventory names unknown area '{name}'"));
        }
    }
    let validation_areas: Vec<Value> = validation["areas"].as_array().cloned().unwrap_or_default();
    let (policy_errors, policy_map) =
        validate_policy(policy, &validation_areas, Some(checks), systems);
    if policy.is_some() {
        failures.extend(policy_errors);
    }
    let checks_map = checks.as_object();
    for area_id in areas.keys() {
        let empty = Map::new();
        let area_checks: Map<String, Value> = checks_map
            .and_then(|map| map.get(area_id))
            .map(|value| match value.as_object() {
                Some(map) => map.clone(),
                None => {
                    failures.push(format!(
                        "area '{area_id}': checks inventory is not an object"
                    ));
                    empty.clone()
                }
            })
            .unwrap_or_default();
        if checks_map
            .and_then(|map| map.get(area_id))
            .map(|value| !value.is_object())
            .unwrap_or(false)
        {
            continue;
        }
        let area_systems = system_list_from(&areas[area_id]);
        for system in systems {
            if !area_systems.iter().any(|value| value == system) {
                continue;
            }
            let names: Vec<String> = match area_checks.get(system) {
                Some(Value::Array(items)) if !items.is_empty() => {
                    if items
                        .iter()
                        .any(|name| name.as_str().map(|s| s.is_empty()).unwrap_or(true))
                    {
                        failures.push(format!(
                            "area '{area_id}': system '{system}' has an empty or non-string check name"
                        ));
                        continue;
                    }
                    items
                        .iter()
                        .filter_map(|name| name.as_str().map(str::to_string))
                        .collect()
                }
                _ => {
                    failures.push(format!(
                        "area '{area_id}': system '{system}' has no eligible shards in the checks inventory"
                    ));
                    continue;
                }
            };
            let system_disposition = policy_map["systems"]
                .get(area_id)
                .and_then(|value| value.get(system))
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if system_disposition.get("run") == Some(&Value::Bool(false)) {
                let mut sorted_names = names.clone();
                sorted_names.sort();
                omissions.push(json!({
                    "area": area_id,
                    "system": system,
                    "kind": "system",
                    "checks": sorted_names,
                    "coverage": system_disposition.get("coverage").cloned().unwrap_or(Value::Null),
                    "reason": system_disposition.get("reason").cloned().unwrap_or(Value::Null),
                }));
                continue;
            }
            let check_dispositions = policy_map["checks"]
                .get(area_id)
                .and_then(|value| value.get(system))
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let mut sorted_names = names.clone();
            sorted_names.sort();
            let mut kept: Vec<String> = Vec::new();
            for name in sorted_names {
                let disposition = check_dispositions
                    .get(&name)
                    .and_then(Value::as_object)
                    .cloned();
                let omitted = disposition
                    .as_ref()
                    .and_then(|map| map.get("run"))
                    .map(|value| *value == Value::Bool(false))
                    .unwrap_or(false);
                if omitted {
                    let triggers = disposition
                        .as_ref()
                        .and_then(|map| map.get("triggers"))
                        .cloned()
                        .unwrap_or(Value::Null);
                    if py_truthy(&triggers) {
                        conditional.push(json!({
                            "area": area_id,
                            "system": system,
                            "check": name,
                            "triggers": triggers,
                            "coverage": disposition.as_ref().and_then(|map| map.get("coverage")).cloned().unwrap_or(Value::Null),
                            "reason": disposition.as_ref().and_then(|map| map.get("reason")).cloned().unwrap_or(Value::Null),
                        }));
                        kept.push(name);
                    } else {
                        omissions.push(json!({
                            "area": area_id,
                            "system": system,
                            "kind": "check",
                            "checks": [name],
                            "coverage": disposition.as_ref().and_then(|map| map.get("coverage")).cloned().unwrap_or(Value::Null),
                            "reason": disposition.as_ref().and_then(|map| map.get("reason")).cloned().unwrap_or(Value::Null),
                        }));
                    }
                } else {
                    kept.push(name);
                }
            }
            if kept.is_empty() {
                failures.push(format!(
                    "area '{area_id}': system '{system}' has no scheduled checks after policy"
                ));
                continue;
            }
            let runner = runner_map
                .get(system)
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_string);
            if runner.is_none() && exception_map.contains_key(system) {
                exceptions_out.push(json!({
                    "area": area_id,
                    "system": system,
                    "reason": exception_map.get(system).cloned().unwrap_or(Value::Null),
                }));
                continue;
            }
            let runner = match runner {
                Some(runner) => runner,
                None => {
                    failures.push(format!(
                        "area '{area_id}': system '{system}' has no runner mapping; add a native runner or a named builder exception"
                    ));
                    continue;
                }
            };
            let lane = lane_map
                .get(area_id)
                .and_then(Value::as_str)
                .unwrap_or(MATRIX_LANE)
                .to_string();
            rows.push(json!({
                "area": area_id,
                "system": system,
                "runner": runner,
                "lane": lane,
                "flake": format!("./flakes/{area_id}"),
                "checks": kept,
            }));
        }
    }
    if rows.is_empty() && failures.is_empty() {
        failures.push("no eligible CI area shards; refusing an empty matrix".to_string());
    }
    let checked = json!({
        "areas": areas.len(),
        "rows": rows.len(),
        "shards": rows.iter().map(|row| row["checks"].as_array().map(|items| items.len()).unwrap_or(0)).sum::<usize>(),
        "omissions": omissions.len(),
        "conditional": conditional.len(),
    });
    let status = if failures.is_empty() { "pass" } else { "fail" };
    let area_names: Vec<String> = areas.keys().cloned().collect();
    json!({
        "schemaVersion": SCHEMA_VERSION,
        "status": status,
        "areas": area_names,
        "include": if failures.is_empty() { rows } else { Vec::<Value>::new() },
        "exceptions": exceptions_out,
        "policy": {"omissions": omissions, "conditional": conditional},
        "failures": failures,
        "checked": checked,
    })
}

fn matrix_output(report: &Value) -> Value {
    json!({"include": report.get("include").cloned().unwrap_or(json!([]))})
}

fn filter_matrix_report(report: &Value, areas: &[String]) -> Result<Value, String> {
    let wanted: HashSet<String> = areas
        .iter()
        .filter(|area| !area.is_empty())
        .cloned()
        .collect();
    let include = report
        .get("include")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let known: HashSet<String> = include
        .iter()
        .filter_map(|row| row.get("area").and_then(Value::as_str).map(str::to_string))
        .collect();
    let mut unknown: Vec<String> = wanted.difference(&known).cloned().collect();
    unknown.sort();
    if !unknown.is_empty() {
        return Err(format!("unknown area(s): {}", unknown.join(", ")));
    }
    let mut filtered = report.clone();
    let kept: Vec<Value> = include
        .into_iter()
        .filter(|row| {
            row.get("area")
                .and_then(Value::as_str)
                .map(|area| wanted.contains(area))
                .unwrap_or(false)
        })
        .collect();
    let count = kept.len();
    filtered["include"] = Value::Array(kept);
    let mut sorted_wanted: Vec<String> = wanted.into_iter().collect();
    sorted_wanted.sort();
    filtered["selection"] = json!({"areas": sorted_wanted, "rows": count});
    Ok(filtered)
}

fn finish_report(
    root: &Path,
    systems: &[String],
    areas: Vec<Value>,
    failures: Vec<String>,
    checked: Value,
    fly_fixture: Option<Value>,
) -> Value {
    json!({
        "schemaVersion": SCHEMA_VERSION,
        "status": if failures.is_empty() { "pass" } else { "fail" },
        "root": path_display(root),
        "systems": systems,
        "areas": areas,
        "flyFixture": fly_fixture.unwrap_or(Value::Null),
        "checked": checked,
        "failures": failures,
    })
}

fn validate_repo(
    root_arg: &str,
    checks: Option<&Value>,
    dag: Option<&Value>,
    systems: &[String],
    dependabot: Option<&str>,
    policy: Option<&Value>,
) -> Value {
    let root = PathBuf::from(root_arg);
    let empty_checked = json!({"areas": 0, "registered": 0, "manifests": 0, "locks": 0});
    let mut failures: Vec<String> = Vec::new();
    let root_lock_path = root.join("flake.lock");
    if !root_lock_path.is_file() {
        return finish_report(
            &root,
            systems,
            Vec::new(),
            vec!["root flake.lock is missing".to_string()],
            empty_checked,
            None,
        );
    }
    let root_lock = match read_json(&root_lock_path) {
        Ok(value) => value,
        Err(error) => {
            return finish_report(
                &root,
                systems,
                Vec::new(),
                vec![format!("root flake.lock is unreadable: {error}")],
                empty_checked,
                None,
            )
        }
    };
    failures.extend(graph_errors(&root_lock, "root flake.lock"));
    let (registered, registration_errors) = registered_area_inputs(&root_lock);
    failures.extend(registration_errors);
    let manifests: BTreeMap<String, PathBuf> = area_directories(&root)
        .into_iter()
        .filter_map(|path| {
            path.file_name()
                .map(|name| (name.to_string_lossy().to_string(), path.join("area.json")))
        })
        .collect();
    let locked: BTreeMap<String, PathBuf> = lock_directories(&root)
        .into_iter()
        .filter_map(|path| {
            path.file_name()
                .map(|name| (name.to_string_lossy().to_string(), path.clone()))
        })
        .collect();
    let mut area_ids: BTreeSet<String> = BTreeSet::new();
    area_ids.extend(registered.keys().cloned());
    area_ids.extend(manifests.keys().cloned());
    area_ids.extend(locked.keys().cloned());
    let area_id_list: Vec<String> = area_ids.iter().cloned().collect();
    let mut areas: Vec<Value> = Vec::new();
    let mut edges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut manifest_count = 0usize;
    let mut lock_count = 0usize;
    for area_id in &area_id_list {
        let area_dir = root.join("flakes").join(area_id);
        let mut area_report = json!({
            "id": area_id,
            "registered": registered.contains_key(area_id),
            "manifest": manifests.contains_key(area_id),
            "lock": false,
            "systems": [],
            "dependencies": [],
            "nixtest": Value::Null,
        });
        let mut manifest: Option<Value> = None;
        if let Some(manifest_path) = manifests.get(area_id) {
            manifest_count += 1;
            match read_json(manifest_path) {
                Ok(value) => manifest = Some(value),
                Err(error) => failures.push(format!(
                    "area '{area_id}': area.json is unreadable: {error}"
                )),
            }
        } else if registered.contains_key(area_id) || locked.contains_key(area_id) {
            failures.push(format!(
                "production area '{area_id}' has no flakes/{area_id}/area.json manifest"
            ));
            if !registered.contains_key(area_id) {
                failures.push(format!(
                    "area '{area_id}' is an unregistered production area; root flake.lock must register input '{AREA_PREFIX}{area_id}'"
                ));
            }
        }
        if let Some(manifest_value) = &manifest {
            if manifest_value
                .get("systems")
                .map(Value::is_array)
                .unwrap_or(false)
            {
                area_report["systems"] = json!(system_list_from(manifest_value));
            }
            let area_checks = checks
                .and_then(|checks| checks.as_object())
                .and_then(|map| map.get(area_id));
            failures.extend(validate_area_manifest(
                area_id,
                manifest_value,
                area_checks,
                &registered,
                systems,
            ));
        }
        let flake_nix = area_dir.join("flake.nix");
        let flake_lock = area_dir.join("flake.lock");
        if !flake_nix.is_file() {
            failures.push(format!(
                "area '{area_id}': flakes/{area_id}/flake.nix is missing (Dependabot nix manifest)"
            ));
        }
        if !flake_lock.is_file() {
            failures.push(format!(
                "area '{area_id}': flakes/{area_id}/flake.lock is missing (locked area manifest)"
            ));
        } else {
            lock_count += 1;
            area_report["lock"] = json!(true);
            match read_json(&flake_lock) {
                Err(error) => failures.push(format!(
                    "area '{area_id}': flake.lock is unreadable: {error}"
                )),
                Ok(area_lock) => {
                    failures.extend(graph_errors(
                        &area_lock,
                        &format!("area '{area_id}' flake.lock"),
                    ));
                    failures.extend(shared_pin_errors(area_id, &area_lock, &root_lock));
                    failures.extend(rev_pinned_shared_pin_errors(
                        area_id, &area_lock, &root_lock,
                    ));
                    area_report["nixtest"] = match nixtest_identity(&area_lock) {
                        Some(identity) => identity,
                        None => Value::Null,
                    };
                    if let Some(info) = registered.get(area_id) {
                        if let Some(node_name) = info.get("node").and_then(Value::as_str) {
                            failures.extend(nixtest_pin_errors(
                                area_id, &area_lock, &root_lock, node_name,
                            ));
                        }
                    }
                    let (deps, edge_errors) = area_lock_edges(area_id, &area_lock, &area_id_list);
                    failures.extend(edge_errors);
                    edges.entry(area_id.clone()).or_default().extend(deps);
                }
            }
        }
        areas.push(area_report);
    }
    let registered_pairs: BTreeMap<String, Value> = registered
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    for (area_id, info) in &registered_pairs {
        let node_name = match info.get("node").and_then(Value::as_str) {
            Some(node_name) => node_name,
            None => continue,
        };
        let (deps, edge_errors) = composed_area_edges(area_id, &root_lock, node_name, &registered);
        failures.extend(edge_errors);
        edges.entry(area_id.clone()).or_default().extend(deps);
        failures.extend(composed_shared_pin_errors(area_id, &root_lock, node_name));
    }
    let (fly_fixture, fly_fixture_errors) = fly_fixture_pin(&root, &root_lock);
    failures.extend(fly_fixture_errors);
    if !edges.is_empty() && dag.is_none() {
        failures.push(
            "area dependency declarations are missing; pass --dag once areas exist (task 11 supplies the CI matrix inventory)"
                .to_string(),
        );
    }
    failures.extend(dag_errors(&edges, dag));
    let areas_root = root.join("flakes");
    let lock_fixture_dirs: Vec<PathBuf> = lock_manifest_directories(&root)
        .into_iter()
        .filter(|path| {
            path.parent()
                .map(|parent| parent != areas_root)
                .unwrap_or(true)
        })
        .collect();
    let lock_fixtures: Vec<(String, String)> = lock_fixture_dirs
        .iter()
        .map(|path| {
            let rel = format!("/{}", rel_posix(&root, path));
            (format!("lock fixture '{rel}'"), rel)
        })
        .collect();
    if !area_id_list.is_empty() || !lock_fixtures.is_empty() {
        let dependabot_path = match dependabot {
            Some(path) => PathBuf::from(path),
            None => root.join(".github").join("dependabot.yml"),
        };
        let dependabot_display = path_display(&dependabot_path);
        if !dependabot_path.is_file() {
            for area_id in &area_id_list {
                failures.push(format!(
                    "area '{area_id}': {dependabot_display} is missing; no Dependabot nix coverage"
                ));
            }
            for (label, _) in &lock_fixtures {
                failures.push(format!(
                    "{label}: {dependabot_display} is missing; no Dependabot nix coverage"
                ));
            }
        } else {
            match std::fs::read_to_string(&dependabot_path) {
                Err(error) => failures.push(format!("{dependabot_display} is unreadable: {error}")),
                Ok(text) => {
                    failures.extend(manifest_coverage_errors(&area_id_list, &text));
                    failures.extend(directory_coverage_errors(
                        &lock_fixtures,
                        &text,
                        COOLDOWN_DAYS,
                    ));
                }
            }
        }
    }
    for area_report in &mut areas {
        let id = area_report["id"].as_str().unwrap_or("").to_string();
        let deps: Vec<Value> = edges
            .get(&id)
            .map(|deps| deps.iter().cloned().map(Value::String).collect())
            .unwrap_or_default();
        area_report["dependencies"] = Value::Array(deps);
    }
    if let Some(policy_value) = policy {
        let (policy_errors, _) = validate_policy(Some(policy_value), &areas, checks, systems);
        failures.extend(policy_errors);
    }
    let checked = json!({
        "areas": area_id_list.len(),
        "registered": registered.len(),
        "manifests": manifest_count,
        "locks": lock_count,
    });
    finish_report(&root, systems, areas, failures, checked, fly_fixture)
}

fn render(report: &Value) -> String {
    let mut lines: Vec<String> = Vec::new();
    let status = report["status"].as_str().unwrap_or("fail").to_uppercase();
    lines.push(format!("flake-scope validate: {status}"));
    lines.push(format!(
        "  root: {}",
        py_display(report.get("root").unwrap_or(&Value::Null))
    ));
    let checked = &report["checked"];
    lines.push(format!(
        "  areas: {} (registered={}, manifests={}, locks={})",
        py_display(&checked["areas"]),
        py_display(&checked["registered"]),
        py_display(&checked["manifests"]),
        py_display(&checked["locks"]),
    ));
    for area in report["areas"].as_array().cloned().unwrap_or_default() {
        let systems: Vec<String> = area["systems"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let dependencies: Vec<String> = area["dependencies"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let render_list = |items: &[String]| {
            if items.is_empty() {
                "-".to_string()
            } else {
                items.join(",")
            }
        };
        let mut line = format!(
            "  area {}: systems={} dependencies={}",
            py_display(&area["id"]),
            render_list(&systems),
            render_list(&dependencies)
        );
        if let Some(identity) = area.get("nixtest").filter(|value| py_truthy(value)) {
            line.push_str(&format!(" nixtest={}", describe_identity(Some(identity))));
        }
        lines.push(line);
    }
    if let Some(fixture) = report.get("flyFixture").filter(|value| py_truthy(value)) {
        lines.push(format!(
            "  fly fixture {}: capture={} nixtest={}",
            py_display(&fixture["path"]),
            py_display(&fixture["capture"]),
            describe_identity(fixture.get("identity")),
        ));
    }
    for failure in report["failures"].as_array().cloned().unwrap_or_default() {
        lines.push(format!("  FAIL {}", py_display(&failure)));
    }
    lines.join("\n")
}

fn parse_systems(value: &str) -> Vec<String> {
    let systems: Vec<String> = value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect();
    if systems.is_empty() {
        ROOT_SYSTEMS.iter().map(|s| s.to_string()).collect()
    } else {
        systems
    }
}

fn write_output(path: &str, report: &Value) {
    let text = format!("{}\n", pretty(report));
    if let Err(error) = std::fs::write(path, text) {
        eprintln!("flake-scope: cannot write {path}: {error}");
    }
}

pub fn main(argv: &[String]) -> i32 {
    let mut reader = ArgReader::new(argv);
    let command = match reader.next() {
        Some(Arg::Positional(value)) => value,
        _ => {
            eprintln!("usage: flake-scope <validate|matrix> [options]");
            return 2;
        }
    };
    match command.as_str() {
        "validate" => run_validate(&mut reader),
        "matrix" => run_matrix(&mut reader),
        other => {
            eprintln!("flake-scope: unknown command '{other}'");
            2
        }
    }
}

fn run_validate(reader: &mut ArgReader) -> i32 {
    let mut root = ".".to_string();
    let mut checks_path: Option<String> = None;
    let mut dag_path: Option<String> = None;
    let mut systems_arg = ROOT_SYSTEMS.join(",");
    let mut dependabot: Option<String> = None;
    let mut policy_path: Option<String> = None;
    let mut json_flag = false;
    let mut output: Option<String> = None;
    while let Some(arg) = reader.next() {
        match arg {
            Arg::Flag(flag) => match flag.as_str() {
                "--root" => match reader.value("--root") {
                    Ok(value) => root = value,
                    Err(error) => {
                        eprintln!("flake-scope validate: {error}");
                        return 2;
                    }
                },
                "--checks" => checks_path = reader.value("--checks").ok(),
                "--dag" => dag_path = reader.value("--dag").ok(),
                "--systems" => match reader.value("--systems") {
                    Ok(value) => systems_arg = value,
                    Err(error) => {
                        eprintln!("flake-scope validate: {error}");
                        return 2;
                    }
                },
                "--dependabot" => dependabot = reader.value("--dependabot").ok(),
                "--policy" => policy_path = reader.value("--policy").ok(),
                "--json" => json_flag = true,
                "--output" => output = reader.value("--output").ok(),
                other => {
                    eprintln!("flake-scope validate: unknown option {other}");
                    return 2;
                }
            },
            Arg::Positional(value) => {
                eprintln!("flake-scope validate: unexpected argument '{value}'");
                return 2;
            }
        }
    }
    let policy = match policy_path {
        Some(path) => match read_inventory(&path, "--policy") {
            Ok(value) => Some(value),
            Err(error) => {
                eprintln!("flake-scope validate: cannot load policy: {error}");
                return 1;
            }
        },
        None => None,
    };
    let checks = match checks_path {
        Some(path) => match read_json(Path::new(&path)) {
            Ok(value) => Some(value),
            Err(error) => {
                eprintln!("flake-scope validate: cannot load --checks {path}: {error}");
                return 1;
            }
        },
        None => None,
    };
    let dag = match dag_path {
        Some(path) => match read_json(Path::new(&path)) {
            Ok(value) => Some(value),
            Err(error) => {
                eprintln!("flake-scope validate: cannot load --dag {path}: {error}");
                return 1;
            }
        },
        None => None,
    };
    let systems = parse_systems(&systems_arg);
    let report = validate_repo(
        &root,
        checks.as_ref(),
        dag.as_ref(),
        &systems,
        dependabot.as_deref(),
        policy.as_ref(),
    );
    if let Some(path) = &output {
        write_output(path, &report);
    }
    if json_flag {
        println!("{}", pretty(&report));
    } else {
        println!("{}", render(&report));
    }
    if report["status"].as_str() == Some("pass") {
        0
    } else {
        1
    }
}

fn run_matrix(reader: &mut ArgReader) -> i32 {
    let mut root = ".".to_string();
    let mut checks_path = "".to_string();
    let mut dag_path = "".to_string();
    let mut systems_arg = ROOT_SYSTEMS.join(",");
    let mut runners_path: Option<String> = None;
    let mut lanes_path: Option<String> = None;
    let mut exceptions_path: Option<String> = None;
    let mut policy_path: Option<String> = None;
    let mut areas_arg: Option<String> = None;
    let mut json_flag = false;
    let mut output: Option<String> = None;
    while let Some(arg) = reader.next() {
        match arg {
            Arg::Flag(flag) => match flag.as_str() {
                "--root" => root = reader.value("--root").unwrap_or_default(),
                "--checks" => checks_path = reader.value("--checks").unwrap_or_default(),
                "--dag" => dag_path = reader.value("--dag").unwrap_or_default(),
                "--systems" => systems_arg = reader.value("--systems").unwrap_or_default(),
                "--runners" => runners_path = reader.value("--runners").ok(),
                "--lanes" => lanes_path = reader.value("--lanes").ok(),
                "--exceptions" => exceptions_path = reader.value("--exceptions").ok(),
                "--policy" => policy_path = reader.value("--policy").ok(),
                "--areas" => areas_arg = reader.value("--areas").ok(),
                "--json" => json_flag = true,
                "--output" => output = reader.value("--output").ok(),
                other => {
                    eprintln!("flake-scope matrix: unknown option {other}");
                    return 2;
                }
            },
            Arg::Positional(value) => {
                eprintln!("flake-scope matrix: unexpected argument '{value}'");
                return 2;
            }
        }
    }
    let loaded = (|| -> Result<(Value, Value, Option<Value>), String> {
        let checks = read_inventory(&checks_path, "--checks")?;
        let dag = read_inventory(&dag_path, "--dag")?;
        let policy = match &policy_path {
            Some(path) => Some(read_inventory(path, "--policy")?),
            None => None,
        };
        Ok((checks, dag, policy))
    })();
    let (checks, dag, policy) = match loaded {
        Ok(values) => values,
        Err(error) => {
            eprintln!("flake-scope matrix: cannot load inventory: {error}");
            println!("{{\"include\": []}}");
            return 1;
        }
    };
    let runners = runners_path.and_then(|path| read_json(Path::new(&path)).ok());
    let lanes = lanes_path.and_then(|path| read_json(Path::new(&path)).ok());
    let exceptions = exceptions_path.and_then(|path| read_json(Path::new(&path)).ok());
    let systems = parse_systems(&systems_arg);
    let mut report = matrix_rows(
        &root,
        &checks,
        Some(&dag),
        &systems,
        runners.as_ref(),
        lanes.as_ref(),
        exceptions.as_ref(),
        policy.as_ref(),
    );
    if report["status"].as_str() == Some("pass") {
        if let Some(areas) = &areas_arg {
            let requested: Vec<String> = areas
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(str::to_string)
                .collect();
            match filter_matrix_report(&report, &requested) {
                Ok(filtered) => report = filtered,
                Err(error) => {
                    report = json!({
                        "schemaVersion": SCHEMA_VERSION,
                        "status": "fail",
                        "areas": [],
                        "include": [],
                        "exceptions": [],
                        "policy": {"omissions": [], "conditional": []},
                        "failures": [error],
                    });
                }
            }
        }
    }
    if let Some(path) = &output {
        write_output(path, &report);
    }
    if report["status"].as_str() != Some("pass") {
        for failure in report["failures"].as_array().cloned().unwrap_or_default() {
            eprintln!("flake-scope matrix: {}", py_display(&failure));
        }
        println!("{}", compact(&matrix_output(&report)));
        return 1;
    }
    for note in report["exceptions"].as_array().cloned().unwrap_or_default() {
        eprintln!(
            "flake-scope matrix: exception {}/{}: {}",
            py_display(&note["area"]),
            py_display(&note["system"]),
            py_display(&note["reason"])
        );
    }
    for note in report["policy"]["omissions"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        let detail = ["coverage", "reason"]
            .iter()
            .find_map(|key| {
                note.get(*key)
                    .filter(|value| py_truthy(value))
                    .map(py_display)
            })
            .unwrap_or_else(|| "omitted".to_string());
        eprintln!(
            "flake-scope matrix: policy omission {}/{} ({}): {}",
            py_display(&note["area"]),
            py_display(&note["system"]),
            py_display(&note["kind"]),
            detail
        );
    }
    if json_flag {
        println!("{}", pretty(&report));
    } else {
        println!("{}", compact(&matrix_output(&report)));
    }
    0
}
