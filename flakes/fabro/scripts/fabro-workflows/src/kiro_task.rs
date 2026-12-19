use crate::common::{run as common_run, run_allow, run_raw};
use regex::Regex;
use serde_json::json;
use std::collections::BTreeSet;

const FLAKES_DIR: &str = "flakes";
const AREA_ENTRYPOINTS: &[&str] = &["flake.nix", "flake.lock", "area.json"];

#[derive(Clone)]
struct Group {
    name: String,
    area: Option<String>,
    paths: Vec<String>,
    claims: Vec<String>,
    claim_patterns: Vec<String>,
}

fn kt_prefix(message: String) -> String {
    format!("kiro-task boundary: {message}")
}

fn run_kt<S: AsRef<str>>(args: &[S]) -> Result<String, String> {
    common_run(args).map_err(kt_prefix)
}

fn static_groups() -> Vec<Group> {
    vec![
        Group {
            name: "flake".to_string(),
            area: None,
            paths: vec!["flake.nix".to_string(), "flake.lock".to_string()],
            claims: [
                "flake.nix", "flake.lock", "flake input","flake inputs",
                "flake output", "flake outputs", "flake entry", "flake app",
                "flake apps", "flake package", "flake packages", "flake wiring",
                "to the flake", "in the flake", "checks.<system>.",
            ]
            .iter()
            .map(|value| value.to_string())
            .collect(),
            claim_patterns: vec![
                r"(?:add|adds|adding|register|registers|registering|wire|wires|wiring|bind|binds|binding|expose|exposes|exposing|declare|declares|declaring|pin|pins|pinning|update|updates|updating|extend|extends|extending|thread|threads|threading)\s+[^\n]{0,60}?flake\s+(?:inputs?|outputs?|entries?|entry|lock|apps?|packages?)".to_string(),
                r"(?:add|adds|register|registers|wire|wires|bind|binds|expose|exposes)\s+[^\n]{0,40}?flake\s+checks?".to_string(),
                r"(?:add|adds|register|registers|wire|wires|bind|binds|expose|exposes)\s+[^\n]{0,60}?checks[.`]".to_string(),
                r"\b(?:extend|extends|extending)\s+the\s+same\s+check\b".to_string(),
                r"fails?\s+[^\n]{0,80}?flake\s+checks?\b".to_string(),
                r"(?<!nix )flake checks\b".to_string(),
            ],
        },
        Group {
            name: "personal-host".to_string(),
            area: None,
            paths: vec!["configurations/personal/default.nix".to_string()],
            claims: [
                "personal host",
                "personal-host",
                "personal/default.nix",
            ]
            .iter()
            .map(|value| value.to_string())
            .collect(),
            claim_patterns: Vec::new(),
        },
    ]
}

fn area_group(area: &str) -> Group {
    let prefix = format!("{FLAKES_DIR}/{area}/");
    Group {
        name: format!("area-{area}"),
        area: Some(area.to_string()),
        paths: AREA_ENTRYPOINTS
            .iter()
            .map(|name| format!("{prefix}{name}"))
            .collect(),
        claims: vec![prefix],
        claim_patterns: vec![format!("AREA:{area}")],
    }
}

fn discover_areas(paths: &[String]) -> Vec<String> {
    let mut areas = BTreeSet::new();
    if let Ok(entries) = std::fs::read_dir(FLAKES_DIR) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            if AREA_ENTRYPOINTS
                .iter()
                .any(|name| path.join(name).is_file())
            {
                if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                    areas.insert(name.to_string());
                }
            }
        }
    }
    let area_path_re = Regex::new(r"^flakes/([^/]+)/(?:flake\.nix|flake\.lock|area\.json)$")
        .expect("area path regex");
    for path in paths {
        if let Some(captures) = area_path_re.captures(path) {
            areas.insert(captures[1].to_string());
        }
    }
    let id_re = Regex::new(r"^[a-z0-9][a-z0-9._-]*$").expect("area id regex");
    areas
        .into_iter()
        .filter(|area| id_re.is_match(area))
        .collect()
}

fn protected_groups(paths: &[String]) -> Vec<Group> {
    let mut groups = static_groups();
    groups.extend(
        discover_areas(paths)
            .into_iter()
            .map(|area| area_group(&area)),
    );
    groups
}

fn protected_group<'a>(path: &str, groups: &'a [Group]) -> Option<&'a Group> {
    for group in groups {
        for candidate in &group.paths {
            if candidate.ends_with('/') {
                if path.starts_with(candidate) {
                    return Some(group);
                }
            } else if path == candidate {
                return Some(group);
            }
        }
    }
    None
}

fn area_claim(area: &str, haystack: &str) -> bool {
    let needle = format!("area-{area}");
    let bytes = haystack.as_bytes();
    for (index, _) in haystack.match_indices(&needle) {
        let before_ok = if index == 0 {
            true
        } else {
            let ch = bytes[index - 1] as char;
            !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
        };
        let end = index + needle.len();
        let after_ok = if end >= bytes.len() {
            true
        } else {
            let ch = bytes[end] as char;
            !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
        };
        if before_ok && after_ok {
            return true;
        }
    }
    false
}

fn pattern_matches(pattern: &str, haystack: &str) -> bool {
    if let Some(area) = pattern.strip_prefix("AREA:") {
        return area_claim(area, haystack);
    }
    if pattern == r"(?<!nix )flake checks\b" {
        let re = Regex::new(r"flake checks\b").expect("flake checks regex");
        for found in re.find_iter(haystack) {
            let start = found.start();
            let before = if start >= 4 {
                &haystack[start - 4..start]
            } else {
                ""
            };
            if before != "nix " {
                return true;
            }
        }
        return false;
    }
    Regex::new(pattern)
        .map(|re| re.is_match(haystack))
        .unwrap_or(false)
}

fn claimed_groups(spec: &str, task_block: &str, groups: &[Group]) -> BTreeSet<String> {
    let text = format!("{}\n{}", spec, task_block).to_lowercase();
    let flakes_re = Regex::new(r"flakes/[^/\s]+/\S*").expect("flakes path regex");
    let root_text = flakes_re.replace_all(&text, " ").to_string();
    let mut claimed = BTreeSet::new();
    for group in groups {
        let haystack = if group.area.is_some() {
            &text
        } else {
            &root_text
        };
        if group.claims.iter().any(|claim| haystack.contains(claim)) {
            claimed.insert(group.name.clone());
        } else if group
            .claim_patterns
            .iter()
            .any(|pattern| pattern_matches(pattern, haystack))
        {
            claimed.insert(group.name.clone());
        } else if group
            .paths
            .iter()
            .any(|path| haystack.contains(path.trim_end_matches('/')))
        {
            claimed.insert(group.name.clone());
        }
    }
    claimed
}

fn task_text(spec: &str, task: &str, baseline: &str) -> Result<String, String> {
    let path = format!(".kiro/specs/{spec}/tasks.md");
    let show = format!("{baseline}:{path}");
    let output = run_raw(&["git", "show", show.as_str()]).map_err(kt_prefix)?;
    if !output.status.success() {
        return Err(format!(
            "kiro-task boundary: {path} is not readable at {}; is the spec name correct?",
            &baseline[..baseline.len().min(12)]
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    let task_re = Regex::new(r"^- \[([ x])\]\*? (\d+(?:\.\d+)?)\.? (.*)$").expect("task regex");
    let Some(start) = lines.iter().position(|line| {
        task_re
            .captures(line)
            .map(|captures| captures.get(2).map(|m| m.as_str()) == Some(task))
            .unwrap_or(false)
    }) else {
        return Err(format!(
            "kiro-task boundary: task {task} not found in {path}"
        ));
    };
    let mut block = vec![lines[start].to_string()];
    let mut fenced = false;
    for line in lines.iter().skip(start + 1) {
        if task_re.is_match(line) {
            break;
        }
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if !fenced {
            block.push(line.to_string());
        }
    }
    Ok(block.join("\n"))
}

fn changed_paths(baseline: &str) -> Result<BTreeSet<String>, String> {
    let mut paths = BTreeSet::new();
    let diff = run_kt(&["git", "diff", "--name-only", "--no-renames", baseline])?;
    for line in diff.lines() {
        if !line.is_empty() {
            paths.insert(line.to_string());
        }
    }
    let untracked = run_kt(&["git", "ls-files", "--others", "--exclude-standard"])?;
    for line in untracked.lines() {
        if !line.is_empty() {
            paths.insert(line.to_string());
        }
    }
    Ok(paths)
}

fn tracked_at(baseline: &str, path: &str) -> bool {
    let spec = format!("{baseline}:{path}");
    run_raw(&["git", "cat-file", "-e", spec.as_str()])
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn revert(baseline: &str, path: &str) -> Result<(), String> {
    if tracked_at(baseline, path) {
        run_kt(&["git", "checkout", baseline, "--", path])?;
        return Ok(());
    }
    if let Ok(metadata) = std::fs::symlink_metadata(path) {
        if !metadata.is_dir() {
            let _ = std::fs::remove_file(path);
        }
    }
    let _ = run_allow(&[
        "git",
        "rm",
        "--cached",
        "--ignore-unmatch",
        "-q",
        "--",
        path,
    ]);
    Ok(())
}

fn boundary(spec: &str, task: &str, baseline: &str) -> Result<(), String> {
    let baseline = baseline.trim();
    if spec.is_empty() || task.is_empty() {
        return Err(format!(
            "kiro-task boundary: inputs spec={spec:?} task={task:?} must both be set"
        ));
    }
    let baseline_re = Regex::new(r"^[0-9a-f]{7,40}$").expect("baseline regex");
    if !baseline_re.is_match(baseline) {
        return Err(format!(
            "kiro-task boundary: baseline_sha {baseline:?} is not a commit id; the guard stage must run first"
        ));
    }
    let commit = format!("{baseline}^{{commit}}");
    run_kt(&["git", "rev-parse", "--verify", commit.as_str()])?;

    let changed: Vec<String> = changed_paths(baseline)?.into_iter().collect();
    let groups = protected_groups(&changed);
    let claimed = claimed_groups(spec, &task_text(spec, task, baseline)?, &groups);
    let mut reverted = Vec::new();
    let mut kept = Vec::new();
    for path in &changed {
        let Some(group) = protected_group(path, &groups) else {
            continue;
        };
        if claimed.contains(&group.name) {
            kept.push(path.clone());
        } else {
            revert(baseline, path)?;
            reverted.push(path.clone());
        }
    }
    let remaining: Vec<String> = changed
        .iter()
        .filter(|path| {
            protected_group(path, &groups)
                .map(|group| !claimed.contains(&group.name))
                .unwrap_or(false)
                && !reverted.iter().any(|item| item == *path)
        })
        .cloned()
        .collect();
    if !remaining.is_empty() {
        return Err(format!(
            "kiro-task boundary: shared-infrastructure paths still differ from {}: {}",
            &baseline[..baseline.len().min(12)],
            remaining.join(", ")
        ));
    }
    let status = if !reverted.is_empty() {
        "reverted"
    } else if !kept.is_empty() {
        "claimed"
    } else {
        "clean"
    };
    let updates = json!({
        "boundary_status": status,
        "boundary_reverted": reverted.join(","),
        "boundary_protected": kept.join(","),
    });
    eprintln!(
        "kiro-task boundary: status={status} reverted={} claimed={}",
        reverted.len(),
        kept.len()
    );
    println!(
        "{}",
        serde_json::to_string(&json!({"outcome": "succeeded", "context_updates": updates}))
            .expect("JSON serialization")
    );
    Ok(())
}

fn reset() -> Result<(), String> {
    let mut reverted = Vec::new();
    let changed: Vec<String> = changed_paths("HEAD")?.into_iter().collect();
    let groups = protected_groups(&changed);
    for path in &changed {
        if protected_group(path, &groups).is_some() {
            revert("HEAD", path)?;
            reverted.push(path.clone());
        }
    }
    eprintln!(
        "kiro-task boundary: reset {} shared-infrastructure path(s) at run start",
        reverted.len()
    );
    println!(
        "{}",
        serde_json::to_string(&json!({
            "outcome": "succeeded",
            "context_updates": {"boundary_reset": reverted.join(",")},
        }))
        .expect("JSON serialization")
    );
    Ok(())
}

pub fn run(args: &[String]) -> Result<(), String> {
    if args.len() == 1 && args[0] == "reset" {
        return reset();
    }
    if args.len() == 3 && args[0] == "boundary" {
        use std::io::Read;
        let mut baseline = String::new();
        std::io::stdin()
            .read_to_string(&mut baseline)
            .map_err(|error| format!("failed to read stdin: {error}"))?;
        return boundary(&args[1], &args[2], &baseline);
    }
    Err(
        "usage: tools.py reset | tools.py boundary <spec> <task> (baseline_sha on stdin)"
            .to_string(),
    )
}
