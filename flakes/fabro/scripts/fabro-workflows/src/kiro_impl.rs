use crate::common::{
    commit_ident_args, context_updates, detect_trunk, http_send, http_send_with_timeout,
    origin_repo, print_context, run as run_cmd, run_allow, run_output, run_with_env, stderr_trim,
    stdout_trim, truncate_chars, urlencode_plus, write_json,
};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const STATE_PATH: &str = ".git/kiro-impl-state.json";

fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        other => other.to_string(),
    }
}

fn value_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
        Some(Value::Number(number)) => number.as_i64() != Some(0),
    }
}

fn short_sha(sha: &str) -> String {
    sha.chars().take(12).collect()
}

fn ok<S: AsRef<str>>(args: &[S]) -> bool {
    matches!(run_output(args), Ok(output) if output.status.success())
}

fn load_state() -> Result<Value, String> {
    crate::common::read_json(STATE_PATH)
}

fn save_state(state: &Value) -> Result<(), String> {
    write_json(STATE_PATH, state)
}

fn resolve_conflicts_take_theirs() -> Result<bool, String> {
    let paths: Vec<String> = run_allow(&["git", "diff", "--name-only", "--diff-filter=U"])
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect();
    if paths.is_empty() {
        return Ok(false);
    }
    for path in &paths {
        let checkout = run_output(&["git", "checkout", "--theirs", "--", path.as_str()])?;
        if checkout.status.success() {
            run_cmd(&["git", "add", "--", path.as_str()])?;
        } else {
            let _ = run_allow(&["git", "rm", "-q", "--", path.as_str()]);
            let _ = run_allow(&["git", "add", "--", path.as_str()]);
        }
    }
    Ok(true)
}

fn merge_ref(sha: &str) -> Result<(), String> {
    let envs = vec![("GIT_EDITOR", "true".to_string())];
    let mut args: Vec<String> = vec!["git".to_string()];
    args.extend(commit_ident_args());
    args.push("merge".to_string());
    if !ok(&["git", "merge-base", "HEAD", sha]) {
        args.push("--allow-unrelated-histories".to_string());
    }
    args.extend([
        "--no-edit".to_string(),
        "-X".to_string(),
        "theirs".to_string(),
        sha.to_string(),
    ]);
    let mut output = run_with_env(&args, &envs)?;
    while !output.status.success() {
        if !resolve_conflicts_take_theirs()? {
            let detail = {
                let stderr = stderr_trim(&output);
                if !stderr.is_empty() {
                    stderr
                } else {
                    stdout_trim(&output)
                }
            };
            return Err(format!("merge of {} failed: {detail}", short_sha(sha)));
        }
        let mut commit: Vec<String> = vec!["git".to_string()];
        commit.extend(commit_ident_args());
        commit.extend(["commit".to_string(), "--no-edit".to_string()]);
        output = run_with_env(&commit, &envs)?;
    }
    Ok(())
}

fn rebase_branch(sha: &str, new_base: &str, old_base: &str) -> Result<String, String> {
    let envs = vec![("GIT_EDITOR", "true".to_string())];
    let mut args: Vec<String> = vec!["git".to_string()];
    args.extend(commit_ident_args());
    args.extend([
        "rebase".to_string(),
        "-X".to_string(),
        "theirs".to_string(),
        "--onto".to_string(),
        new_base.to_string(),
        old_base.to_string(),
        sha.to_string(),
    ]);
    let mut output = run_with_env(&args, &envs)?;
    while !output.status.success() {
        if !resolve_conflicts_take_theirs()? {
            let _ = run_output(&["git", "rebase", "--abort"]);
            let detail = {
                let stderr = stderr_trim(&output);
                if !stderr.is_empty() {
                    stderr
                } else {
                    stdout_trim(&output)
                }
            };
            return Err(format!(
                "rebase of {} onto {} failed: {detail}",
                short_sha(sha),
                short_sha(new_base)
            ));
        }
        let mut cont: Vec<String> = vec!["git".to_string()];
        cont.extend(commit_ident_args());
        cont.extend(["rebase".to_string(), "--continue".to_string()]);
        output = run_with_env(&cont, &envs)?;
    }
    run_cmd(&["git", "rev-parse", "HEAD"])
}

fn fetch_branch(refname: &str) -> Result<String, String> {
    let refspec = format!("refs/heads/{refname}");
    run_cmd(&["git", "fetch", "--quiet", "origin", refspec.as_str()])?;
    run_cmd(&["git", "rev-parse", "FETCH_HEAD"])
}

fn prepare(args: &[String]) -> Result<(), String> {
    let spec = args.first().cloned().unwrap_or_default();
    let base = args.get(1).cloned().unwrap_or_default();
    let trunk_in = args.get(2).cloned().unwrap_or_default();
    if spec.is_empty() {
        return Err("input 'spec' is empty; pass -I spec=<kiro spec name>".to_string());
    }

    let mut state = if std::path::Path::new(STATE_PATH).exists() {
        std::fs::read_to_string(STATE_PATH)
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
    } else {
        None
    };

    run_cmd(&["git", "fetch", "--prune", "--quiet", "origin"])?;
    if run_allow(&["git", "rev-parse", "--is-shallow-repository"]) == "true" {
        run_cmd(&["git", "fetch", "--quiet", "--unshallow", "origin"])?;
    }

    if state.is_none() {
        let trunk = if !trunk_in.is_empty() {
            trunk_in.clone()
        } else {
            detect_trunk()
        };
        let mut layers = Vec::new();
        let pattern = format!(
            r"^refs/heads/stack/{rewritten}/(\d+)-(.+)$",
            rewritten = regex::escape(&spec)
        );
        let re = Regex::new(&pattern).map_err(|error| error.to_string())?;
        let wildcard = format!("refs/heads/stack/{spec}/*");
        let remote_layers =
            run_allow(&["git", "ls-remote", "--heads", "origin", wildcard.as_str()]);
        for line in remote_layers.lines() {
            let mut parts = line.splitn(2, '\t');
            let sha = parts.next().unwrap_or("");
            let refname = parts.next().unwrap_or("");
            let Some(captures) = re.captures(refname) else {
                continue;
            };
            let layer = captures[1].parse::<i64>().unwrap_or(0);
            let task = captures[2].to_string();
            let branch = refname
                .strip_prefix("refs/heads/")
                .unwrap_or(refname)
                .to_string();
            layers.push(json!({
                "layer": layer,
                "task": task,
                "branch": branch,
                "sha": sha,
            }));
        }
        layers.sort_by_key(|layer| layer.get("layer").and_then(Value::as_i64).unwrap_or(0));
        let feedback_needed = !layers.is_empty();
        state = Some(json!({
            "spec": spec,
            "trunk": trunk,
            "layers": layers,
            "pending": [],
            "current": null,
            "feedback_needed": feedback_needed,
        }));
    }

    let mut state = state.expect("state initialized");
    let trunk = state
        .get("trunk")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let trunk_sha = fetch_branch(&trunk)?;
    let head_ref = run_allow(&["git", "symbolic-ref", "-q", "--short", "HEAD"]);
    let head_sha = run_cmd(&["git", "rev-parse", "HEAD"])?;
    let mut new_base = trunk_sha.clone();
    let mut layers = state
        .get("layers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for layer in layers.iter_mut() {
        let branch = layer
            .get("branch")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let branch_sha = fetch_branch(&branch)?;
        let parent_ref = format!("{branch_sha}^");
        let old_base = run_allow(&["git", "rev-parse", parent_ref.as_str()]);
        if ok(&[
            "git",
            "merge-base",
            "--is-ancestor",
            branch_sha.as_str(),
            trunk_sha.as_str(),
        ]) {
            layer["sha"] = json!(branch_sha);
            new_base = trunk_sha.clone();
            continue;
        }
        if old_base.is_empty() || old_base == new_base {
            layer["sha"] = json!(branch_sha);
            new_base = branch_sha;
            continue;
        }
        let rebased = rebase_branch(&branch_sha, &new_base, &old_base)?;
        if rebased == new_base {
            layer["sha"] = json!(branch_sha);
            continue;
        }
        if rebased != branch_sha {
            let lease = format!("--force-with-lease=refs/heads/{branch}:{branch_sha}");
            let refspec = format!("{rebased}:refs/heads/{branch}");
            run_cmd(&[
                "git",
                "push",
                "--quiet",
                lease.as_str(),
                "origin",
                refspec.as_str(),
            ])?;
        }
        layer["sha"] = json!(rebased);
        new_base = rebased;
    }
    state["layers"] = Value::Array(layers);

    if !head_ref.is_empty() {
        run_cmd(&["git", "checkout", "--quiet", head_ref.as_str()])?;
    } else {
        run_cmd(&["git", "checkout", "--quiet", "--detach", head_sha.as_str()])?;
    }

    let last_branch = state
        .get("layers")
        .and_then(Value::as_array)
        .and_then(|layers| layers.last())
        .and_then(|layer| layer.get("branch"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let resume_ref = if !base.is_empty() { base } else { last_branch };
    if !resume_ref.is_empty() {
        let sha = fetch_branch(&resume_ref)?;
        merge_ref(&sha)?;
    }

    let tasks_path = format!(".kiro/specs/{spec}/tasks.md");
    if !std::path::Path::new(&tasks_path).is_file() {
        return Err(format!(
            "missing {tasks_path}; is the spec name correct and committed on this branch?"
        ));
    }
    let content = std::fs::read_to_string(&tasks_path)
        .map_err(|error| format!("cannot read {tasks_path}: {error}"))?;
    let lines: Vec<&str> = content.lines().collect();
    let task_re = Regex::new(r"^- \[([ x])\]\*? (\d+(?:\.\d+)?)\.? (.*)$")
        .map_err(|error| error.to_string())?;
    let annotation_re =
        Regex::new(r"^\s+[-*+]\s+_Blocked:\s+\S").map_err(|error| error.to_string())?;
    let fence_re = Regex::new(r"^\s*(```|~~~)").map_err(|error| error.to_string())?;

    let mut entries: Vec<Value> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let Some(captures) = task_re.captures(lines[i]) else {
            i += 1;
            continue;
        };
        let mut block: Vec<&str> = Vec::new();
        let mut fence = false;
        let mut j = i + 1;
        while j < lines.len() && !task_re.is_match(lines[j]) {
            let line = lines[j];
            if fence_re.is_match(line) {
                fence = !fence;
            } else if !fence {
                block.push(line);
            }
            j += 1;
        }
        let blocked_line = block
            .iter()
            .find(|line| annotation_re.is_match(line))
            .copied()
            .unwrap_or("");
        entries.push(json!({
            "checked": &captures[1] == "x",
            "id": captures[2].to_string(),
            "text": captures[3].trim(),
            "blocked": !blocked_line.is_empty(),
            "blocked_reason": blocked_line.trim(),
        }));
        i = j;
    }

    let mut major_ids_with_subs: BTreeSet<String> = BTreeSet::new();
    for entry in &entries {
        let id = entry.get("id").map(value_text).unwrap_or_default();
        if let Some((major, _)) = id.split_once('.') {
            major_ids_with_subs.insert(major.to_string());
        }
    }

    let mut pending: Vec<String> = Vec::new();
    let mut blocked_open: Vec<(String, String)> = Vec::new();
    for entry in &entries {
        if entry
            .get("checked")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        let id = entry.get("id").map(value_text).unwrap_or_default();
        if !id.contains('.') && major_ids_with_subs.contains(&id) {
            continue;
        }
        if entry
            .get("blocked")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            blocked_open.push((
                id,
                entry
                    .get("blocked_reason")
                    .map(value_text)
                    .unwrap_or_default(),
            ));
            continue;
        }
        pending.push(id);
    }
    if !blocked_open.is_empty() {
        let details = blocked_open
            .iter()
            .map(|(id, reason)| format!("{id} ({reason})"))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "task(s) {details} are marked _Blocked:_ in {tasks_path}; clear the annotation or check the task before running"
        ));
    }

    let tasks_total = entries
        .iter()
        .filter(|entry| {
            let id = entry.get("id").map(value_text).unwrap_or_default();
            id.contains('.') || !major_ids_with_subs.contains(&id)
        })
        .count();
    state["pending"] = json!(pending);
    state["tasks_total"] = json!(tasks_total);
    save_state(&state)?;

    let layers_count = state
        .get("layers")
        .and_then(Value::as_array)
        .map(|layers| layers.len())
        .unwrap_or(0);
    eprintln!(
        "kiro-impl prepare: spec={spec} trunk={} layers={layers_count} pending={}",
        state.get("trunk").map(value_text).unwrap_or_default(),
        pending.len()
    );
    print_context(context_updates(json!({
        "has_pending": if pending.is_empty() { "false" } else { "true" },
        "pending_count": pending.len().to_string(),
        "resume_layers": layers_count.to_string(),
    })));
    Ok(())
}

fn pick() -> Result<(), String> {
    if !std::path::Path::new(STATE_PATH).exists() {
        return Err(format!(
            "state file {STATE_PATH} is missing; prepare must run first"
        ));
    }
    let mut state = load_state()?;
    if value_truthy(state.get("current")) {
        let task = state
            .pointer("/current/task")
            .map(value_text)
            .unwrap_or_default();
        return Err(format!(
            "a dispatch is already recorded in 'current' (task {task}); integrate it or clear it before picking a new task"
        ));
    }
    let pending: Vec<String> = state
        .get("pending")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(value_text).collect())
        .unwrap_or_default();
    if pending.is_empty() {
        save_state(&state)?;
        print_context(context_updates(json!({"has_pending": "false"})));
        return Ok(());
    }
    let spec = state.get("spec").map(value_text).unwrap_or_default();
    let task = pending[0].clone();
    let tasks_path = format!(".kiro/specs/{spec}/tasks.md");
    let content = std::fs::read_to_string(&tasks_path)
        .map_err(|error| format!("cannot read {tasks_path}: {error}"))?;
    let task_re = Regex::new(r"^- \[([ x])\]\*? (\d+(?:\.\d+)?)\.? (.*)$")
        .map_err(|error| error.to_string())?;
    let mut text = String::new();
    for line in content.lines() {
        if let Some(captures) = task_re.captures(line) {
            if &captures[2] == task {
                text = captures[3].trim().to_string();
                break;
            }
        }
    }
    let layers_len = state
        .get("layers")
        .and_then(Value::as_array)
        .map(|layers| layers.len())
        .unwrap_or(0);
    let layer = layers_len + 1;
    let branch = format!("stack/{spec}/{layer}-{task}");
    state["current"] = json!({
        "task": task,
        "text": text,
        "layer": layer,
        "branch": branch,
    });
    save_state(&state)?;
    eprintln!("kiro-impl pick: task={task} layer={layer} branch={branch}");
    print_context(context_updates(json!({
        "has_pending": "true",
        "next_task": task,
        "next_layer": layer.to_string(),
        "next_layer_branch": branch,
    })));
    Ok(())
}

fn fabro_api_base() -> String {
    std::env::var("KIRO_IMPL_API_BASE")
        .unwrap_or_else(|_| "http://host.docker.internal:32276/api/v1".to_string())
        .trim_end_matches('/')
        .to_string()
}

struct ApiResult {
    status: u16,
    json: Option<Value>,
    raw: String,
}

fn fabro_api(method: &str, path: &str, body: Option<&Value>) -> Result<ApiResult, String> {
    let base = fabro_api_base();
    let headers = vec![
        ("Accept", "application/json".to_string()),
        ("Content-Type", "application/json".to_string()),
        ("User-Agent", "fabro-kiro-impl-workflow".to_string()),
    ];
    let response = http_send_with_timeout(
        method,
        &format!("{base}{path}"),
        &headers,
        body,
        120,
    )
    .map_err(|error| {
        format!(
            "Fabro API bridge at {base} is unreachable: {error} (is fabro-api-bridge deployed and is this workflow allowed to dispatch?)"
        )
    })?;
    Ok(ApiResult {
        status: response.status,
        json: response.json,
        raw: truncate_chars(&response.raw, 500),
    })
}

fn dispatch_stage(version: &str) -> Result<(), String> {
    if version.trim().is_empty() {
        return Err(
            "kiro_task_workflow_version is not pinned; run scripts/pin-workflow-versions.sh on the Fabro server host"
                .to_string(),
        );
    }
    let mut state = load_state()?;
    let current = state.get("current").cloned().unwrap_or(Value::Null);
    let task = current.get("task").map(value_text).unwrap_or_default();
    if !value_truthy(state.get("current")) || task.is_empty() {
        return Err(format!(
            "no current task in {STATE_PATH}; pick must run first"
        ));
    }
    let spec = state.get("spec").map(value_text).unwrap_or_default();
    let branch = run_cmd(&["git", "rev-parse", "--abbrev-ref", "HEAD"])?;
    if branch.is_empty() || branch == "HEAD" {
        return Err("workspace is not on a branch; cannot derive the dispatch target".to_string());
    }
    let existing_child = current
        .get("child_run_id")
        .map(value_text)
        .unwrap_or_default();
    let child;
    if existing_child.is_empty() {
        let (owner, repo) = origin_repo()?;
        let body = json!({
            "workflow_version_id": version,
            "title": format!("{spec} task {task}"),
            "target": {"kind": "git", "repo": format!("{owner}/{repo}"), "branch": branch},
            "args": {
                "inputs": {"spec": spec, "task": task},
                "auto_approve": true,
                "labels": {"kiro-spec": spec, "kiro-task": task},
            },
        });
        let result = fabro_api("POST", "/runs", Some(&body))?;
        if !(200..300).contains(&result.status) {
            return Err(format!(
                "run create failed: HTTP {}: {}",
                result.status, result.raw
            ));
        }
        let created = result.json.unwrap_or(Value::Null);
        let created_child = created
            .get("id")
            .filter(|value| !value.is_null())
            .or_else(|| created.get("run_id").filter(|value| !value.is_null()))
            .map(value_text)
            .unwrap_or_default();
        if created_child.is_empty() {
            return Err(format!("run create returned no run id: {created}"));
        }
        child = created_child;
        if let Some(current_obj) = state.get_mut("current").and_then(Value::as_object_mut) {
            current_obj.insert("child_run_id".to_string(), json!(child));
            current_obj.insert("child_workflow_version_id".to_string(), json!(version));
        }
        save_state(&state)?;
        eprintln!("kiro-impl dispatch: created child run {child} for task {task}");
    } else {
        child = existing_child;
        eprintln!("kiro-impl dispatch: reusing recorded child run {child} for task {task}");
    }
    let start_path = format!("/runs/{child}/start");
    let result = fabro_api("POST", &start_path, Some(&json!({})))?;
    if result.status != 409 && !(200..300).contains(&result.status) {
        return Err(format!(
            "start of child run {child} failed: HTTP {}: {}",
            result.status, result.raw
        ));
    }
    let layer = state
        .pointer("/current/layer")
        .map(value_text)
        .unwrap_or_default();
    eprintln!(
        "kiro-impl dispatch: task={task} layer={layer} child={child} start=HTTP {}",
        result.status
    );
    print_context(context_updates(json!({
        "dispatch_result": "success",
        "dispatch_task": task,
        "dispatch_child_run_id": child,
    })));
    Ok(())
}

fn integrate() -> Result<(), String> {
    let mut state = load_state()?;
    let current = state.get("current").cloned().unwrap_or(Value::Null);
    if !value_truthy(Some(&current)) {
        return Err("no current dispatch to integrate".to_string());
    }
    let child = current
        .get("child_run_id")
        .map(value_text)
        .unwrap_or_default();
    if child.is_empty() {
        let task = current.get("task").map(value_text).unwrap_or_default();
        return Err(format!(
            "current dispatch for task {task} has no child_run_id; the dispatch stage did not record a run"
        ));
    }
    let spec = state.get("spec").map(value_text).unwrap_or_default();
    let task = current.get("task").map(value_text).unwrap_or_default();
    let layer_branch = current.get("branch").map(value_text).unwrap_or_default();
    let child_branch = format!("fabro/run/{child}");
    let current_layer = current.get("layer").cloned().unwrap_or(Value::Null);

    let layers = state
        .get("layers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut previous: Vec<Value> = layers
        .iter()
        .filter(|layer| layer.get("layer") != Some(&current_layer))
        .cloned()
        .collect();
    previous.sort_by_key(|layer| layer.get("layer").and_then(Value::as_i64).unwrap_or(0));
    let base_name = if let Some(last) = previous.last() {
        last.get("branch").map(value_text).unwrap_or_default()
    } else {
        state.get("trunk").map(value_text).unwrap_or_default()
    };
    let base_ref = format!("refs/heads/{base_name}");
    run_cmd(&["git", "fetch", "--quiet", "origin", base_ref.as_str()])?;
    let base = run_cmd(&["git", "rev-parse", "FETCH_HEAD"])?;
    let child_ref = format!("refs/heads/{child_branch}");
    run_cmd(&["git", "fetch", "--quiet", "origin", child_ref.as_str()])?;
    let tip = run_cmd(&["git", "rev-parse", "FETCH_HEAD"])?;

    let tasks_path = format!(".kiro/specs/{spec}/tasks.md");
    let show_ref = format!("{tip}:{tasks_path}");
    let marked = run_allow(&["git", "show", show_ref.as_str()]);
    let pattern = format!(r"^- \[x\]\*? {}\.?(\s|$)", regex::escape(&task));
    let pat = Regex::new(&pattern).map_err(|error| error.to_string())?;
    if !marked.lines().any(|line| pat.is_match(line)) {
        return Err(format!(
            "child branch {child_branch} does not mark task {task} complete in {tasks_path}; refusing to integrate"
        ));
    }
    let tree_ref = format!("{tip}^{{tree}}");
    let tree = run_cmd(&["git", "rev-parse", tree_ref.as_str()])?;
    let layer_number = current_layer.as_i64().unwrap_or(0);
    let text = current
        .get("text")
        .map(value_text)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| task.clone());
    let message = format!(
        "feat({spec}): {text}\n\nKiro task {task} (stack layer {layer_number}), child run {child}."
    );
    let mut commit_args: Vec<String> = vec!["git".to_string()];
    commit_args.extend(commit_ident_args());
    commit_args.extend([
        "commit-tree".to_string(),
        tree,
        "-p".to_string(),
        base,
        "-m".to_string(),
        message,
    ]);
    let squashed = run_cmd(&commit_args)?;
    let refspec = format!("{squashed}:refs/heads/{layer_branch}");
    run_cmd(&[
        "git",
        "push",
        "--quiet",
        "--force-with-lease",
        "origin",
        refspec.as_str(),
    ])?;
    merge_ref(&tip)?;

    let mut layers = state
        .get("layers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if let Some(existing) = layers
        .iter_mut()
        .find(|layer| layer.get("layer") == Some(&current_layer))
    {
        if let Some(obj) = existing.as_object_mut() {
            obj.insert("task".to_string(), json!(task));
            obj.insert("branch".to_string(), json!(layer_branch));
            obj.insert("sha".to_string(), json!(squashed));
            obj.insert("child_run_id".to_string(), json!(child));
        }
    } else {
        layers.push(json!({
            "layer": current_layer,
            "task": task,
            "text": current.get("text").cloned().unwrap_or_else(|| json!("")),
            "branch": layer_branch,
            "sha": squashed,
            "child_run_id": child,
        }));
    }
    layers.sort_by_key(|layer| layer.get("layer").and_then(Value::as_i64).unwrap_or(0));
    let pending: Vec<Value> = state
        .get("pending")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|value| value_text(value) != task)
        .collect();
    state["layers"] = Value::Array(layers);
    state["pending"] = Value::Array(pending.clone());
    state["current"] = Value::Null;
    save_state(&state)?;

    eprintln!(
        "kiro-impl integrate: task={task} layer={layer_number} branch={layer_branch} sha={}",
        short_sha(&squashed)
    );
    print_context(context_updates(json!({
        "has_pending": if pending.is_empty() { "false" } else { "true" },
    })));
    Ok(())
}

fn publish_api_base() -> String {
    std::env::var("KIRO_IMPL_API_BASE")
        .unwrap_or_else(|_| "https://api.github.com".to_string())
        .trim_end_matches('/')
        .to_string()
}

fn publish_gh(
    method: &str,
    path: &str,
    body: Option<&Value>,
    expect: &[u16],
) -> Result<(u16, Option<Value>), String> {
    let token = std::env::var("GITHUB_TOKEN").unwrap_or_default();
    let token = token.trim();
    if token.is_empty() {
        return Err(
            "GITHUB_TOKEN is not set; declare [run.integrations.github.permissions] on this workflow"
                .to_string(),
        );
    }
    let base = publish_api_base();
    let headers = vec![
        ("Authorization", format!("Bearer {token}")),
        ("Accept", "application/vnd.github+json".to_string()),
        ("X-GitHub-Api-Version", "2026-03-10".to_string()),
        ("User-Agent", "fabro-kiro-impl-workflow".to_string()),
    ];
    let response = http_send(method, &format!("{base}{path}"), &headers, body)
        .map_err(|error| format!("GitHub API {method} {path} is unreachable: {error}"))?;
    if response.status >= 400 && !expect.contains(&response.status) {
        let raw: String = response.raw.chars().take(1000).collect();
        return Err(format!(
            "GitHub API {method} {path} failed: HTTP {}\n{raw}",
            response.status
        ));
    }
    let value = if response.raw.trim().is_empty() {
        None
    } else {
        response
            .json
            .clone()
            .or_else(|| Some(Value::String(response.raw.clone())))
    };
    Ok((response.status, value))
}

fn find_open_pr(owner: &str, slug: &str, head: &str) -> Result<Option<Value>, String> {
    let query = format!(
        "state=open&head={}&per_page=100",
        urlencode_plus(&format!("{owner}:{head}"))
    );
    let (_, prs) = publish_gh(
        "GET",
        &format!("/repos/{slug}/pulls?{query}"),
        None,
        &[200, 201, 204],
    )?;
    let prs = prs
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default();
    if prs.len() > 1 {
        let numbers: Vec<i64> = prs
            .iter()
            .filter_map(|pr| pr.get("number").and_then(Value::as_i64))
            .collect();
        return Err(format!(
            "multiple open pull requests for head {head}: {numbers:?}"
        ));
    }
    Ok(prs.into_iter().next())
}

fn publish() -> Result<(), String> {
    if !std::path::Path::new(STATE_PATH).exists() {
        return Err(format!(
            "state file {STATE_PATH} is missing; prepare must run first"
        ));
    }
    let mut state = load_state()?;
    let mut layers = state
        .get("layers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if layers.is_empty() {
        println!("kiro-impl publish: no layers to publish; nothing to do");
        return Ok(());
    }
    let url = run_allow(&["git", "remote", "get-url", "origin"]);
    let re = Regex::new(r"^https://github\.com/([^/]+)/([^/]+?)(?:\.git)?/?$")
        .map_err(|error| error.to_string())?;
    let captures = re
        .captures(&url)
        .ok_or_else(|| format!("cannot derive owner/repo from origin url {url:?}"))?;
    let owner = captures[1].to_string();
    let repo = captures[2].to_string();
    let slug = format!("{owner}/{repo}");
    let spec = state.get("spec").map(value_text).unwrap_or_default();
    let trunk = state.get("trunk").map(value_text).unwrap_or_default();

    let mut base = trunk;
    let mut pr_numbers: Vec<i64> = Vec::new();
    for layer in layers.iter_mut() {
        let head = layer.get("branch").map(value_text).unwrap_or_default();
        let pr = match find_open_pr(&owner, &slug, &head)? {
            Some(pr) => {
                let number = pr.get("number").map(value_text).unwrap_or_default();
                println!("kiro-impl publish: reusing PR #{number} for {head}");
                pr
            }
            None => {
                let child_part = layer
                    .get("child_run_id")
                    .map(value_text)
                    .filter(|child| !child.is_empty())
                    .map(|child| format!(", child run `{child}`"))
                    .unwrap_or_default();
                let layer_number = layer.get("layer").and_then(Value::as_i64).unwrap_or(0);
                let task = layer.get("task").map(value_text).unwrap_or_default();
                let body = format!(
                    "Kiro task `{task}` of spec `{spec}`{child_part}.\n\nLayer {layer_number} of the spec stack. Generated by the kiro-impl workflow."
                );
                let text = layer
                    .get("text")
                    .map(value_text)
                    .filter(|value| !value.is_empty())
                    .unwrap_or_else(|| task.clone());
                let title = format!("feat({spec}): {text}");
                let (status, created) = publish_gh(
                    "POST",
                    &format!("/repos/{slug}/pulls"),
                    Some(&json!({
                        "title": title,
                        "head": head,
                        "base": base,
                        "draft": true,
                        "body": body,
                    })),
                    &[201, 422],
                )?;
                let pr = if status == 422 {
                    match find_open_pr(&owner, &slug, &head)? {
                        Some(pr) => pr,
                        None => {
                            return Err(format!(
                                "pull request create for head {head} returned 422 and no open PR exists"
                            ))
                        }
                    }
                } else {
                    created.unwrap_or(Value::Null)
                };
                let number = pr.get("number").map(value_text).unwrap_or_default();
                println!("kiro-impl publish: created PR #{number} {head} -> {base}");
                pr
            }
        };
        let pr_base = pr
            .pointer("/base/ref")
            .and_then(Value::as_str)
            .map(str::to_string);
        if pr_base.as_deref() != Some(base.as_str()) {
            let shown = pr_base
                .as_deref()
                .map(|value| format!("{value:?}"))
                .unwrap_or_else(|| "None".to_string());
            return Err(format!(
                "PR #{} base is {shown} but expected {base:?}; refusing to continue",
                pr.get("number").map(value_text).unwrap_or_default()
            ));
        }
        let number = pr.get("number").and_then(Value::as_i64).unwrap_or(0);
        pr_numbers.push(number);
        if let Some(obj) = layer.as_object_mut() {
            obj.insert("pr".to_string(), json!(number));
        }
        base = head;
    }
    state["layers"] = Value::Array(layers);
    save_state(&state)?;

    let (_, stacks) = publish_gh(
        "GET",
        &format!("/repos/{slug}/stacks?per_page=100"),
        None,
        &[200, 201, 204],
    )?;
    let stacks = stacks
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default();
    let mut stack_number: Option<Value> = None;
    let mut stack_members: Vec<i64> = Vec::new();
    for stack in stacks {
        let members: Vec<i64> = stack
            .get("pull_requests")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|pr| pr.get("number").and_then(Value::as_i64))
                    .collect()
            })
            .unwrap_or_default();
        if members.iter().any(|number| pr_numbers.contains(number)) {
            stack_number = stack.get("number").cloned();
            stack_members = members;
            break;
        }
    }
    if pr_numbers.len() < 2 {
        println!(
            "kiro-impl publish: single PR #{}; GitHub native stacks require at least two PRs, skipping stack creation",
            pr_numbers.first().copied().unwrap_or(0)
        );
        return Ok(());
    }
    let stack_number = if let Some(number) = stack_number {
        number
    } else {
        let (_, created) = publish_gh(
            "POST",
            &format!("/repos/{slug}/stacks"),
            Some(&json!({"pull_requests": pr_numbers})),
            &[200, 201, 204],
        )?;
        let created = created.unwrap_or(Value::Null);
        let number = created.get("number").cloned().unwrap_or(Value::Null);
        stack_members = created
            .get("pull_requests")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|pr| pr.get("number").and_then(Value::as_i64))
                    .collect()
            })
            .unwrap_or_default();
        println!(
            "kiro-impl publish: created stack #{} {pr_numbers:?}",
            value_text(&number)
        );
        number
    };
    let stack_text = value_text(&stack_number);
    let missing: Vec<i64> = pr_numbers
        .iter()
        .copied()
        .filter(|number| !stack_members.contains(number))
        .collect();
    if missing.is_empty() {
        println!(
            "kiro-impl publish: stack #{stack_text} already contains all {} PRs",
            pr_numbers.len()
        );
    } else {
        if !stack_members.is_empty() {
            let top = stack_members.last().copied().unwrap_or(0);
            let (_, top_pr) = publish_gh(
                "GET",
                &format!("/repos/{slug}/pulls/{top}"),
                None,
                &[200, 201, 204],
            )?;
            let (_, first_new) = publish_gh(
                "GET",
                &format!("/repos/{slug}/pulls/{}", missing[0]),
                None,
                &[200, 201, 204],
            )?;
            let first_base = first_new
                .as_ref()
                .and_then(|value| value.pointer("/base/ref"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let top_head = top_pr
                .as_ref()
                .and_then(|value| value.pointer("/head/ref"))
                .and_then(Value::as_str)
                .map(str::to_string);
            if first_base != top_head {
                return Err(format!(
                    "stack #{stack_text} append precondition failed: PR #{} base {first_base:?} != current top PR #{top} head {top_head:?}",
                    missing[0]
                ));
            }
        }
        let (_, updated) = publish_gh(
            "POST",
            &format!("/repos/{slug}/stacks/{stack_text}/add"),
            Some(&json!({"pull_requests": missing})),
            &[200, 201, 204],
        )?;
        let _ = updated;
        println!("kiro-impl publish: appended {missing:?} to stack #{stack_text}");
    }
    let (_, final_stack) = publish_gh(
        "GET",
        &format!("/repos/{slug}/stacks/{stack_text}"),
        None,
        &[200, 201, 204],
    )?;
    let final_stack = final_stack.unwrap_or(Value::Null);
    let order: Vec<i64> = final_stack
        .get("pull_requests")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|pr| pr.get("number").and_then(Value::as_i64))
                .collect()
        })
        .unwrap_or_default();
    let base_ref = final_stack
        .pointer("/base/ref")
        .and_then(Value::as_str)
        .unwrap_or("None");
    println!("kiro-impl publish: stack #{stack_text} bottom-to-top: {order:?} (base {base_ref})");
    Ok(())
}

fn feedback(version: &str) -> Result<(), String> {
    if version.trim().is_empty() {
        return Err(
            "kiro_feedback_workflow_version is not pinned; run scripts/pin-workflow-versions.sh on the Fabro server host"
                .to_string(),
        );
    }
    let mut state = load_state()?;
    if !value_truthy(state.get("feedback_needed")) {
        eprintln!("kiro-impl feedback: no existing stack to sweep; nothing to do");
        print_context(context_updates(json!({"has_feedback": "false"})));
        return Ok(());
    }
    let layers = state
        .get("layers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !state
        .get("feedback")
        .map(|value| value_truthy(Some(value)))
        .unwrap_or(false)
    {
        state["feedback"] = json!({"index": 0, "current": null});
    }
    let current = state
        .pointer("/feedback/current")
        .cloned()
        .unwrap_or(Value::Null);
    let child;
    if value_truthy(Some(&current)) {
        child = current
            .get("child_run_id")
            .map(value_text)
            .unwrap_or_default();
        if child.is_empty() {
            return Err(format!(
                "feedback cursor has no child_run_id; clear 'feedback' in {STATE_PATH} and rerun"
            ));
        }
    } else {
        let index = state
            .pointer("/feedback/index")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        if index >= layers.len() as i64 {
            eprintln!("kiro-impl feedback: all stack layers swept");
            print_context(context_updates(json!({"has_feedback": "false"})));
            return Ok(());
        }
        let layer = layers[index as usize].clone();
        let layer_number = layer.get("layer").and_then(Value::as_i64).unwrap_or(0);
        if layer_number != index + 1 {
            let shown = layer
                .get("layer")
                .map(value_text)
                .unwrap_or_else(|| "None".to_string());
            return Err(format!(
                "stack layer order is inconsistent at index {index} (layer {shown})"
            ));
        }
        let pr_value = layer.get("pr").cloned().unwrap_or(Value::Null);
        if !value_truthy(Some(&pr_value)) {
            let branch = layer.get("branch").map(value_text).unwrap_or_default();
            return Err(format!(
                "layer {branch} has no pull request recorded; publish must run before feedback"
            ));
        }
        let pr_text = value_text(&pr_value);
        let branch = layer.get("branch").map(value_text).unwrap_or_default();
        let spec = state.get("spec").map(value_text).unwrap_or_default();
        let trunk = state.get("trunk").map(value_text).unwrap_or_default();
        let base = if index == 0 {
            trunk
        } else {
            layers[(index - 1) as usize]
                .get("branch")
                .map(value_text)
                .unwrap_or_default()
        };
        let (owner, repo) = origin_repo()?;
        let body = json!({
            "workflow_version_id": version,
            "title": format!("{spec} feedback for PR #{pr_text}"),
            "target": {"kind": "git", "repo": format!("{owner}/{repo}"), "branch": branch},
            "args": {
                "inputs": {"spec": spec, "pr": pr_text, "branch": branch, "base": base},
                "auto_approve": true,
                "labels": {"kiro-spec": spec, "pr": pr_text, "kind": "feedback"},
            },
        });
        let result = fabro_api("POST", "/runs", Some(&body))?;
        if !(200..300).contains(&result.status) {
            return Err(format!(
                "feedback child create failed: HTTP {}: {}",
                result.status, result.raw
            ));
        }
        let created = result.json.unwrap_or(Value::Null);
        let new_child = created
            .get("id")
            .filter(|value| !value.is_null())
            .or_else(|| created.get("run_id").filter(|value| !value.is_null()))
            .map(value_text)
            .unwrap_or_default();
        if new_child.is_empty() {
            return Err(format!("feedback run create returned no run id: {created}"));
        }
        child = new_child;
        let feedback_obj = state
            .get_mut("feedback")
            .and_then(Value::as_object_mut)
            .ok_or_else(|| "invalid feedback state".to_string())?;
        feedback_obj.insert(
            "current".to_string(),
            json!({
                "layer": layer_number,
                "pr": pr_value,
                "branch": branch,
                "base": base,
                "child_run_id": child,
                "child_workflow_version_id": version,
                "status": "running",
            }),
        );
        save_state(&state)?;
        eprintln!(
            "kiro-impl feedback: created child run {child} for layer {layer_number} (PR #{pr_text}, base {base})"
        );
    }
    let start_path = format!("/runs/{child}/start");
    let result = fabro_api("POST", &start_path, Some(&json!({})))?;
    if result.status != 409 && !(200..300).contains(&result.status) {
        return Err(format!(
            "start of feedback child run {child} failed: HTTP {}: {}",
            result.status, result.raw
        ));
    }
    let current = state
        .pointer("/feedback/current")
        .cloned()
        .unwrap_or(Value::Null);
    let layer_text = current.get("layer").map(value_text).unwrap_or_default();
    let pr_text = current.get("pr").map(value_text).unwrap_or_default();
    eprintln!(
        "kiro-impl feedback: layer={layer_text} pr={pr_text} child={child} start=HTTP {}",
        result.status
    );
    print_context(context_updates(json!({
        "has_feedback": "true",
        "feedback_layer": layer_text,
        "feedback_pr": pr_text,
        "feedback_child_run_id": child,
    })));
    Ok(())
}

fn feedback_advance() -> Result<(), String> {
    let mut state = load_state()?;
    let Some(feedback_obj) = state.get_mut("feedback").and_then(Value::as_object_mut) else {
        return Err(
            "no feedback child is recorded as current; the queue-feedback stage must dispatch one first"
                .to_string(),
        );
    };
    let current = feedback_obj.get("current").cloned().unwrap_or(Value::Null);
    if !value_truthy(Some(&current)) {
        return Err(
            "no feedback child is recorded as current; the queue-feedback stage must dispatch one first"
                .to_string(),
        );
    }
    let index = feedback_obj
        .get("index")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        + 1;
    feedback_obj.insert("current".to_string(), Value::Null);
    feedback_obj.insert("index".to_string(), json!(index));
    let layers_count = state
        .get("layers")
        .and_then(Value::as_array)
        .map(|layers| layers.len())
        .unwrap_or(0) as i64;
    save_state(&state)?;
    let layer = current.get("layer").map(value_text).unwrap_or_default();
    let pr = current.get("pr").map(value_text).unwrap_or_default();
    eprintln!(
        "kiro-impl feedback advance: completed layer {layer} (PR #{pr}); layers_remaining={}",
        layers_count - index
    );
    print_context(context_updates(json!({
        "has_next": if index < layers_count { "true" } else { "false" },
    })));
    Ok(())
}

pub fn run(args: &[String]) -> Result<(), String> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err(
            "usage: fabro-workflows kiro-impl <prepare|pick|dispatch|integrate|publish|feedback|feedback-advance> [args]"
                .to_string(),
        );
    };
    let rest = &args[1..];
    match command {
        "prepare" => prepare(rest),
        "pick" => pick(),
        "dispatch" => dispatch_stage(rest.first().map(String::as_str).unwrap_or("")),
        "integrate" => integrate(),
        "publish" => publish(),
        "feedback" => feedback(rest.first().map(String::as_str).unwrap_or("")),
        "feedback-advance" => feedback_advance(),
        other => Err(format!("unknown command '{other}'")),
    }
}
