//! Plan scoped Nix CI work from one immutable event checkout.

use crate::util::{
    compact, path_display, posix_parts, pretty, py_display, py_repr, py_repr_str, py_truthy,
    read_json, Arg, ArgReader,
};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

const SCHEMA_VERSION: i64 = 1;
const MAX_PLAN_BYTES: usize = 60_000;
const ZERO_SHA: &str = "0000000000000000000000000000000000000000";
const LANES: [&str; 4] = ["root", "excluded", "lima-config", "fly-shell"];
const ROOT_SYSTEMS: [&str; 2] = ["aarch64-darwin", "aarch64-linux"];
const DEFAULT_ROOT_SYSTEM: &str = "aarch64-darwin";
const COMPANION_PREFIX: &str = "nixtest-eval-";

fn lockfile_output_for(kind: &str) -> Option<&'static str> {
    match kind {
        "npm" => Some("npmDeps"),
        "go" => Some("goModules"),
        _ => None,
    }
}

fn root_system_value(entry: &Value) -> Value {
    entry
        .get("system")
        .cloned()
        .unwrap_or_else(|| json!(DEFAULT_ROOT_SYSTEM))
}

fn selector_companions(entry: &Value) -> Vec<Value> {
    match entry.as_object() {
        Some(map) => match map.get("companions") {
            Some(Value::Array(items)) => items.clone(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    }
}

fn root_companions(inventory: &Value, names: &[String]) -> Vec<Value> {
    let selectors = inventory
        .get("selectors")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut companions: Vec<Value> = Vec::new();
    let mut sorted: Vec<String> = names.to_vec();
    sorted.sort();
    for name in sorted {
        let entry = match selectors.get(&name) {
            Some(entry) if entry.is_object() => entry,
            _ => continue,
        };
        if entry.get("lane").and_then(Value::as_str) != Some("root") {
            continue;
        }
        for companion in selector_companions(entry) {
            if !companions.contains(&companion) {
                companions.push(companion);
            }
        }
    }
    companions
}

fn json_file(path: &str) -> Result<Value, String> {
    read_json(Path::new(path))
}

/// Python `fnmatch.fnmatchcase` for the glob subset the inventories use.
fn fnmatchcase(name: &str, pattern: &str) -> bool {
    let name: Vec<char> = name.chars().collect();
    let pattern: Vec<char> = pattern.chars().collect();
    fn inner(name: &[char], pattern: &[char]) -> bool {
        if pattern.is_empty() {
            return name.is_empty();
        }
        match pattern[0] {
            '*' => {
                let mut index = 0;
                while index <= name.len() {
                    if inner(&name[index..], &pattern[1..]) {
                        return true;
                    }
                    index += 1;
                }
                false
            }
            '?' => !name.is_empty() && inner(&name[1..], &pattern[1..]),
            '[' => {
                // Find the closing bracket.
                let mut end = 1;
                let negated = end < pattern.len() && (pattern[end] == '!' || pattern[end] == '^');
                if negated {
                    end += 1;
                }
                if end < pattern.len() && pattern[end] == ']' {
                    end += 1;
                }
                let start = end;
                while end < pattern.len() && pattern[end] != ']' {
                    end += 1;
                }
                if end >= pattern.len() {
                    return !name.is_empty() && name[0] == '[' && inner(&name[1..], &pattern[1..]);
                }
                if name.is_empty() {
                    return false;
                }
                let mut matched = false;
                let mut cursor = 1 + if negated { 1 } else { 0 };
                while cursor < end {
                    if cursor + 2 < end && pattern[cursor + 1] == '-' {
                        if pattern[cursor] <= name[0] && name[0] <= pattern[cursor + 2] {
                            matched = true;
                        }
                        cursor += 3;
                    } else {
                        if pattern[cursor] == name[0] {
                            matched = true;
                        }
                        cursor += 1;
                    }
                }
                let _ = start;
                if matched != negated {
                    inner(&name[1..], &pattern[end + 1..])
                } else {
                    false
                }
            }
            ch => !name.is_empty() && name[0] == ch && inner(&name[1..], &pattern[1..]),
        }
    }
    inner(&name, &pattern)
}

fn matches(path: &str, pattern: &str) -> bool {
    let path = path.strip_prefix("./").unwrap_or(path);
    if fnmatchcase(path, pattern) {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix("/**") {
        return path == prefix || path.starts_with(&format!("{prefix}/"));
    }
    false
}

fn fullmatch(pattern: &str, value: &str) -> bool {
    Regex::new(&format!("^(?:{pattern})$"))
        .map(|regex| regex.is_match(value))
        .unwrap_or(false)
}

fn validate_lockfile_inventory(inventory: &Value) -> Vec<String> {
    let mut failures = Vec::new();
    let map = match inventory.as_object() {
        Some(map) => map,
        None => return vec!["lockfile hash inventory is not an object".to_string()],
    };
    if map.get("schemaVersion") != Some(&json!(1)) {
        failures.push("lockfile hash inventory schemaVersion must be 1".to_string());
    }
    let entries = match map.get("entries") {
        Some(Value::Array(items)) if !items.is_empty() => items,
        _ => {
            failures.push("lockfile hash inventory entries must be a nonempty list".to_string());
            return failures;
        }
    };
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_paths: HashSet<String> = HashSet::new();
    for entry in entries {
        let entry_map = match entry.as_object() {
            Some(map) => map,
            None => {
                failures.push("lockfile hash inventory entry is not an object".to_string());
                continue;
            }
        };
        let package_id = match entry_map.get("id") {
            Some(Value::String(id)) if fullmatch("[a-z0-9][a-z0-9-]*", id) => id.clone(),
            other => {
                failures.push(format!(
                    "lockfile hash entry has invalid id {}",
                    py_repr(other.unwrap_or(&Value::Null))
                ));
                continue;
            }
        };
        if seen_ids.contains(&package_id) {
            failures.push(format!(
                "lockfile hash entry id '{package_id}' is duplicated"
            ));
        }
        seen_ids.insert(package_id.clone());
        let kind_value = entry_map.get("kind").cloned().unwrap_or(Value::Null);
        let output_value = entry_map.get("output").cloned().unwrap_or(Value::Null);
        let kind = kind_value.as_str().unwrap_or("");
        match lockfile_output_for(kind) {
            None => failures.push(format!(
                "lockfile hash entry '{package_id}' has invalid kind {}",
                py_repr(&kind_value)
            )),
            Some(expected) => {
                if output_value.as_str() != Some(expected) {
                    failures.push(format!(
                        "lockfile hash entry '{package_id}' must use output {} for {kind}",
                        py_repr_str(expected)
                    ));
                }
            }
        }
        for key in ["package", "flake", "hashFile", "hashField"] {
            match entry_map.get(key) {
                Some(Value::String(value)) if !value.is_empty() => {}
                _ => failures.push(format!("lockfile hash entry '{package_id}' has no {key}")),
            }
        }
        for key in ["flake", "hashFile"] {
            if let Some(Value::String(value)) = entry_map.get(key) {
                if !value.starts_with("flakes/")
                    || posix_parts(value).iter().any(|part| part == "..")
                {
                    failures.push(format!(
                        "lockfile hash entry '{package_id}' has invalid {key} {}",
                        py_repr_str(value)
                    ));
                }
            }
        }
        if let Some(Value::String(hash_field)) = entry_map.get("hashField") {
            if !fullmatch("[A-Za-z_][A-Za-z0-9_]*", hash_field) {
                failures.push(format!(
                    "lockfile hash entry '{package_id}' has invalid hashField {}",
                    py_repr_str(hash_field)
                ));
            }
        }
        let paths = match entry_map.get("paths") {
            Some(Value::Array(items))
                if !items.is_empty()
                    && items
                        .iter()
                        .all(|path| path.as_str().map(|s| !s.is_empty()).unwrap_or(false)) =>
            {
                items
            }
            _ => {
                failures.push(format!(
                    "lockfile hash entry '{package_id}' must list watched paths"
                ));
                continue;
            }
        };
        for path in paths {
            let path = path.as_str().unwrap();
            if seen_paths.contains(path) {
                failures.push(format!(
                    "watched path '{path}' is registered more than once"
                ));
            }
            seen_paths.insert(path.to_string());
        }
    }
    failures
}

fn select_lockfile_packages(
    entries: &[Value],
    paths: &[String],
    verify_all: bool,
) -> Map<String, Value> {
    let mut selected = Map::new();
    for entry in entries {
        let id = match entry.get("id").and_then(Value::as_str) {
            Some(id) => id.to_string(),
            None => continue,
        };
        if verify_all {
            selected.insert(id, json!([]));
            continue;
        }
        let patterns: Vec<String> = entry
            .get("paths")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let mut matched: BTreeSet<String> = BTreeSet::new();
        for path in paths {
            if patterns.iter().any(|pattern| matches(path, pattern)) {
                matched.insert(path.clone());
            }
        }
        if !matched.is_empty() {
            selected.insert(
                id,
                Value::Array(matched.into_iter().map(Value::String).collect()),
            );
        }
    }
    selected
}

fn lockfile_plan(
    event: &str,
    paths: &[String],
    paths_error: Option<&str>,
    entries: &[Value],
) -> (Map<String, Value>, Option<String>) {
    if event != "pull_request" && event != "push" {
        return (Map::new(), None);
    }
    if let Some(error) = paths_error {
        return (
            select_lockfile_packages(entries, &[], true),
            Some(error.to_string()),
        );
    }
    (select_lockfile_packages(entries, paths, false), None)
}

fn nix_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_string())
}

fn nix_dependency_expression(entry: &Value, root: &Path, run_id: &str, system: &str) -> String {
    let flake = format!(
        "path:{}?dir={}",
        path_display(root),
        entry["flake"].as_str().unwrap_or("")
    );
    let suffix = format!("-lockfile-hash-{run_id}");
    format!(
        "let\n  flake = builtins.getFlake {};\n  packages = builtins.getAttr {} flake.packages;\n  package = builtins.getAttr {} packages;\n  dependency = builtins.getAttr {} package;\nin dependency.overrideAttrs (old: {{ name = old.name + {}; }})\n",
        nix_string(&flake),
        nix_string(system),
        nix_string(entry["package"].as_str().unwrap_or("")),
        nix_string(entry["output"].as_str().unwrap_or("")),
        nix_string(&suffix),
    )
}

struct VerifyArgs {
    root: String,
    inventory: String,
    packages: String,
    triggers: String,
    run_id: String,
    system: String,
    nix: String,
    update: bool,
}

fn got_hash_from_output(text: &str) -> Option<String> {
    let regex = Regex::new(r"got:\s+(sha256-[A-Za-z0-9+/=]+)").ok()?;
    regex
        .captures_iter(text)
        .last()?
        .get(1)
        .map(|matched| matched.as_str().to_string())
}

fn update_nix_hash_field(
    path: &Path,
    package: &str,
    field: &str,
    new_hash: &str,
) -> Result<(), String> {
    let content = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let pname = format!("pname = \"{package}\";");
    let start = content
        .find(&pname)
        .ok_or_else(|| format!("cannot find {pname} in {}", path.display()))?;
    let tail = &content[start..];
    let next_pname = tail[pname.len()..]
        .find("pname =")
        .map(|offset| pname.len() + offset)
        .unwrap_or(tail.len());
    let block = &tail[..next_pname];
    let pattern = format!(
        r#"(?m)^([ \t]*{}[ \t]*=[ \t]*")([^"]*)(";)"#,
        regex::escape(field)
    );
    let regex =
        Regex::new(&pattern).map_err(|error| format!("invalid hash field regex: {error}"))?;
    let captures = regex
        .captures(block)
        .ok_or_else(|| format!("cannot find {field} in {pname} in {}", path.display()))?;
    let value = captures.get(2).unwrap();
    if value.as_str() == new_hash {
        return Ok(());
    }
    let absolute_start = start + value.start();
    let absolute_end = start + value.end();
    let mut updated = String::with_capacity(content.len());
    updated.push_str(&content[..absolute_start]);
    updated.push_str(new_hash);
    updated.push_str(&content[absolute_end..]);
    std::fs::write(path, updated)
        .map_err(|error| format!("cannot write {}: {error}", path.display()))
}

fn resolve_path(path: &str) -> PathBuf {
    let candidate = PathBuf::from(path);
    if let Ok(resolved) = std::fs::canonicalize(&candidate) {
        return resolved;
    }
    if candidate.is_absolute() {
        candidate
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(&candidate))
            .unwrap_or(candidate)
    }
}

fn verify_lockfile_hashes(args: &VerifyArgs) -> i32 {
    let root = resolve_path(&args.root);
    let inventory_path = {
        let path = PathBuf::from(&args.inventory);
        if path.is_absolute() {
            path
        } else {
            root.join(path)
        }
    };
    let inventory = match read_json(&inventory_path) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("ci-plan verify-lockfile-hashes: inventory is unreadable: {error}");
            return 1;
        }
    };
    let mut failures = validate_lockfile_inventory(&inventory);
    let entries: HashMap<String, Value> = inventory
        .get("entries")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|entry| {
                    let id = entry.get("id").and_then(Value::as_str)?;
                    Some((id.to_string(), entry.clone()))
                })
                .collect()
        })
        .unwrap_or_default();
    let packages_value: Value = match serde_json::from_str(&args.packages) {
        Ok(value) => value,
        Err(_) => {
            failures.push("--packages is not valid JSON".to_string());
            json!([])
        }
    };
    let packages: Vec<String> = match &packages_value {
        Value::Array(items)
            if items
                .iter()
                .all(|item| item.as_str().map(|s| !s.is_empty()).unwrap_or(false)) =>
        {
            items
                .iter()
                .map(|item| item.as_str().unwrap().to_string())
                .collect()
        }
        _ => {
            failures.push("--packages must be a JSON list of package IDs".to_string());
            Vec::new()
        }
    };
    if packages.len() != packages.iter().collect::<HashSet<_>>().len() {
        failures.push("--packages contains duplicate package IDs".to_string());
    }
    let triggers_value: Value = match serde_json::from_str(&args.triggers) {
        Ok(value) => value,
        Err(_) => {
            failures.push("--triggers is not valid JSON".to_string());
            json!({})
        }
    };
    let triggers_valid = matches!(
        &triggers_value,
        Value::Object(map)
            if map.values().all(|paths| {
                paths
                    .as_array()
                    .map(|items| {
                        items
                            .iter()
                            .all(|item| item.as_str().map(|s| !s.is_empty()).unwrap_or(false))
                    })
                    .unwrap_or(false)
            })
    );
    let triggers_map: Map<String, Value> = if triggers_valid {
        triggers_value.as_object().cloned().unwrap_or_default()
    } else {
        failures.push("--triggers must be a JSON object of package IDs to paths".to_string());
        Map::new()
    };
    if triggers_valid
        && triggers_map.keys().collect::<HashSet<_>>() != packages.iter().collect::<HashSet<_>>()
    {
        failures.push("--triggers must name exactly the selected package IDs".to_string());
    }
    let mut unknown: Vec<String> = packages
        .iter()
        .filter(|id| !entries.contains_key(*id))
        .cloned()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    unknown.sort();
    if !unknown.is_empty() {
        failures.push(format!("unknown package IDs: {}", unknown.join(", ")));
    }
    if !fullmatch("[A-Za-z0-9][A-Za-z0-9._-]*", &args.run_id) {
        failures.push(format!(
            "--run-id is not a safe name component: {}",
            py_repr_str(&args.run_id)
        ));
    }
    if !failures.is_empty() {
        for failure in &failures {
            eprintln!("ci-plan verify-lockfile-hashes: {failure}");
        }
        return 1;
    }
    if packages.is_empty() {
        println!("ci-plan verify-lockfile-hashes: no packages selected");
        return 0;
    }
    for package_id in &packages {
        let entry = &entries[package_id];
        let matched: Vec<String> = triggers_map
            .get(package_id)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let trigger = if matched.is_empty() {
            "every mapped package (the pull request diff was unavailable)".to_string()
        } else {
            matched.join(", ")
        };
        println!("::group::{package_id}");
        println!("triggering path: {trigger}");
        println!(
            "owning Nix file: {} ({})",
            entry["hashFile"].as_str().unwrap_or(""),
            entry["hashField"].as_str().unwrap_or("")
        );
        let output = entry["output"].as_str().unwrap_or("");
        println!(
            "dependency output: {}#{}",
            entry["flake"].as_str().unwrap_or(""),
            output
        );
        let hash_file = entry["hashFile"].as_str().unwrap_or("");
        let hash_field = entry["hashField"].as_str().unwrap_or("");
        let package = entry["package"].as_str().unwrap_or("");
        let build = |expression: &str| {
            Command::new(&args.nix)
                .args([
                    "build",
                    "--no-link",
                    "-L",
                    "--no-update-lock-file",
                    "--impure",
                    "--expr",
                    expression,
                ])
                .current_dir(&root)
                .output()
        };
        let print_output = |result: &std::process::Output| {
            print!("{}", String::from_utf8_lossy(&result.stdout));
            eprint!("{}", String::from_utf8_lossy(&result.stderr));
        };
        let expression = nix_dependency_expression(entry, &root, &args.run_id, &args.system);
        let mut failure: Option<String> = None;
        match build(&expression) {
            Err(error) => {
                failure = Some(format!("{package_id}: cannot run {}: {error}", args.nix));
            }
            Ok(result) => {
                print_output(&result);
                if !result.status.success() {
                    if args.update {
                        let combined = format!(
                            "{}{}",
                            String::from_utf8_lossy(&result.stdout),
                            String::from_utf8_lossy(&result.stderr)
                        );
                        match got_hash_from_output(&combined) {
                            None => {
                                failure = Some(format!(
                                    "{package_id}: {hash_field} in {hash_file} did not match the rebuilt {output} for {trigger}, and Nix reported no expected hash"
                                ));
                            }
                            Some(got) => {
                                match update_nix_hash_field(
                                    &root.join(hash_file),
                                    package,
                                    hash_field,
                                    &got,
                                ) {
                                    Err(error) => {
                                        failure = Some(format!("{package_id}: {error}"));
                                    }
                                    Ok(()) => {
                                        println!(
                                            "ci-plan verify-lockfile-hashes: updated {hash_field} in {hash_file} to {got}"
                                        );
                                        let expression = nix_dependency_expression(
                                            entry,
                                            &root,
                                            &args.run_id,
                                            &args.system,
                                        );
                                        match build(&expression) {
                                            Err(error) => {
                                                failure = Some(format!(
                                                    "{package_id}: cannot run {} after updating {hash_field}: {error}",
                                                    args.nix
                                                ));
                                            }
                                            Ok(result) => {
                                                print_output(&result);
                                                if !result.status.success() {
                                                    failure = Some(format!(
                                                        "{package_id}: {hash_field} in {hash_file} still does not match the rebuilt {output} after updating it to {got}"
                                                    ));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    } else {
                        failure = Some(format!(
                            "{package_id}: {hash_field} in {hash_file} did not match the rebuilt {output} for {trigger}"
                        ));
                    }
                }
            }
        }
        if let Some(failure) = failure {
            failures.push(failure);
        }
        println!("::endgroup::");
    }
    if !failures.is_empty() {
        for failure in &failures {
            println!("::error::ci-plan verify-lockfile-hashes: {failure}");
        }
        return 1;
    }
    println!(
        "ci-plan verify-lockfile-hashes: verified {} package(s)",
        packages.len()
    );
    0
}

struct UpdateArgs {
    root: String,
    inventory: String,
    base: String,
    head: String,
    run_id: String,
    system: String,
    nix: String,
}

fn update_lockfile_hashes(args: &UpdateArgs) -> i32 {
    let root = resolve_path(&args.root);
    let inventory_path = {
        let path = PathBuf::from(&args.inventory);
        if path.is_absolute() {
            path
        } else {
            root.join(path)
        }
    };
    let inventory = match read_json(&inventory_path) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("ci-plan update-lockfile-hashes: inventory is unreadable: {error}");
            return 1;
        }
    };
    let failures = validate_lockfile_inventory(&inventory);
    if !failures.is_empty() {
        for failure in &failures {
            eprintln!("ci-plan update-lockfile-hashes: {failure}");
        }
        return 1;
    }
    let entries = inventory["entries"].as_array().cloned().unwrap_or_default();
    let (paths, paths_error): (Vec<String>, Option<String>) = if args.base.is_empty() {
        (
            Vec::new(),
            Some("base revision was not provided".to_string()),
        )
    } else if !commit_exists(&root, &args.base) || !commit_exists(&root, &args.head) {
        (
            Vec::new(),
            Some("base or head commit is missing from the checkout".to_string()),
        )
    } else {
        let (base_point, error) = merge_base(&root, &args.base, &args.head);
        match (base_point, error) {
            (_, Some(error)) => (
                Vec::new(),
                Some(format!("merge base is unavailable: {error}")),
            ),
            (base_point, None) => {
                let (diff, error) = diff_paths(&root, &base_point.unwrap_or_default(), &args.head);
                match error {
                    Some(error) => (Vec::new(), Some(format!("diff failed: {error}"))),
                    None => (diff.unwrap_or_default(), None),
                }
            }
        }
    };
    let (selection, _) = lockfile_plan("pull_request", &paths, paths_error.as_deref(), &entries);
    let packages: Vec<String> = selection.keys().cloned().collect();
    let packages_json = serde_json::to_string(&packages).unwrap_or_else(|_| "[]".to_string());
    let triggers_json =
        serde_json::to_string(&Value::Object(selection)).unwrap_or_else(|_| "{}".to_string());
    let verify_args = VerifyArgs {
        root: args.root.clone(),
        inventory: args.inventory.clone(),
        packages: packages_json,
        triggers: triggers_json,
        run_id: args.run_id.clone(),
        system: args.system.clone(),
        nix: args.nix.clone(),
        update: true,
    };
    verify_lockfile_hashes(&verify_args)
}

fn area_ids(repo: &Path) -> HashSet<String> {
    let base = repo.join("flakes");
    let mut ids = HashSet::new();
    if !base.is_dir() {
        return ids;
    }
    if let Ok(entries) = std::fs::read_dir(&base) {
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if path.is_dir() && path.join("area.json").is_file() {
                if let Some(name) = path.file_name() {
                    ids.insert(name.to_string_lossy().to_string());
                }
            }
        }
    }
    ids
}

fn under_area(path: &str, areas: &HashSet<String>) -> bool {
    let parts = posix_parts(path);
    parts.len() >= 3 && parts[0] == "flakes" && areas.contains(&parts[1])
}

fn validate_companions(
    name: &str,
    lane: &Value,
    companions: &Value,
    owners: &mut Map<String, Value>,
) -> Vec<String> {
    let mut failures = Vec::new();
    if lane.as_str() != Some("root") {
        failures.push(format!(
            "selector '{name}' declares companions on the {} lane, not 'root'",
            py_repr(lane)
        ));
        return failures;
    }
    let items = match companions.as_array() {
        Some(items) if !items.is_empty() => items,
        _ => {
            failures.push(format!(
                "selector '{name}' companions must be a nonempty list"
            ));
            return failures;
        }
    };
    let mut seen: HashSet<String> = HashSet::new();
    for companion in items {
        let text = match companion.as_str() {
            Some(text) if !text.is_empty() => text,
            _ => {
                failures.push(format!(
                    "selector '{name}' has an empty or non-string companion"
                ));
                continue;
            }
        };
        if !text.starts_with(COMPANION_PREFIX) {
            failures.push(format!(
                "selector '{name}' companion '{text}' must start with '{COMPANION_PREFIX}'"
            ));
        }
        if seen.contains(text) {
            failures.push(format!("selector '{name}' repeats companion '{text}'"));
        }
        seen.insert(text.to_string());
        if let Some(owner) = owners.get(text).and_then(Value::as_str) {
            failures.push(format!(
                "companion '{text}' is declared by both '{owner}' and '{name}'"
            ));
        }
        owners.insert(text.to_string(), json!(name));
    }
    failures
}

fn validate_inventory(inventory: &Value, system: &str) -> Vec<String> {
    let mut failures = Vec::new();
    let inventory_map = match inventory.as_object() {
        Some(map) => map,
        None => return vec!["root check inventory is not an object".to_string()],
    };
    if inventory_map.get("schemaVersion") != Some(&json!(1)) {
        failures.push("root check inventory schemaVersion must be 1".to_string());
    }
    let declared_system = inventory_map.get("system").and_then(Value::as_str);
    if !ROOT_SYSTEMS.contains(&declared_system.unwrap_or("")) {
        failures.push(format!(
            "root check inventory system must be one of {}",
            ROOT_SYSTEMS.join(", ")
        ));
    }
    match inventory_map.get("buildFilter") {
        Some(Value::String(pattern)) if !pattern.is_empty() => {
            if Regex::new(&format!("^(?:{pattern})")).is_err() {
                failures
                    .push("root check inventory buildFilter is invalid: invalid regex".to_string());
            }
        }
        _ => {
            failures.push("root check inventory buildFilter must be a nonempty string".to_string())
        }
    }
    match inventory_map.get("fullTriggers") {
        Some(Value::Array(items)) if !items.is_empty() => {}
        _ => failures.push("root check inventory fullTriggers must be a nonempty list".to_string()),
    }
    let selectors = match inventory_map.get("selectors") {
        Some(Value::Object(map)) if !map.is_empty() => map,
        _ => {
            failures.push("root check inventory selectors must be a nonempty object".to_string());
            return failures;
        }
    };
    let mut companion_owners = Map::new();
    for (name, entry) in selectors {
        if name.is_empty() {
            failures.push("root check inventory has an empty selector name".to_string());
            continue;
        }
        let entry_map = match entry.as_object() {
            Some(map) => map,
            None => {
                failures.push(format!("selector '{name}' is not an object"));
                continue;
            }
        };
        let lane_value = entry_map.get("lane").cloned().unwrap_or(Value::Null);
        let lane = lane_value.as_str().unwrap_or("");
        if !LANES.contains(&lane) {
            failures.push(format!(
                "selector '{name}' has invalid lane {}",
                py_repr(&lane_value)
            ));
        }
        match entry_map.get("owner") {
            Some(Value::String(owner)) if !owner.is_empty() => {}
            _ => failures.push(format!("selector '{name}' has no owner")),
        }
        let triggers = entry_map.get("triggers");
        if lane == "root" && !triggers.map(py_truthy).unwrap_or(false) {
            failures.push(format!("root selector '{name}' has no triggers"));
        }
        if lane == "root" {
            let system_value = root_system_value(entry);
            if !system_value
                .as_str()
                .map(|value| ROOT_SYSTEMS.contains(&value))
                .unwrap_or(false)
            {
                failures.push(format!(
                    "root selector '{name}' has invalid system {}",
                    py_repr(&system_value)
                ));
            }
        }
        if ["excluded", "lima-config", "fly-shell"].contains(&lane) {
            match entry_map.get("reason") {
                Some(Value::String(reason)) if !reason.is_empty() => {}
                _ => failures.push(format!("selector '{name}' has no reason")),
            }
        }
        if let Some(companions) = entry_map.get("companions") {
            failures.extend(validate_companions(
                name,
                &lane_value,
                companions,
                &mut companion_owners,
            ));
        }
    }
    match inventory_map.get("nixIgnored") {
        Some(Value::Object(map)) => {
            for (path, reason) in map {
                if path.is_empty() {
                    failures.push("root check inventory nixIgnored has an empty path".to_string());
                }
                match reason {
                    Value::String(text) if !text.is_empty() => {}
                    _ => failures.push(format!("nixIgnored path '{path}' has no reason")),
                }
            }
        }
        _ => failures.push("root check inventory nixIgnored must be an object".to_string()),
    }
    match inventory_map.get("linuxIgnored") {
        Some(Value::Object(map)) => {
            for (name, reason) in map {
                if name.is_empty() {
                    failures
                        .push("root check inventory linuxIgnored has an empty name".to_string());
                }
                match reason {
                    Value::String(text) if !text.is_empty() => {}
                    _ => failures.push(format!("linuxIgnored check '{name}' has no reason")),
                }
            }
        }
        _ => failures.push("root check inventory linuxIgnored must be an object".to_string()),
    }
    match inventory_map.get("lanes") {
        Some(Value::Object(map)) => {
            for lane in ["lima-config", "fly-shell"] {
                match map.get(lane).and_then(Value::as_object) {
                    Some(entry) => match entry.get("triggers") {
                        Some(Value::Array(items)) if !items.is_empty() => {}
                        _ => failures.push(format!("lane '{lane}' has no triggers")),
                    },
                    None => failures.push(format!("lane '{lane}' is missing")),
                }
            }
        }
        _ => failures.push("root check inventory lanes must be an object".to_string()),
    }
    let _ = system;
    failures
}

fn full_path_reason(paths: &[String], inventory: &Value) -> Option<String> {
    let triggers: Vec<String> = inventory
        .get("fullTriggers")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    for path in paths {
        if triggers.iter().any(|pattern| matches(path, pattern)) {
            return Some(path.clone());
        }
    }
    None
}

fn classify_paths(
    paths: &[String],
    inventory: &Value,
    areas: &HashSet<String>,
) -> (
    BTreeSet<String>,
    BTreeSet<String>,
    BTreeSet<String>,
    Vec<String>,
) {
    let selectors = inventory
        .get("selectors")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let nix_ignored = inventory
        .get("nixIgnored")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let lanes_map = inventory
        .get("lanes")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut direct = BTreeSet::new();
    let mut root_names = BTreeSet::new();
    let mut lanes = BTreeSet::new();
    let mut unclassified = Vec::new();
    for path in paths {
        let mut classified = nix_ignored.keys().any(|pattern| matches(path, pattern));
        if under_area(path, areas) {
            direct.insert(posix_parts(path)[1].clone());
            classified = true;
        }
        for (name, entry) in &selectors {
            let triggers: Vec<String> = entry
                .get("triggers")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            if entry.get("lane").and_then(Value::as_str) == Some("root")
                && triggers.iter().any(|pattern| matches(path, pattern))
            {
                root_names.insert(name.clone());
                classified = true;
            }
        }
        for lane in ["lima-config", "fly-shell"] {
            let triggers: Vec<String> = lanes_map
                .get(lane)
                .and_then(Value::as_object)
                .and_then(|entry| entry.get("triggers"))
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            if triggers.iter().any(|pattern| matches(path, pattern)) {
                lanes.insert(lane.to_string());
                classified = true;
            }
        }
        if !classified {
            unclassified.push(path.clone());
        }
    }
    (direct, root_names, lanes, unclassified)
}

fn dependents(dag: &Value, selected: &BTreeSet<String>) -> BTreeSet<String> {
    let mut result = selected.clone();
    let mut changed = true;
    while changed {
        changed = false;
        if let Some(map) = dag.as_object() {
            for (area, dependencies) in map {
                if result.contains(area) {
                    continue;
                }
                let deps: Vec<String> = dependencies
                    .as_array()
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|item| item.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                if deps.iter().any(|dep| result.contains(dep)) {
                    result.insert(area.clone());
                    changed = true;
                }
            }
        }
    }
    result
}

fn policy_section(report: &Value) -> Value {
    let policy = match report.as_object().and_then(|map| map.get("policy")) {
        Some(Value::Object(policy)) => policy,
        _ => return json!({"omissions": [], "conditional": []}),
    };
    let omissions = match policy.get("omissions") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let conditional = match policy.get("conditional") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    json!({"omissions": Value::Array(omissions), "conditional": Value::Array(conditional)})
}

fn omission_label(entry: &Value) -> String {
    let area = match entry.get("area") {
        Some(value) => py_display(value),
        None => "?".to_string(),
    };
    let system = match entry.get("system") {
        Some(value) => py_display(value),
        None => "?".to_string(),
    };
    let mut label = format!("{area}/{system}");
    if let Some(checks) = entry.get("checks").and_then(Value::as_array) {
        if !checks.is_empty() {
            label.push('/');
            label.push_str(&checks.iter().map(py_display).collect::<Vec<_>>().join(","));
        }
    }
    let detail = match entry.get("coverage").filter(|value| py_truthy(value)) {
        Some(value) => py_display(value),
        None => match entry.get("reason").filter(|value| py_truthy(value)) {
            Some(value) => py_display(value),
            None => "omitted".to_string(),
        },
    };
    let kind = entry
        .get("kind")
        .map(py_display)
        .unwrap_or_else(|| "omitted".to_string());
    format!("{label} ({kind}: {detail})")
}

fn apply_conditional_policy(
    rows: &[Value],
    conditional: &[Value],
    paths: &[String],
) -> (Vec<Value>, Vec<Value>) {
    let mut omissions = Vec::new();
    let mut kept = Vec::new();
    for row in rows {
        let mut row = row.clone();
        let mut checks: Vec<Value> = row
            .get("checks")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let row_area = row.get("area").cloned().unwrap_or(Value::Null);
        let row_system = row.get("system").cloned().unwrap_or(Value::Null);
        for entry in conditional {
            let entry_map = match entry.as_object() {
                Some(map) => map,
                None => continue,
            };
            if entry_map.get("area") != Some(&row_area)
                || entry_map.get("system") != Some(&row_system)
            {
                continue;
            }
            let check = match entry_map.get("check") {
                Some(check) => check,
                None => continue,
            };
            if !checks.contains(check) {
                continue;
            }
            let triggers: Vec<String> = match entry_map.get("triggers") {
                Some(Value::Array(items)) => items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect(),
                _ => Vec::new(),
            };
            if triggers
                .iter()
                .any(|trigger| paths.iter().any(|path| matches(path, trigger)))
            {
                continue;
            }
            if let Some(index) = checks.iter().position(|item| item == check) {
                checks.remove(index);
            }
            let reason = match entry_map.get("reason").filter(|value| py_truthy(value)) {
                Some(value) => value.clone(),
                None => json!("no scoped path matched the policy triggers"),
            };
            omissions.push(json!({
                "area": row_area,
                "system": row_system,
                "kind": "check",
                "checks": [check],
                "coverage": entry_map.get("coverage").cloned().unwrap_or(Value::Null),
                "reason": reason,
            }));
        }
        if !checks.is_empty() {
            row["checks"] = Value::Array(checks);
            kept.push(row);
        } else {
            omissions.push(json!({
                "area": row_area,
                "system": row_system,
                "kind": "row",
                "checks": [],
                "coverage": Value::Null,
                "reason": "all scheduled checks were omitted by the area execution policy for this scoped plan",
            }));
        }
    }
    (kept, omissions)
}

fn git(repo: &Path, args: &[&str]) -> std::process::Output {
    Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .unwrap_or_else(|error| {
            panic!("git failed to spawn: {error}");
        })
}

fn commit_exists(repo: &Path, revision: &str) -> bool {
    !revision.is_empty()
        && git(repo, &["cat-file", "-e", &format!("{revision}^{{commit}}")])
            .status
            .success()
}

fn rev_parse(repo: &Path, revision: &str) -> Option<String> {
    let result = git(repo, &["rev-parse", revision]);
    if result.status.success() {
        Some(String::from_utf8_lossy(&result.stdout).trim().to_string())
    } else {
        None
    }
}

fn merge_base(repo: &Path, base: &str, head: &str) -> (Option<String>, Option<String>) {
    let result = git(repo, &["merge-base", base, head]);
    if !result.status.success() {
        let stderr = String::from_utf8_lossy(&result.stderr).trim().to_string();
        return (
            None,
            Some(if stderr.is_empty() {
                "no merge base".to_string()
            } else {
                stderr
            }),
        );
    }
    (
        Some(String::from_utf8_lossy(&result.stdout).trim().to_string()),
        None,
    )
}

fn diff_paths(repo: &Path, base: &str, head: &str) -> (Option<Vec<String>>, Option<String>) {
    let result = git(
        repo,
        &["diff", "--name-only", "-z", "--no-renames", base, head],
    );
    if !result.status.success() {
        let stderr = String::from_utf8_lossy(&result.stderr).trim().to_string();
        return (
            None,
            Some(if stderr.is_empty() {
                "git diff failed".to_string()
            } else {
                stderr
            }),
        );
    }
    let text = String::from_utf8_lossy(&result.stdout);
    let paths: Vec<String> = text
        .split('\0')
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect();
    (Some(paths), None)
}

fn collect_pull_request_paths(
    repo: &Path,
    base: &str,
    head: &str,
    merge: &str,
    stack_present: bool,
) -> (Option<Vec<String>>, Option<String>) {
    if base.is_empty() || head.is_empty() {
        return (
            None,
            Some("pull request base or head SHA is missing".to_string()),
        );
    }
    if !commit_exists(repo, base) || !commit_exists(repo, head) {
        return (
            None,
            Some("base or head commit is missing from the checkout".to_string()),
        );
    }
    let (base_point, error) = merge_base(repo, base, head);
    if let Some(error) = error {
        return (None, Some(format!("merge base is unavailable: {error}")));
    }
    let base_point = base_point.unwrap_or_default();
    let (paths, error) = diff_paths(repo, &base_point, head);
    if let Some(error) = error {
        return (None, Some(format!("pull request diff failed: {error}")));
    }
    let mut paths = paths.unwrap_or_default();
    if !merge.is_empty() && merge != head {
        let parent = rev_parse(repo, &format!("{merge}^1"));
        let parent = if parent.as_deref() != Some(base) {
            if !stack_present {
                return (
                    None,
                    Some("synthetic merge base parent is not the pull request base".to_string()),
                );
            }
            parent
        } else {
            Some(base.to_string())
        };
        let parent = match parent {
            Some(parent) => parent,
            None => {
                return (
                    None,
                    Some("synthetic merge base parent is not the pull request base".to_string()),
                )
            }
        };
        let (merge_paths, error) = diff_paths(repo, &parent, merge);
        if let Some(error) = error {
            return (None, Some(format!("synthetic merge diff failed: {error}")));
        }
        for path in merge_paths.unwrap_or_default() {
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    (Some(paths), None)
}

fn collect_push_paths(
    repo: &Path,
    before: &str,
    after: &str,
) -> (Option<Vec<String>>, Option<String>) {
    if before.is_empty() || before == ZERO_SHA {
        return (None, Some("push before SHA is missing".to_string()));
    }
    if !commit_exists(repo, before) || !commit_exists(repo, after) {
        return (
            None,
            Some("pushed commit range is missing from the checkout".to_string()),
        );
    }
    let (paths, error) = diff_paths(repo, before, after);
    if let Some(error) = error {
        return (None, Some(format!("push diff failed: {error}")));
    }
    (paths, None)
}

fn stack_mode(position: &str, size: &str, present: bool) -> (Option<String>, Option<String>) {
    if position.is_empty() && size.is_empty() {
        if present {
            return (
                Some("full".to_string()),
                Some("a stacked pull request has incomplete stack metadata".to_string()),
            );
        }
        return (None, None);
    }
    if position.is_empty() || size.is_empty() {
        return (
            Some("full".to_string()),
            Some("stack metadata is incomplete".to_string()),
        );
    }
    let position_value = position.trim().parse::<i64>();
    let size_value = size.trim().parse::<i64>();
    let (position_number, size_number) = match (position_value, size_value) {
        (Ok(p), Ok(s)) => (p, s),
        _ => {
            return (
                Some("full".to_string()),
                Some("stack position and size are not integers".to_string()),
            )
        }
    };
    if !(1 <= position_number && position_number <= size_number) {
        return (
            Some("full".to_string()),
            Some(format!(
                "stack position {position_number} is outside 1..{size_number}"
            )),
        );
    }
    if position_number >= 3 && position_number < size_number {
        return (
            Some("off".to_string()),
            Some(format!(
                "stack entry {position_number} of {size_number} is below the tip"
            )),
        );
    }
    if position_number == size_number && size_number >= 4 {
        return (
            Some("full".to_string()),
            Some(format!("tip of a {size_number}-entry stack")),
        );
    }
    (None, None)
}

fn kiro_only(paths: &[String]) -> bool {
    !paths.is_empty()
        && paths
            .iter()
            .all(|path| path == ".kiro" || path.starts_with(".kiro/"))
}

fn nix_ignored_only(paths: &[String], inventory: &Value) -> bool {
    let ignored: Vec<String> = inventory
        .get("nixIgnored")
        .and_then(Value::as_object)
        .map(|map| map.keys().cloned().collect())
        .unwrap_or_default();
    !paths.is_empty()
        && paths
            .iter()
            .all(|path| ignored.iter().any(|pattern| matches(path, pattern)))
}

#[allow(clippy::too_many_arguments)]
fn event_mode(
    repo: &Path,
    event: &str,
    action: &str,
    paths: &[String],
    paths_error: Option<&str>,
    stack_position: &str,
    stack_size: &str,
    stack_present: bool,
    inventory: &Value,
) -> (String, String) {
    if event == "schedule" {
        return (
            "off".to_string(),
            "schedule does not plan Nix work".to_string(),
        );
    }
    if event == "push" {
        if let Some(error) = paths_error {
            return ("full".to_string(), error.to_string());
        }
        if kiro_only(paths) {
            return ("off".to_string(), "push changes only .kiro/".to_string());
        }
        return (
            "full".to_string(),
            "push to main runs the full suite".to_string(),
        );
    }
    if event != "pull_request" {
        return ("off".to_string(), "event is not a Nix CI event".to_string());
    }
    if !["opened", "synchronize", "reopened", "labeled", "unlabeled"].contains(&action) {
        return (
            "off".to_string(),
            "action does not run Nix coverage".to_string(),
        );
    }
    let (stack, reason) = stack_mode(stack_position, stack_size, stack_present);
    if let Some(stack) = stack {
        return (stack, reason.unwrap_or_default());
    }
    if let Some(error) = paths_error {
        return ("full".to_string(), error.to_string());
    }
    if kiro_only(paths) {
        return (
            "off".to_string(),
            "pull request changes only .kiro/".to_string(),
        );
    }
    if nix_ignored_only(paths, inventory) {
        return (
            "off".to_string(),
            "pull request changes only paths excluded from Nix CI".to_string(),
        );
    }
    if let Some(trigger) = full_path_reason(paths, inventory) {
        return (
            "full".to_string(),
            format!("{trigger} is a full-suite trigger"),
        );
    }
    let (_, _, _, unclassified) = classify_paths(paths, inventory, &area_ids(repo));
    if let Some(first) = unclassified.first() {
        return (
            "full".to_string(),
            format!("{first} is not classified by the planner"),
        );
    }
    if paths.is_empty() {
        return (
            "scoped".to_string(),
            "the pull request diff is empty".to_string(),
        );
    }
    (
        "scoped".to_string(),
        "affected areas and root selectors are scoped".to_string(),
    )
}

fn write_output_line(handle: &mut std::fs::File, key: &str, value: &str) -> Result<(), String> {
    use std::io::Write;
    if value.contains('\n') || value.contains('\r') {
        return Err(format!("GitHub output {key} must be single-line"));
    }
    writeln!(handle, "{key}={value}").map_err(|error| error.to_string())
}

fn open_append(path: &str) -> Result<std::fs::File, String> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| error.to_string())
}

fn plan_payload(mode: &str, reason: &str, paths: &[String]) -> Value {
    let payload = json!({
        "schemaVersion": SCHEMA_VERSION,
        "mode": mode,
        "reason": reason,
        "paths": paths,
    });
    let encoded = compact(&payload);
    if encoded.len() > MAX_PLAN_BYTES {
        if mode == "off" {
            return json!({
                "schemaVersion": SCHEMA_VERSION,
                "mode": "off",
                "reason": format!("{reason}; the path list was omitted to fit the job output"),
                "paths": [],
            });
        }
        return json!({
            "schemaVersion": SCHEMA_VERSION,
            "mode": "full",
            "reason": format!("changed path list exceeds the {MAX_PLAN_BYTES}-byte plan bound"),
            "paths": [],
        });
    }
    payload
}

struct DispatchArgs {
    repo: String,
    root_checks: String,
    lockfile_hashes: String,
    event: String,
    action: String,
    labels: String,
    stack_position: String,
    stack_size: String,
    stack_present: bool,
    base_sha: String,
    head_sha: String,
    merge_sha: String,
    system: String,
    github_output: Option<String>,
}

fn dispatch(args: &DispatchArgs) -> i32 {
    let inventory = match json_file(&args.root_checks) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("ci-plan dispatch: {error}");
            return 1;
        }
    };
    let mut failures = validate_inventory(&inventory, &args.system);
    let lockfile_inventory = match json_file(&args.lockfile_hashes) {
        Ok(value) => value,
        Err(error) => {
            failures.push(format!("lockfile hash inventory is unreadable: {error}"));
            json!({"entries": []})
        }
    };
    failures.extend(validate_lockfile_inventory(&lockfile_inventory));
    if !failures.is_empty() {
        for failure in &failures {
            eprintln!("ci-plan dispatch: {failure}");
        }
        return 1;
    }
    let event = args.event.as_str();
    let action = if args.action.is_empty() {
        ""
    } else {
        args.action.as_str()
    };
    let repo = PathBuf::from(&args.repo);
    let (paths, paths_error): (Vec<String>, Option<String>) = if event == "pull_request" {
        let (paths, error) = collect_pull_request_paths(
            &repo,
            &args.base_sha,
            &args.head_sha,
            &args.merge_sha,
            args.stack_present,
        );
        (paths.unwrap_or_default(), error)
    } else if event == "push" {
        let (paths, error) = collect_push_paths(&repo, &args.base_sha, &args.head_sha);
        (paths.unwrap_or_default(), error)
    } else {
        (Vec::new(), None)
    };
    let (mode, reason) = event_mode(
        &repo,
        event,
        action,
        &paths,
        paths_error.as_deref(),
        &args.stack_position,
        &args.stack_size,
        args.stack_present,
        &inventory,
    );
    let entries = lockfile_inventory["entries"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let (lockfile_selection, _) = lockfile_plan(event, &paths, paths_error.as_deref(), &entries);
    let payload = plan_payload(&mode, &reason, &paths);
    let mode = payload["mode"].as_str().unwrap_or("full").to_string();
    let reason = payload["reason"].as_str().unwrap_or("").to_string();
    let pr_actions = ["opened", "synchronize", "reopened", "labeled", "unlabeled"];
    let pr_default = event == "pull_request" && pr_actions.contains(&action);
    let commit_count = pr_default;
    let labels_marker = format!(",{},", args.labels);
    let size = pr_default && !labels_marker.contains(",Override: PR Size Check,");
    let kiro_skip = paths_error.is_none() && kiro_only(&paths);
    let non_nix = (pr_default || event == "push") && !kiro_skip;
    let nix = (pr_default || event == "push") && mode != "off";
    let prek = pr_default || event == "push";
    let codeql = non_nix || event == "schedule";
    let nix_reason = reason
        .replace('\\', "\\\\")
        .replace('\r', "\\r")
        .replace('\n', "\\n");
    let mut sorted_selection_keys: Vec<String> = lockfile_selection.keys().cloned().collect();
    sorted_selection_keys.sort();
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    values.insert("commit-count".to_string(), commit_count.to_string());
    values.insert("size".to_string(), size.to_string());
    values.insert("codeql".to_string(), codeql.to_string());
    values.insert("prek".to_string(), prek.to_string());
    values.insert("gitleaks".to_string(), non_nix.to_string());
    values.insert("flake-check".to_string(), nix.to_string());
    values.insert("lima-config".to_string(), nix.to_string());
    values.insert("area".to_string(), nix.to_string());
    values.insert("nix-mode".to_string(), mode.clone());
    values.insert("nix-reason".to_string(), nix_reason);
    values.insert(
        "lockfile-hashes".to_string(),
        compact(&Value::Array(
            sorted_selection_keys
                .into_iter()
                .map(Value::String)
                .collect(),
        )),
    );
    values.insert(
        "lockfile-hashes-triggers".to_string(),
        compact(&Value::Object(lockfile_selection)),
    );
    values.insert("plan".to_string(), compact(&payload));
    if let Some(output) = &args.github_output {
        match open_append(output) {
            Ok(mut handle) => {
                for (key, value) in &values {
                    if let Err(error) = write_output_line(&mut handle, key, value) {
                        eprintln!("ci-plan dispatch: {error}");
                        return 1;
                    }
                }
            }
            Err(error) => {
                eprintln!("ci-plan dispatch: {error}");
                return 1;
            }
        }
    }
    let summary = summary_lines(&payload, None, &inventory);
    emit_summary(&summary);
    let json_values: Map<String, Value> = values
        .into_iter()
        .map(|(key, value)| (key, Value::String(value)))
        .collect();
    println!("{}", pretty(&Value::Object(json_values)));
    0
}

fn validate_plan_inputs(report: &Value, inventory: &Value, dag: &Value) -> Vec<String> {
    let mut failures = validate_inventory(inventory, DEFAULT_ROOT_SYSTEM);
    if !report.is_object() || report.get("status").and_then(Value::as_str) != Some("pass") {
        match report.get("failures") {
            Some(Value::Array(items)) => {
                failures.extend(
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string)),
                );
            }
            Some(other) => failures.extend(
                other
                    .as_str()
                    .map(|text| vec![text.to_string()])
                    .unwrap_or_default(),
            ),
            None => failures.push("area matrix did not pass".to_string()),
        }
        return failures;
    }
    let rows: Vec<Value> = match report.get("include") {
        Some(Value::Array(items)) => items.clone(),
        _ => {
            failures.push("area matrix report has no include list".to_string());
            Vec::new()
        }
    };
    if !dag.is_object() {
        failures.push("area DAG is not an object".to_string());
    }
    let mut known: HashSet<String> = HashSet::new();
    if let Some(Value::Array(areas)) = report.get("areas") {
        for area in areas {
            if let Some(text) = area.as_str() {
                if !text.is_empty() {
                    known.insert(text.to_string());
                }
            }
        }
    }
    for row in &rows {
        if let Some(area) = row.get("area").and_then(Value::as_str) {
            known.insert(area.to_string());
        }
    }
    if let Some(dag_map) = dag.as_object() {
        if !known.is_empty() {
            for (area, dependencies) in dag_map {
                if !known.contains(area) {
                    failures.push(format!("area DAG names unknown area '{area}'"));
                }
                match dependencies.as_array() {
                    Some(items) => {
                        for dependency in items {
                            let name = dependency.as_str().unwrap_or("");
                            if !known.contains(name) {
                                failures.push(format!(
                                    "area '{area}' depends on unknown area '{name}'"
                                ));
                            }
                        }
                    }
                    None => {
                        failures.push(format!("area DAG entry '{area}' is not a list"));
                    }
                }
            }
        }
    }
    if let Some(policy) = report.get("policy").filter(|value| !value.is_null()) {
        match policy.as_object() {
            None => failures.push("area matrix policy is not an object".to_string()),
            Some(policy_map) => {
                for key in ["omissions", "conditional"] {
                    let entries: Vec<Value> = match policy_map.get(key) {
                        None => Vec::new(),
                        Some(Value::Array(items)) => items.clone(),
                        Some(_) => {
                            failures.push(format!("area matrix policy {key} is not a list"));
                            continue;
                        }
                    };
                    for entry in entries {
                        let entry_map = match entry.as_object() {
                            Some(map) => map,
                            None => {
                                failures.push(format!(
                                    "area matrix policy {key} entry is not an object"
                                ));
                                continue;
                            }
                        };
                        let area_ok = entry_map
                            .get("area")
                            .and_then(Value::as_str)
                            .map(|value| !value.is_empty())
                            .unwrap_or(false);
                        if !area_ok {
                            failures.push(format!("area matrix policy {key} entry has no area"));
                        }
                        let system_ok = entry_map
                            .get("system")
                            .and_then(Value::as_str)
                            .map(|value| !value.is_empty())
                            .unwrap_or(false);
                        if !system_ok {
                            failures.push(format!("area matrix policy {key} entry has no system"));
                        }
                        if key == "conditional" {
                            let check_ok = entry_map
                                .get("check")
                                .and_then(Value::as_str)
                                .map(|value| !value.is_empty())
                                .unwrap_or(false);
                            if !check_ok {
                                failures.push(
                                    "area matrix policy conditional entry has no check".to_string(),
                                );
                            }
                            let triggers_ok = entry_map
                                .get("triggers")
                                .and_then(Value::as_array)
                                .map(|items| !items.is_empty())
                                .unwrap_or(false);
                            if !triggers_ok {
                                failures.push(
                                    "area matrix policy conditional entry has no triggers"
                                        .to_string(),
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    failures
}

fn root_lists(inventory: &Value, names: Option<&BTreeSet<String>>) -> (Vec<String>, Vec<String>) {
    let selectors = inventory
        .get("selectors")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let candidates: Vec<String> = match names {
        None => selectors.keys().cloned().collect(),
        Some(names) => names.iter().cloned().collect(),
    };
    let mut sorted = candidates;
    sorted.sort();
    let mut darwin = Vec::new();
    let mut linux = Vec::new();
    for name in sorted {
        let entry = match selectors.get(&name) {
            Some(entry) if entry.is_object() => entry,
            _ => continue,
        };
        if entry.get("lane").and_then(Value::as_str) != Some("root") {
            continue;
        }
        match root_system_value(entry).as_str() {
            Some("aarch64-linux") => linux.push(name),
            Some("aarch64-darwin") => darwin.push(name),
            _ => {}
        }
    }
    (darwin, linux)
}

fn full_plan(report: &Value, inventory: &Value, mode: &str, reason: &str, paths: &Value) -> Value {
    let (root, root_linux) = root_lists(inventory, None);
    let rows: Vec<Value> = report
        .get("include")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut area_set: BTreeSet<String> = BTreeSet::new();
    for row in &rows {
        if let Some(area) = row.get("area").and_then(Value::as_str) {
            area_set.insert(area.to_string());
        }
    }
    let areas: Vec<Value> = area_set.into_iter().map(Value::String).collect();
    let policy = policy_section(report);
    json!({
        "schemaVersion": SCHEMA_VERSION,
        "status": "pass",
        "mode": mode,
        "reason": reason,
        "paths": paths,
        "areas": {"direct": areas, "dependents": [], "selected": areas},
        "matrix": {"include": rows},
        "areaChecks": !rows.is_empty(),
        "rootMode": "full",
        "rootSelectors": root,
        "rootSelectorsLinux": root_linux,
        "rootCompanions": root_companions(inventory, &root),
        "rootCompanionsLinux": root_companions(inventory, &root_linux),
        "rootDarwin": !root.is_empty(),
        "rootLinux": !root_linux.is_empty(),
        "limaConfig": true,
        "flyShell": true,
        "rowCount": rows.len(),
        "omissions": policy["omissions"],
        "fallback": Value::Null,
    })
}

fn scoped_plan(
    report: &Value,
    inventory: &Value,
    dag: &Value,
    paths: &[String],
    reason: &str,
) -> Value {
    let rows: Vec<Value> = report
        .get("include")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let known: HashSet<String> = rows
        .iter()
        .filter_map(|row| row.get("area").and_then(Value::as_str).map(str::to_string))
        .collect();
    let (direct, root_names, lanes, unclassified) = classify_paths(paths, inventory, &known);
    if let Some(first) = unclassified.first() {
        let mut fallback = full_plan(
            report,
            inventory,
            "full",
            reason,
            &Value::Array(paths.iter().cloned().map(Value::String).collect()),
        );
        fallback["reason"] = json!(format!(
            "{first} is not classified by the planner; running the full suite"
        ));
        fallback["fallback"] = json!("unclassified path");
        return fallback;
    }
    let selected = dependents(dag, &direct);
    let mut filtered: Vec<Value> = Vec::new();
    for row in &rows {
        let area = row.get("area").and_then(Value::as_str).unwrap_or("");
        if !selected.contains(area) {
            continue;
        }
        let mut row = row.clone();
        let checks: Vec<Value> = row
            .get("checks")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        row["checks"] = Value::Array(checks);
        filtered.push(row);
    }
    let policy = policy_section(report);
    let conditional = policy["conditional"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let (filtered, conditional_omissions) =
        apply_conditional_policy(&filtered, &conditional, paths);
    let static_omissions: Vec<Value> = policy["omissions"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|entry| {
            entry
                .get("area")
                .and_then(Value::as_str)
                .map(|area| selected.contains(area))
                .unwrap_or(false)
        })
        .collect();
    let (root, root_linux) = root_lists(inventory, Some(&root_names));
    let dependents_list: Vec<Value> = selected
        .difference(&direct)
        .cloned()
        .map(Value::String)
        .collect();
    let selected_list: Vec<Value> = selected.iter().cloned().map(Value::String).collect();
    let direct_list: Vec<Value> = direct.iter().cloned().map(Value::String).collect();
    let mut omissions = static_omissions;
    omissions.extend(conditional_omissions);
    let root_mode = if root.is_empty() && root_linux.is_empty() {
        "none"
    } else {
        "scoped"
    };
    json!({
        "schemaVersion": SCHEMA_VERSION,
        "status": "pass",
        "mode": "scoped",
        "reason": reason,
        "paths": paths,
        "areas": {"direct": direct_list, "dependents": dependents_list, "selected": selected_list},
        "matrix": {"include": filtered},
        "areaChecks": !filtered.is_empty(),
        "rootMode": root_mode,
        "rootSelectors": root,
        "rootSelectorsLinux": root_linux,
        "rootCompanions": root_companions(inventory, &root),
        "rootCompanionsLinux": root_companions(inventory, &root_linux),
        "rootDarwin": !root.is_empty(),
        "rootLinux": !root_linux.is_empty(),
        "limaConfig": lanes.contains("lima-config"),
        "flyShell": lanes.contains("fly-shell"),
        "rowCount": filtered.len(),
        "omissions": omissions,
        "fallback": Value::Null,
    })
}

struct PlanArgs {
    root_checks: String,
    plan: String,
    matrix: String,
    dag: String,
    output: Option<String>,
    github_output: Option<String>,
}

fn fail_plan(failures: &[String], args: &PlanArgs) -> i32 {
    for failure in failures {
        eprintln!("ci-plan: {failure}");
    }
    let result = json!({"schemaVersion": SCHEMA_VERSION, "status": "fail", "failures": failures});
    if let Some(output) = &args.output {
        let _ = std::fs::write(output, format!("{}\n", pretty(&result)));
    }
    1
}

fn plan_command(args: &PlanArgs) -> i32 {
    let inventory = match json_file(&args.root_checks) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("ci-plan: {error}");
            return 1;
        }
    };
    let report = match json_file(&args.matrix) {
        Ok(value) => value,
        Err(error) => {
            return fail_plan(
                &[format!("area matrix report is unreadable: {error}")],
                args,
            )
        }
    };
    let payload = match json_file(&args.plan) {
        Ok(value) => value,
        Err(error) => return fail_plan(&[format!("dispatch plan is unreadable: {error}")], args),
    };
    let dag = match json_file(&args.dag) {
        Ok(value) => value,
        Err(error) => return fail_plan(&[format!("area DAG is unreadable: {error}")], args),
    };
    let failures = validate_plan_inputs(&report, &inventory, &dag);
    if !failures.is_empty() {
        return fail_plan(&failures, args);
    }
    let requested = payload.get("mode").cloned().unwrap_or(Value::Null);
    let result = match requested.as_str() {
        Some("off") => json!({
            "schemaVersion": SCHEMA_VERSION,
            "status": "pass",
            "mode": "off",
            "reason": payload.get("reason").cloned().unwrap_or(json!("Nix work is disabled")),
            "paths": [],
            "areas": {"direct": [], "dependents": [], "selected": []},
            "matrix": {"include": []},
            "areaChecks": false,
            "rootMode": "none",
            "rootSelectors": [],
            "rootSelectorsLinux": [],
            "rootCompanions": [],
            "rootCompanionsLinux": [],
            "rootDarwin": false,
            "rootLinux": false,
            "limaConfig": false,
            "flyShell": false,
            "rowCount": 0,
            "omissions": [],
            "fallback": Value::Null,
        }),
        Some("full") => {
            let paths_value = payload.get("paths").cloned().unwrap_or_else(|| json!([]));
            full_plan(
                &report,
                &inventory,
                "full",
                payload
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("full suite"),
                &paths_value,
            )
        }
        Some("scoped") => {
            let paths: Vec<String> = match payload.get("paths") {
                Some(Value::Array(items)) => items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect(),
                _ => Vec::new(),
            };
            if let Some(trigger) = full_path_reason(&paths, &inventory) {
                let mut result = full_plan(
                    &report,
                    &inventory,
                    "full",
                    payload.get("reason").and_then(Value::as_str).unwrap_or(""),
                    &Value::Array(paths.iter().cloned().map(Value::String).collect()),
                );
                result["reason"] = json!(format!(
                    "{trigger} is a full-suite trigger; running the full suite"
                ));
                result["fallback"] = json!("full-suite path");
                result
            } else {
                scoped_plan(
                    &report,
                    &inventory,
                    &dag,
                    &paths,
                    payload
                        .get("reason")
                        .and_then(Value::as_str)
                        .unwrap_or("scoped"),
                )
            }
        }
        _ => {
            return fail_plan(
                &[format!(
                    "dispatch plan has invalid mode {}",
                    py_repr(&requested)
                )],
                args,
            )
        }
    };
    if let Some(output) = &args.github_output {
        let mut handle = match open_append(output) {
            Ok(handle) => handle,
            Err(error) => {
                eprintln!("ci-plan: {error}");
                return 1;
            }
        };
        let bool_text = |value: &Value| {
            if py_truthy(value) {
                "true".to_string()
            } else {
                "false".to_string()
            }
        };
        let writes: Vec<(&str, String)> = vec![
            ("matrix", compact(&result["matrix"])),
            ("area-checks", bool_text(&result["areaChecks"])),
            (
                "root-mode",
                result["rootMode"].as_str().unwrap_or("none").to_string(),
            ),
            ("root-selectors", compact(&result["rootSelectors"])),
            (
                "root-selectors-linux",
                compact(&result["rootSelectorsLinux"]),
            ),
            ("darwin-companions", compact(&result["rootCompanions"])),
            ("linux-companions", compact(&result["rootCompanionsLinux"])),
            ("root-darwin", bool_text(&result["rootDarwin"])),
            ("root-linux", bool_text(&result["rootLinux"])),
            ("lima-config", bool_text(&result["limaConfig"])),
            ("fly-shell", bool_text(&result["flyShell"])),
        ];
        for (key, value) in writes {
            if let Err(error) = write_output_line(&mut handle, key, &value) {
                eprintln!("ci-plan: {error}");
                return 1;
            }
        }
    }
    if let Some(output) = &args.output {
        let _ = std::fs::write(output, format!("{}\n", pretty(&result)));
    }
    let summary = summary_lines(&payload, Some(&result), &inventory);
    emit_summary(&summary);
    println!("{}", pretty(&result));
    0
}

fn summary_lines(payload: &Value, result: Option<&Value>, inventory: &Value) -> Vec<String> {
    let _ = inventory;
    let mut lines = vec!["## CI Nix plan".to_string(), String::new()];
    let mode = match result {
        Some(result) => py_display(&result["mode"]),
        None => py_display(payload.get("mode").unwrap_or(&Value::Null)),
    };
    let reason = match result {
        Some(result) => py_display(&result["reason"]),
        None => py_display(payload.get("reason").unwrap_or(&Value::Null)),
    };
    lines.push(format!("- Mode: `{mode}`"));
    lines.push(format!("- Reason: {reason}"));
    let result = match result {
        Some(result) => result,
        None => {
            let count = payload
                .get("paths")
                .and_then(Value::as_array)
                .map(|items| items.len())
                .unwrap_or(0);
            lines.push(format!("- Changed paths: {count}"));
            return lines;
        }
    };
    let join_list = |value: &Value| -> String {
        let items: Vec<String> = value
            .as_array()
            .map(|items| items.iter().map(py_display).collect())
            .unwrap_or_default();
        if items.is_empty() {
            "none".to_string()
        } else {
            items.join(", ")
        }
    };
    lines.push(format!(
        "- Direct owners: {}",
        join_list(&result["areas"]["direct"])
    ));
    lines.push(format!(
        "- Dependents: {}",
        join_list(&result["areas"]["dependents"])
    ));
    lines.push(format!(
        "- Selected areas: {}",
        join_list(&result["areas"]["selected"])
    ));
    let row_labels: Vec<String> = result["matrix"]["include"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|row| {
                    format!(
                        "{}/{}",
                        py_display(&row["area"]),
                        py_display(&row["system"])
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let row_summary = if row_labels.is_empty() {
        "none".to_string()
    } else {
        row_labels.join(", ")
    };
    lines.push(format!(
        "- Area rows: {} ({row_summary})",
        py_display(&result["rowCount"])
    ));
    let root_selectors = result["rootSelectors"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let linux_selectors = result["rootSelectorsLinux"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    lines.push(format!(
        "- Root mode: `{}` ({} Darwin, {} Linux selectors)",
        py_display(&result["rootMode"]),
        root_selectors.len(),
        linux_selectors.len()
    ));
    if !root_selectors.is_empty() {
        lines.push(format!(
            "- Darwin root selectors: {}",
            root_selectors
                .iter()
                .map(py_display)
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let root_companions = result["rootCompanions"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if !root_companions.is_empty() {
        lines.push(format!(
            "- Darwin root companions: {}",
            root_companions
                .iter()
                .map(py_display)
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !linux_selectors.is_empty() {
        lines.push(format!(
            "- Linux root selectors: {}",
            linux_selectors
                .iter()
                .map(py_display)
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let linux_companions = result["rootCompanionsLinux"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if !linux_companions.is_empty() {
        lines.push(format!(
            "- Linux root companions: {}",
            linux_companions
                .iter()
                .map(py_display)
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let mut enabled_lanes = Vec::new();
    if py_truthy(&result["limaConfig"]) {
        enabled_lanes.push("lima-config");
    }
    if py_truthy(&result["flyShell"]) {
        enabled_lanes.push("fly-shell");
    }
    lines.push(format!(
        "- Dedicated lanes: {}",
        if enabled_lanes.is_empty() {
            "none".to_string()
        } else {
            enabled_lanes.join(", ")
        }
    ));
    let omissions = result
        .get("omissions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !omissions.is_empty() {
        lines.push(format!(
            "- Policy omissions: {}",
            omissions
                .iter()
                .map(omission_label)
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }
    if let Some(fallback) = result.get("fallback").filter(|value| py_truthy(value)) {
        lines.push(format!("- Fallback: {}", py_display(fallback)));
    }
    lines
}

fn emit_summary(lines: &[String]) {
    let path = match std::env::var("GITHUB_STEP_SUMMARY") {
        Ok(path) if !path.is_empty() => path,
        _ => return,
    };
    if let Ok(mut handle) = open_append(&path) {
        use std::io::Write;
        let _ = writeln!(handle, "{}", lines.join("\n"));
    }
}

struct CheckInventoryArgs {
    inventory: String,
    live: String,
    live_apps: Option<String>,
    system: String,
}

fn check_inventory(args: &CheckInventoryArgs) -> i32 {
    let inventory = match json_file(&args.inventory) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("ci-plan check-inventory: {error}");
            return 1;
        }
    };
    let mut failures = validate_inventory(&inventory, &args.system);
    let live_value = match json_file(&args.live) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("ci-plan check-inventory: {error}");
            return 1;
        }
    };
    let live: Vec<String> = match live_value.as_array() {
        Some(items) if items.iter().all(|item| item.is_string()) => items
            .iter()
            .map(|item| item.as_str().unwrap().to_string())
            .collect(),
        _ => {
            failures.push("live check inventory is not a list of names".to_string());
            Vec::new()
        }
    };
    let selectors = inventory
        .get("selectors")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let live_set: HashSet<String> = live.iter().cloned().collect();
    let mut ignored: HashSet<String> = HashSet::new();
    if args.system == "aarch64-linux" {
        if let Some(map) = inventory.get("linuxIgnored").and_then(Value::as_object) {
            ignored = map.keys().cloned().collect();
        }
        let mut extra: Vec<String> = ignored
            .iter()
            .filter(|name| !live_set.contains(*name))
            .cloned()
            .collect();
        extra.sort();
        for name in extra {
            failures.push(format!(
                "linuxIgnored check '{name}' is not live on aarch64-linux"
            ));
        }
    }
    let mut missing: Vec<String> = live_set
        .iter()
        .filter(|name| !selectors.contains_key(*name) && !ignored.contains(*name))
        .cloned()
        .collect();
    missing.sort();
    for name in missing {
        failures.push(format!(
            "live check '{name}' is missing from the root check inventory"
        ));
    }
    let selector_names: HashSet<String> = selectors.keys().cloned().collect();
    let target: HashSet<String> = selectors
        .iter()
        .filter(|(_, entry)| {
            entry.is_object()
                && entry.get("lane").and_then(Value::as_str) == Some("root")
                && root_system_value(entry).as_str() == Some(args.system.as_str())
        })
        .map(|(name, _)| name.clone())
        .collect();
    let mut not_live: Vec<String> = target
        .iter()
        .filter(|name| !live_set.contains(*name))
        .cloned()
        .collect();
    not_live.sort();
    for name in not_live {
        failures.push(format!(
            "inventory selector '{name}' is not live on {}",
            args.system
        ));
    }
    let mut live_apps: Option<HashSet<String>> = None;
    if let Some(apps_path) = &args.live_apps {
        match json_file(apps_path) {
            Ok(value) => match value.as_array() {
                Some(items) if items.iter().all(|item| item.is_string()) => {
                    live_apps = Some(
                        items
                            .iter()
                            .map(|item| item.as_str().unwrap().to_string())
                            .collect(),
                    );
                }
                _ => failures.push("live app inventory is not a list of names".to_string()),
            },
            Err(error) => {
                eprintln!("ci-plan check-inventory: {error}");
                return 1;
            }
        }
    }
    if let Some(live_apps) = &live_apps {
        let mut overlap: Vec<String> = target
            .iter()
            .filter(|name| live_set.contains(*name))
            .cloned()
            .collect();
        overlap.sort();
        for name in overlap {
            if let Some(entry) = selectors.get(&name) {
                for companion in selector_companions(entry) {
                    let companion_name = py_display(&companion);
                    if !live_apps.contains(&companion_name) {
                        failures.push(format!(
                            "companion '{companion_name}' for selector '{name}' is not live as an app on {}",
                            args.system
                        ));
                    }
                }
            }
        }
    }
    let build_filter = inventory
        .get("buildFilter")
        .and_then(Value::as_str)
        .unwrap_or("$^");
    let compiled =
        Regex::new(&format!("^(?:{build_filter})")).unwrap_or_else(|_| Regex::new("a^").unwrap());
    for (name, entry) in &selectors {
        let filtered = compiled.is_match(name);
        let lane = entry.get("lane").and_then(Value::as_str).unwrap_or("");
        if lane == "root" && filtered {
            failures.push(format!("root selector '{name}' matches the build filter"));
        }
        if (lane == "excluded" || lane == "lima-config") && !filtered {
            failures.push(format!(
                "excluded selector '{name}' does not match the build filter"
            ));
        }
    }
    let _ = selector_names;
    if !failures.is_empty() {
        for failure in failures {
            eprintln!("ci-plan check-inventory: {failure}");
        }
        return 1;
    }
    println!(
        "ci-plan check-inventory: {} live checks match the inventory",
        live_set.len()
    );
    0
}

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_string())
}

pub fn main(argv: &[String]) -> i32 {
    let mut reader = ArgReader::new(argv);
    let command = match reader.next() {
        Some(Arg::Positional(value)) => value,
        _ => {
            eprintln!(
                "usage: ci-plan <dispatch|plan|check-inventory|verify-lockfile-hashes|update-lockfile-hashes> [options]"
            );
            return 2;
        }
    };
    match command.as_str() {
        "dispatch" => {
            let mut args = DispatchArgs {
                repo: ".".to_string(),
                root_checks: ".github/ci-root-checks.json".to_string(),
                lockfile_hashes: ".github/ci-lockfile-hashes.json".to_string(),
                event: env_or("EVENT_NAME", ""),
                action: env_or("ACTION", ""),
                labels: env_or("LABELS", ""),
                stack_position: env_or("STACK_POSITION", ""),
                stack_size: env_or("STACK_SIZE", ""),
                stack_present: env_or("STACK_PRESENT", "").to_lowercase() == "true",
                base_sha: env_or("BASE_SHA", ""),
                head_sha: env_or("HEAD_SHA", ""),
                merge_sha: env_or("MERGE_SHA", ""),
                system: DEFAULT_ROOT_SYSTEM.to_string(),
                github_output: None,
            };
            while let Some(arg) = reader.next() {
                match arg {
                    Arg::Flag(flag) => match flag.as_str() {
                        "--repo" => args.repo = reader.value("--repo").unwrap_or_default(),
                        "--root-checks" => {
                            args.root_checks = reader.value("--root-checks").unwrap_or_default()
                        }
                        "--lockfile-hashes" => {
                            args.lockfile_hashes =
                                reader.value("--lockfile-hashes").unwrap_or_default()
                        }
                        "--event" => args.event = reader.value("--event").unwrap_or_default(),
                        "--action" => args.action = reader.value("--action").unwrap_or_default(),
                        "--labels" => args.labels = reader.value("--labels").unwrap_or_default(),
                        "--pr-author" => {
                            let _ = reader.value("--pr-author");
                        }
                        "--stack-position" => {
                            args.stack_position =
                                reader.value("--stack-position").unwrap_or_default()
                        }
                        "--stack-size" => {
                            args.stack_size = reader.value("--stack-size").unwrap_or_default()
                        }
                        "--stack-present" => args.stack_present = true,
                        "--base-sha" => {
                            args.base_sha = reader.value("--base-sha").unwrap_or_default()
                        }
                        "--head-sha" => {
                            args.head_sha = reader.value("--head-sha").unwrap_or_default()
                        }
                        "--merge-sha" => {
                            args.merge_sha = reader.value("--merge-sha").unwrap_or_default()
                        }
                        "--system" => args.system = reader.value("--system").unwrap_or_default(),
                        "--github-output" => {
                            args.github_output = reader.value("--github-output").ok()
                        }
                        other => {
                            eprintln!("ci-plan dispatch: unknown option {other}");
                            return 2;
                        }
                    },
                    Arg::Positional(value) => {
                        eprintln!("ci-plan dispatch: unexpected argument '{value}'");
                        return 2;
                    }
                }
            }
            dispatch(&args)
        }
        "plan" => {
            let mut args = PlanArgs {
                root_checks: ".github/ci-root-checks.json".to_string(),
                plan: String::new(),
                matrix: String::new(),
                dag: String::new(),
                output: None,
                github_output: None,
            };
            while let Some(arg) = reader.next() {
                match arg {
                    Arg::Flag(flag) => match flag.as_str() {
                        "--root-checks" => {
                            args.root_checks = reader.value("--root-checks").unwrap_or_default()
                        }
                        "--plan" => args.plan = reader.value("--plan").unwrap_or_default(),
                        "--matrix" => args.matrix = reader.value("--matrix").unwrap_or_default(),
                        "--dag" => args.dag = reader.value("--dag").unwrap_or_default(),
                        "--output" => args.output = reader.value("--output").ok(),
                        "--github-output" => {
                            args.github_output = reader.value("--github-output").ok()
                        }
                        other => {
                            eprintln!("ci-plan plan: unknown option {other}");
                            return 2;
                        }
                    },
                    Arg::Positional(value) => {
                        eprintln!("ci-plan plan: unexpected argument '{value}'");
                        return 2;
                    }
                }
            }
            plan_command(&args)
        }
        "check-inventory" => {
            let mut args = CheckInventoryArgs {
                inventory: ".github/ci-root-checks.json".to_string(),
                live: String::new(),
                live_apps: None,
                system: DEFAULT_ROOT_SYSTEM.to_string(),
            };
            while let Some(arg) = reader.next() {
                match arg {
                    Arg::Flag(flag) => match flag.as_str() {
                        "--inventory" => {
                            args.inventory = reader.value("--inventory").unwrap_or_default()
                        }
                        "--live" => args.live = reader.value("--live").unwrap_or_default(),
                        "--live-apps" => args.live_apps = reader.value("--live-apps").ok(),
                        "--system" => args.system = reader.value("--system").unwrap_or_default(),
                        other => {
                            eprintln!("ci-plan check-inventory: unknown option {other}");
                            return 2;
                        }
                    },
                    Arg::Positional(value) => {
                        eprintln!("ci-plan check-inventory: unexpected argument '{value}'");
                        return 2;
                    }
                }
            }
            check_inventory(&args)
        }
        "update-lockfile-hashes" => {
            let mut args = UpdateArgs {
                root: ".".to_string(),
                inventory: ".github/ci-lockfile-hashes.json".to_string(),
                base: String::new(),
                head: "HEAD".to_string(),
                run_id: "local".to_string(),
                system: DEFAULT_ROOT_SYSTEM.to_string(),
                nix: "nix".to_string(),
            };
            while let Some(arg) = reader.next() {
                match arg {
                    Arg::Flag(flag) => match flag.as_str() {
                        "--root" => args.root = reader.value("--root").unwrap_or_default(),
                        "--inventory" => {
                            args.inventory = reader.value("--inventory").unwrap_or_default()
                        }
                        "--base" => args.base = reader.value("--base").unwrap_or_default(),
                        "--head" => args.head = reader.value("--head").unwrap_or_default(),
                        "--run-id" => args.run_id = reader.value("--run-id").unwrap_or_default(),
                        "--system" => args.system = reader.value("--system").unwrap_or_default(),
                        "--nix" => args.nix = reader.value("--nix").unwrap_or_default(),
                        other => {
                            eprintln!("ci-plan update-lockfile-hashes: unknown option {other}");
                            return 2;
                        }
                    },
                    Arg::Positional(value) => {
                        eprintln!("ci-plan update-lockfile-hashes: unexpected argument '{value}'");
                        return 2;
                    }
                }
            }
            update_lockfile_hashes(&args)
        }
        "verify-lockfile-hashes" => {
            let mut args = VerifyArgs {
                root: ".".to_string(),
                inventory: ".github/ci-lockfile-hashes.json".to_string(),
                packages: String::new(),
                triggers: "{}".to_string(),
                run_id: "local".to_string(),
                system: DEFAULT_ROOT_SYSTEM.to_string(),
                nix: "nix".to_string(),
                update: false,
            };
            while let Some(arg) = reader.next() {
                match arg {
                    Arg::Flag(flag) => match flag.as_str() {
                        "--root" => args.root = reader.value("--root").unwrap_or_default(),
                        "--inventory" => {
                            args.inventory = reader.value("--inventory").unwrap_or_default()
                        }
                        "--packages" => {
                            args.packages = reader.value("--packages").unwrap_or_default()
                        }
                        "--triggers" => {
                            args.triggers = reader.value("--triggers").unwrap_or_default()
                        }
                        "--run-id" => args.run_id = reader.value("--run-id").unwrap_or_default(),
                        "--system" => args.system = reader.value("--system").unwrap_or_default(),
                        "--nix" => args.nix = reader.value("--nix").unwrap_or_default(),
                        "--update" => args.update = true,
                        other => {
                            eprintln!("ci-plan verify-lockfile-hashes: unknown option {other}");
                            return 2;
                        }
                    },
                    Arg::Positional(value) => {
                        eprintln!("ci-plan verify-lockfile-hashes: unexpected argument '{value}'");
                        return 2;
                    }
                }
            }
            verify_lockfile_hashes(&args)
        }
        other => {
            eprintln!("ci-plan: unknown command '{other}'");
            2
        }
    }
}
