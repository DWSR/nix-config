use crate::common::{
    context_updates, detect_trunk, gh, now_iso, origin_repo, print_context, run as run_cmd,
    run_allow, run_env, sha256_hex, urlencode_pairs,
};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

const DOCS: &[&str] = &["brief", "requirements", "design", "tasks"];
const STATE_PATH: &str = ".git/kiro-spec-state.json";
const ISSUE_PATH: &str = ".git/kiro-spec-issue.md";
const USER_AGENT: &str = "fabro-kiro-spec-workflow";

fn api_base() -> String {
    std::env::var("KIRO_SPEC_API_BASE")
        .unwrap_or_else(|_| "https://api.github.com".to_string())
        .trim_end_matches('/')
        .to_string()
}

fn gh_spec(
    method: &str,
    path: &str,
    body: Option<&Value>,
    expect: &[u16],
) -> Result<(u16, Option<Value>), String> {
    gh(
        method,
        &api_base(),
        path,
        body,
        expect,
        "GITHUB_TOKEN",
        USER_AGENT,
    )
}

fn graphql(query: &str, variables: Value) -> Result<Value, String> {
    let (_, result) = gh_spec(
        "POST",
        "/graphql",
        Some(&json!({"query": query, "variables": variables})),
        &[200, 201, 204],
    )?;
    let result = result.unwrap_or_else(|| json!({}));
    if let Some(errors) = result.get("errors") {
        let errors = errors.to_string();
        return Err(format!("GitHub GraphQL failed: {errors}"));
    }
    Ok(result.get("data").cloned().unwrap_or_else(|| json!({})))
}

fn load_state() -> Result<Value, String> {
    if !std::path::Path::new(STATE_PATH).exists() {
        return Err(format!(
            "state file {STATE_PATH} is missing; the prepare stage must run first"
        ));
    }
    crate::common::read_json(STATE_PATH)
}

fn save_state(state: &Value) -> Result<(), String> {
    crate::common::write_json(STATE_PATH, state)
}

fn review_feedback(owner: &str, repo: &str, pr_number: i64) -> Result<Vec<Value>, String> {
    let query = r#"
    query($owner: String!, $repo: String!, $number: Int!, $cursor: String) {
      repository(owner: $owner, name: $repo) {
        pullRequest(number: $number) {
          reviewThreads(first: 100, after: $cursor) {
            nodes { id isResolved comments(first: 100) { nodes { databaseId body path line originalLine url author { login } } } }
            pageInfo { hasNextPage endCursor }
          }
        }
      }
    }
    "#;
    let mut threads = Vec::new();
    let mut cursor = Value::Null;
    loop {
        let data = graphql(
            query,
            json!({"owner": owner, "repo": repo, "number": pr_number, "cursor": cursor}),
        )?;
        let page = data
            .pointer("/repository/pullRequest/reviewThreads")
            .cloned()
            .unwrap_or_else(|| json!({}));
        if let Some(nodes) = page.get("nodes").and_then(Value::as_array) {
            threads.extend(nodes.iter().cloned());
        }
        let info = page.get("pageInfo").cloned().unwrap_or_else(|| json!({}));
        if !info
            .get("hasNextPage")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            break;
        }
        cursor = info.get("endCursor").cloned().unwrap_or(Value::Null);
    }
    let mut feedback = Vec::new();
    for thread in threads {
        if thread
            .get("isResolved")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        let comments = thread
            .pointer("/comments/nodes")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let comment = comments.into_iter().rev().find(|item| {
            !item
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .is_empty()
        });
        if let Some(comment) = comment {
            let line = comment
                .get("line")
                .filter(|value| !value.is_null())
                .or_else(|| comment.get("originalLine"))
                .cloned()
                .unwrap_or(Value::Null);
            feedback.push(json!({
                "thread_id": thread.get("id").and_then(Value::as_str).unwrap_or(""),
                "comment_id": comment.get("databaseId").cloned().unwrap_or(Value::Null),
                "body": comment.get("body").and_then(Value::as_str).unwrap_or("").trim(),
                "path": comment.get("path").and_then(Value::as_str).unwrap_or(""),
                "line": line,
                "url": comment.get("url").and_then(Value::as_str).unwrap_or(""),
                "author": comment.pointer("/author/login").and_then(Value::as_str).unwrap_or("unknown"),
            }));
        }
    }
    Ok(feedback)
}

fn resolve_feedback(
    owner: &str,
    repo: &str,
    pr_number: i64,
    feedback: &[Value],
    state: &mut Value,
) -> Result<(), String> {
    let mut replied: BTreeSet<i64> = state
        .get("replied_comment_ids")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default();
    for item in feedback {
        let comment_id = item.get("comment_id").and_then(Value::as_i64);
        let thread_id = item.get("thread_id").and_then(Value::as_str).unwrap_or("");
        let Some(comment_id) = comment_id else {
            return Err(
                "cannot reply to review feedback without a comment id and thread id".to_string(),
            );
        };
        if thread_id.is_empty() {
            return Err(
                "cannot reply to review feedback without a comment id and thread id".to_string(),
            );
        }
        if !replied.contains(&comment_id) {
            gh_spec(
                "POST",
                &format!("/repos/{owner}/{repo}/pulls/{pr_number}/comments/{comment_id}/replies"),
                Some(&json!({"body": "Addressed in the updated Kiro spec revision."})),
                &[200, 201, 204],
            )?;
            replied.insert(comment_id);
            state["replied_comment_ids"] = json!(replied.iter().copied().collect::<Vec<_>>());
            save_state(state)?;
        }
        graphql(
            r#"mutation($threadId: ID!) {
              resolveReviewThread(input: {threadId: $threadId}) { thread { isResolved } }
            }"#,
            json!({"threadId": thread_id}),
        )?;
    }
    Ok(())
}

fn scan_stack_feedback(
    owner: &str,
    repo: &str,
    spec: &str,
    layers: &[Value],
) -> Result<Map<String, Value>, String> {
    let _ = spec;
    let mut feedback_by_doc = Map::new();
    for layer in layers {
        let head = layer.get("branch").and_then(Value::as_str).unwrap_or("");
        let query = urlencode_pairs(&[
            ("state", "open"),
            ("head", &format!("{owner}:{head}")),
            ("per_page", "100"),
        ]);
        let (_, prs) = gh_spec(
            "GET",
            &format!("/repos/{owner}/{repo}/pulls?{query}"),
            None,
            &[200, 201, 204],
        )?;
        let prs = prs
            .and_then(|value| value.as_array().cloned())
            .unwrap_or_default();
        if prs.len() > 1 {
            let numbers: Vec<Value> = prs
                .iter()
                .filter_map(|pr| pr.get("number").cloned())
                .collect();
            return Err(format!(
                "multiple open pull requests for head {head}: {numbers:?}"
            ));
        }
        let Some(pr) = prs.first() else {
            continue;
        };
        let number = pr.get("number").and_then(Value::as_i64).unwrap_or(0);
        let comments = review_feedback(owner, repo, number)?;
        if !comments.is_empty() {
            let doc = layer
                .get("doc")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            feedback_by_doc.insert(doc, json!({"pr": number, "comments": comments}));
        }
    }
    Ok(feedback_by_doc)
}

fn slugify(text: &str) -> String {
    let re = Regex::new(r"[^a-z0-9]+").expect("slug regex");
    let hyphen = Regex::new(r"-{2,}").expect("hyphen regex");
    let lower = text.to_lowercase();
    let first = re.replace_all(&lower, "-");
    let slug = hyphen.replace_all(&first, "-");
    slug.trim_matches('-')
        .chars()
        .take(48)
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

fn issue_fingerprint(title: &str, body: Option<&str>) -> String {
    let canonical = serde_json::to_string(&json!({
        "title": title,
        "body": body.unwrap_or(""),
    }))
    .expect("JSON serialization");
    // serde_json's default map is sorted, matching json.dumps(sort_keys=True).
    sha256_hex(canonical.as_bytes())
}

fn meta_branch(spec: &str) -> String {
    format!("kiro-spec-meta/{spec}")
}

fn load_meta(spec: &str) -> Result<(Option<Value>, Option<String>), String> {
    let refname = format!("refs/heads/{}", meta_branch(spec));
    let out = run_allow(&["git", "ls-remote", "--heads", "origin", refname.as_str()]);
    let mut sha = None;
    for line in out.lines() {
        let mut parts = line.splitn(2, '\t');
        let candidate = parts.next().unwrap_or("");
        let name = parts.next().unwrap_or("");
        if name == refname {
            sha = Some(candidate.to_string());
        }
    }
    let Some(sha) = sha else {
        return Ok((None, None));
    };
    run_cmd(&["git", "fetch", "--quiet", "origin", refname.as_str()])?;
    let raw = run_allow(&["git", "show", "FETCH_HEAD:fingerprint.json"]);
    let meta = serde_json::from_str::<Value>(&raw).ok();
    let valid = meta
        .as_ref()
        .and_then(|value| value.get("fingerprint"))
        .and_then(Value::as_str)
        .map(|value| !value.is_empty())
        .unwrap_or(false);
    if !valid {
        return Err(format!(
            "fingerprint branch {} is unreadable; delete it and the stack branches (or pass -I spec=<new-name>) and re-dispatch",
            meta_branch(spec)
        ));
    }
    Ok((meta, Some(sha)))
}

fn record_fingerprint(
    spec: &str,
    issue_number: i64,
    fingerprint: &str,
    meta_sha: Option<&str>,
) -> Result<(), String> {
    let refname = format!("refs/heads/{}", meta_branch(spec));
    let path = ".git/kiro-spec-fingerprint.json";
    let payload = json!({
        "fingerprint": fingerprint,
        "issue": issue_number,
        "spec": spec,
        "recorded_at": now_iso(),
    });
    crate::common::write_json_newline(path, &payload)?;
    let blob = run_cmd(&["git", "hash-object", "-w", path])?;
    let _ = std::fs::remove_file(path);

    let index = ".git/kiro-spec-meta-index";
    let _ = std::fs::remove_file(index);
    let envs = vec![("GIT_INDEX_FILE", index.to_string())];
    let mut add = vec![
        "git".to_string(),
        "update-index".to_string(),
        "--add".to_string(),
        "--cacheinfo".to_string(),
        "100644".to_string(),
        blob,
        "fingerprint.json".to_string(),
    ];
    run_env(&add, &envs)?;
    let tree = run_env(&["git", "write-tree"], &envs)?;
    let _ = std::fs::remove_file(index);

    let mut ident = crate::common::commit_ident_args();
    let mut commit = vec!["git".to_string()];
    commit.append(&mut ident);
    commit.extend([
        "commit-tree".to_string(),
        tree.clone(),
        "-m".to_string(),
        format!("kiro-spec({spec}): record issue fingerprint"),
    ]);
    let tip = run_cmd(&commit)?;
    let lease = format!("--force-with-lease={refname}:{}", meta_sha.unwrap_or(""));
    let push_ref = format!("{tip}:{refname}");
    run_cmd(&[
        "git",
        "push",
        "--quiet",
        lease.as_str(),
        "origin",
        push_ref.as_str(),
    ])?;
    eprintln!(
        "kiro-spec prepare: recorded issue fingerprint {} at {refname} ({})",
        &fingerprint[..fingerprint.len().min(12)],
        &tip[..tip.len().min(12)]
    );
    let _ = add.remove(0);
    Ok(())
}

fn parse_issue_ref(value: &str) -> Result<i64, String> {
    let re = Regex::new(r"/issues/(\d+)").expect("issue url regex");
    if let Some(captures) = re.captures(value) {
        return captures[1]
            .parse::<i64>()
            .map_err(|error| error.to_string());
    }
    let trimmed = value.trim();
    let digits = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
        return digits.parse::<i64>().map_err(|error| error.to_string());
    }
    Err(format!(
        "input 'issue' must be a GitHub issue number (123), #123, or an issue URL; got {value:?}"
    ))
}

fn prepare(args: &[String]) -> Result<(), String> {
    let mut padded = args.to_vec();
    padded.resize(4, String::new());
    let issue_in = padded[0].as_str();
    let spec_in = padded[1].as_str();
    let base_in = padded[2].as_str();
    let trunk_in = padded[3].as_str();
    let issue_number = parse_issue_ref(issue_in)?;
    let (owner, repo) = origin_repo()?;
    run_cmd(&["git", "fetch", "--prune", "--quiet", "origin"])?;
    let (_, issue) = gh_spec(
        "GET",
        &format!("/repos/{owner}/{repo}/issues/{issue_number}"),
        None,
        &[200, 201, 204],
    )?;
    let issue = issue.unwrap_or_else(|| json!({}));
    if issue.get("pull_request").is_some() {
        return Err(format!("#{issue_number} is a pull request, not an issue"));
    }
    if issue.get("state").and_then(Value::as_str).unwrap_or("") != "open" {
        return Err(format!(
            "issue #{issue_number} is {}; refusing to generate a spec for a non-open issue",
            issue
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
        ));
    }
    let title = issue
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if title.is_empty() {
        return Err(format!("issue #{issue_number} has an empty title"));
    }
    let spec = if spec_in.trim().is_empty() {
        slugify(&title)
    } else {
        spec_in.trim().to_string()
    };
    if spec.is_empty() {
        return Err(
            "cannot derive a spec name from the issue title; pass -I spec=<name>".to_string(),
        );
    }
    if !Regex::new(r"^[a-z0-9][a-z0-9-]*$")
        .expect("spec regex")
        .is_match(&spec)
    {
        return Err(format!(
            "spec name '{spec}' must contain lowercase letters, digits, and hyphens only"
        ));
    }
    let labels = issue
        .get("labels")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("name").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "(none)".to_string());
    let issue_url = issue
        .get("html_url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let body_text = issue
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or("(empty)");
    let issue_md = format!(
        "# GitHub issue #{issue_number}: {title}\n\n- URL: {issue_url}\n- State: {}\n- Labels: {labels}\n- Repository: {owner}/{repo}\n\n## Body\n\n{body_text}\n",
        issue.get("state").and_then(Value::as_str).unwrap_or("")
    );
    std::fs::write(ISSUE_PATH, issue_md)
        .map_err(|error| format!("failed to write {ISSUE_PATH}: {error}"))?;

    let fingerprint = issue_fingerprint(&title, issue.get("body").and_then(Value::as_str));
    let (meta, meta_sha) = load_meta(&spec)?;

    let mut state = if std::path::Path::new(STATE_PATH).exists() {
        serde_json::from_str::<Value>(&std::fs::read_to_string(STATE_PATH).unwrap_or_default()).ok()
    } else {
        None
    };
    if let Some(existing) = &state {
        if existing.get("issue").and_then(Value::as_i64) != Some(issue_number)
            || existing.get("spec").and_then(Value::as_str) != Some(spec.as_str())
        {
            return Err(format!(
                "state file {STATE_PATH} describes issue {} / spec {}, not #{issue_number} / {spec}; start a fresh run",
                existing.get("issue").map(value_text).unwrap_or_default(),
                existing.get("spec").and_then(Value::as_str).unwrap_or("")
            ));
        }
    }
    if state.is_none() {
        let trunk = if trunk_in.trim().is_empty() {
            detect_trunk()
        } else {
            trunk_in.trim().to_string()
        };
        let stack_base = if base_in.trim().is_empty() {
            trunk.clone()
        } else {
            base_in.trim().to_string()
        };
        let mut new_state = json!({
            "issue": issue_number,
            "issue_title": title,
            "issue_url": issue_url,
            "repo": format!("{owner}/{repo}"),
            "spec": spec,
            "trunk": trunk,
            "stack_base": stack_base,
            "created_at": now_iso(),
            "layers": [],
            "current": null,
        });
        let remote = run_allow(&[
            "git",
            "ls-remote",
            "--heads",
            "origin",
            &format!("refs/heads/stack/{spec}/*"),
        ]);
        let layer_re = Regex::new(&format!(
            r"^refs/heads/stack/{borrowed}/(\d+)-(.+)$",
            borrowed = regex::escape(&spec)
        ))
        .expect("layer regex");
        let mut layers = Vec::new();
        for line in remote.lines() {
            let mut parts = line.splitn(2, '\t');
            let sha = parts.next().unwrap_or("");
            let refname = parts.next().unwrap_or("");
            let Some(captures) = layer_re.captures(refname) else {
                continue;
            };
            layers.push(json!({
                "layer": captures[1].parse::<i64>().unwrap_or(0),
                "doc": captures[2].to_string(),
                "branch": refname.strip_prefix("refs/heads/").unwrap_or(refname),
                "sha": sha,
            }));
        }
        layers.sort_by_key(|layer| layer["layer"].as_i64().unwrap_or(0));
        new_state["layers"] = Value::Array(layers.clone());
        let resume_ref = if !base_in.trim().is_empty() {
            base_in.trim().to_string()
        } else {
            layers
                .last()
                .and_then(|layer| layer.get("branch"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let trunk_value = new_state["trunk"].as_str().unwrap_or("").to_string();
        if !resume_ref.is_empty() && resume_ref != trunk_value {
            let refspec = format!("refs/heads/{resume_ref}");
            run_cmd(&["git", "fetch", "--quiet", "origin", refspec.as_str()])?;
            run_cmd(&["git", "merge", "--no-edit", "FETCH_HEAD"])?;
        }
        state = Some(new_state);
    } else if let Some(existing) = state.as_mut() {
        existing["issue_title"] = Value::String(title);
        existing["issue_url"] = Value::String(issue_url);
        if existing
            .get("created_at")
            .map(Value::is_null)
            .unwrap_or(true)
        {
            existing["created_at"] = Value::String(now_iso());
        }
    }
    let mut state = state.expect("state initialized");
    let layers: Vec<Value> = state
        .get("layers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for (index, layer) in layers.iter().enumerate() {
        let expected_layer = (index + 1) as i64;
        let expected_doc = DOCS.get(index).copied().unwrap_or("");
        if layer.get("layer").and_then(Value::as_i64) != Some(expected_layer)
            || layer.get("doc").and_then(Value::as_str) != Some(expected_doc)
        {
            let listed: Vec<(Value, Value)> = layers
                .iter()
                .map(|item| {
                    (
                        item.get("layer").cloned().unwrap_or(Value::Null),
                        item.get("doc").cloned().unwrap_or(Value::Null),
                    )
                })
                .collect();
            return Err(format!(
                "stack branches for {spec} are not a contiguous 1..4 sequence: {listed:?} (delete the stray branches or pass -I spec=<new-name>)"
            ));
        }
    }
    let feedback_by_doc = if layers.is_empty() {
        Map::new()
    } else {
        scan_stack_feedback(&owner, &repo, &spec, &layers)?
    };
    let rerun_doc = DOCS
        .iter()
        .copied()
        .find(|doc| feedback_by_doc.contains_key(*doc))
        .map(str::to_string);
    if let Some(doc) = &rerun_doc {
        let feedback = feedback_by_doc
            .get(doc)
            .cloned()
            .unwrap_or_else(|| json!({}));
        let payload = json!({
            "doc": doc,
            "pr": feedback.get("pr").cloned().unwrap_or(Value::Null),
            "comments": feedback.get("comments").cloned().unwrap_or_else(|| json!([])),
        });
        crate::common::write_json_newline(".git/kiro-spec-feedback.json", &payload)?;
        state["rerun_doc"] = Value::String(doc.clone());
        state["rerun_pr"] = feedback.get("pr").cloned().unwrap_or(Value::Null);
        state["feedback"] = feedback
            .get("comments")
            .cloned()
            .unwrap_or_else(|| json!([]));
        eprintln!(
            "kiro-spec prepare: unresolved review feedback selects {doc} PR #{} ({} comments)",
            feedback.get("pr").map(value_text).unwrap_or_default(),
            feedback
                .get("comments")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0)
        );
    } else if let Some(object) = state.as_object_mut() {
        object.remove("rerun_doc");
        object.remove("rerun_pr");
        object.remove("feedback");
        let _ = std::fs::remove_file(".git/kiro-spec-feedback.json");
    }

    if !layers.is_empty() {
        let Some(meta_value) = &meta else {
            return Err(format!(
                "stack branches exist for spec {spec} but no fingerprint is recorded at {}; cannot verify they match issue #{issue_number} (delete the stack branches to regenerate, or pass -I spec=<new-name>)",
                meta_branch(&spec)
            ));
        };
        let recorded = meta_value
            .get("fingerprint")
            .and_then(Value::as_str)
            .unwrap_or("");
        if recorded != fingerprint {
            return Err(format!(
                "issue #{issue_number} changed after the spec was generated (fingerprint {} recorded {}, current {}); delete the stack branches to regenerate, or pass -I spec=<new-name>",
                &recorded[..recorded.len().min(12)],
                meta_value.get("recorded_at").and_then(Value::as_str).unwrap_or("unknown"),
                &fingerprint[..fingerprint.len().min(12)]
            ));
        }
    }
    if !std::path::Path::new(".kiro").is_dir() {
        return Err(
            "the repository has no .kiro directory; kiro-spec requires a Kiro-enabled repository"
                .to_string(),
        );
    }
    let spec_dir = format!(".kiro/specs/{spec}");
    let mut next_doc = rerun_doc.clone().unwrap_or_else(|| "publish".to_string());
    if layers.is_empty() && std::path::Path::new(&spec_dir).is_dir() {
        eprintln!(
            "kiro-spec prepare: {spec_dir} already exists on {}; nothing to do (pass -I spec=<new-name> to force a different spec name)",
            state.get("stack_base").and_then(Value::as_str).unwrap_or("")
        );
    } else {
        let needs_fingerprint = meta
            .as_ref()
            .and_then(|value| value.get("fingerprint"))
            .and_then(Value::as_str)
            != Some(fingerprint.as_str());
        if needs_fingerprint {
            record_fingerprint(&spec, issue_number, &fingerprint, meta_sha.as_deref())?;
        }
        if rerun_doc.is_none() {
            let locked: BTreeSet<String> = layers
                .iter()
                .filter_map(|layer| layer.get("doc").and_then(Value::as_str))
                .map(str::to_string)
                .collect();
            for doc in DOCS {
                if !locked.contains(*doc) {
                    next_doc = doc.to_string();
                    break;
                }
            }
        }
        std::fs::create_dir_all(&spec_dir)
            .map_err(|error| format!("failed to create {spec_dir}: {error}"))?;
    }
    state["current"] = Value::Null;
    save_state(&state)?;
    eprintln!(
        "kiro-spec prepare: issue=#{issue_number} spec={spec} trunk={} stack_base={} locked={} next={next_doc} fingerprint={}",
        state.get("trunk").and_then(Value::as_str).unwrap_or(""),
        state.get("stack_base").and_then(Value::as_str).unwrap_or(""),
        layers.len(),
        &fingerprint[..fingerprint.len().min(12)]
    );
    print_context(context_updates(json!({
        "next_doc": next_doc,
        "spec_name": spec,
        "issue_number": issue_number.to_string(),
        "stack_base": state.get("stack_base").and_then(Value::as_str).unwrap_or(""),
        "rerun_doc": rerun_doc.unwrap_or_default(),
        "rerun_pr": state.get("rerun_pr").map(value_text).unwrap_or_default(),
    })));
    Ok(())
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn lock(args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err("usage: tools.py lock <doc> <layer>".to_string());
    }
    let doc = args[0].as_str();
    let layer = args[1]
        .parse::<i64>()
        .map_err(|_| format!("unknown doc/layer: {doc} {}", args[1]))?;
    let Some(index) = DOCS.iter().position(|candidate| *candidate == doc) else {
        return Err(format!("unknown doc/layer: {doc} {layer}"));
    };
    if layer != (index + 1) as i64 {
        return Err(format!("unknown doc/layer: {doc} {layer}"));
    }
    let mut state = load_state()?;
    let spec = state
        .get("spec")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let spec_dir = format!(".kiro/specs/{spec}");
    let doc_path = format!("{spec_dir}/{doc}.md");
    if !std::path::Path::new(&doc_path).is_file() {
        return Err(format!(
            "{doc_path} does not exist; the {doc} stage did not write it"
        ));
    }
    let text = std::fs::read(&doc_path)
        .map(|bytes| String::from_utf8_lossy(&bytes).to_string())
        .map_err(|error| format!("failed to read {doc_path}: {error}"))?;
    if text.trim().chars().count() < 200 {
        return Err(format!(
            "{doc_path} is empty or trivial ({} bytes); refusing to lock it",
            text.trim().len()
        ));
    }
    if Regex::new(r"\{\{[A-Z0-9_]+\}\}")
        .expect("placeholder regex")
        .is_match(&text)
    {
        return Err(format!(
            "{doc_path} still contains unfilled template placeholders"
        ));
    }
    if !text.trim_start().starts_with('#') {
        return Err(format!("{doc_path} does not start with a Markdown heading"));
    }
    if doc == "tasks"
        && !Regex::new(r"(?m)^- \[ \]\*? \d+(?:\.\d+)?\.? \S")
            .expect("task regex")
            .is_match(&text)
    {
        return Err(format!("{doc_path} has no '- [ ] N' task entries"));
    }
    let layers: Vec<Value> = state
        .get("layers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let rerun = state.get("rerun_doc").and_then(Value::as_str) == Some(doc);
    if layers
        .iter()
        .any(|item| item.get("doc").and_then(Value::as_str) == Some(doc))
        && !rerun
    {
        return Err(format!(
            "layer {layer} ({doc}) is already locked in the state file"
        ));
    }
    if doc != "brief" {
        let meta_path = format!("{spec_dir}/spec.json");
        let mut meta = if std::path::Path::new(&meta_path).exists() {
            std::fs::read_to_string(&meta_path)
                .ok()
                .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({}))
        } else {
            json!({})
        };
        meta.as_object_mut()
            .expect("object")
            .entry("feature_name")
            .or_insert(json!(spec));
        meta.as_object_mut()
            .expect("object")
            .entry("created_at")
            .or_insert_with(|| {
                state
                    .get("created_at")
                    .cloned()
                    .unwrap_or_else(|| json!(now_iso()))
            });
        meta.as_object_mut()
            .expect("object")
            .entry("language")
            .or_insert(json!("en"));
        if !meta.get("approvals").map(Value::is_object).unwrap_or(false) {
            meta["approvals"] = json!({});
        }
        for key in &DOCS[1..] {
            let approvals = meta["approvals"].as_object_mut().expect("approvals");
            let entry = approvals
                .entry((*key).to_string())
                .or_insert_with(|| json!({}));
            if !entry.is_object() {
                *entry = json!({});
            }
            let object = entry.as_object_mut().expect("entry");
            object.entry("generated").or_insert(json!(false));
            object.entry("approved").or_insert(json!(false));
        }
        meta["updated_at"] = Value::String(now_iso());
        match doc {
            "requirements" => {
                meta["phase"] = json!("requirements-generated");
                meta["approvals"]["requirements"]["generated"] = json!(true);
            }
            "design" => {
                meta["phase"] = json!("design-generated");
                meta["approvals"]["design"]["generated"] = json!(true);
            }
            "tasks" => {
                meta["phase"] = json!("tasks-generated");
                meta["approvals"]["tasks"]["generated"] = json!(true);
                meta["approvals"]["requirements"]["approved"] = json!(true);
                meta["approvals"]["design"]["approved"] = json!(true);
                meta["approvals"]["tasks"]["approved"] = json!(true);
                meta["ready_for_implementation"] = json!(true);
            }
            _ => {}
        }
        meta.as_object_mut()
            .expect("object")
            .entry("ready_for_implementation")
            .or_insert(json!(false));
        crate::common::write_json_newline(&meta_path, &meta)?;
    }
    if layer > 1 && (layers.len() as i64) < layer - 1 {
        return Err(format!(
            "cannot lock layer {layer}: earlier layers are missing from the state file"
        ));
    }
    let base_name = if layer == 1 {
        state
            .get("stack_base")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    } else {
        layers
            .get((layer - 2) as usize)
            .and_then(|item| item.get("branch"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let base = if layer > 1 {
        layers
            .get((layer - 2) as usize)
            .and_then(|item| item.get("sha"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    } else {
        let spec_ref = format!("refs/remotes/origin/{base_name}^{{commit}}");
        run_allow(&["git", "rev-parse", "--verify", "--quiet", spec_ref.as_str()])
    };
    if base.is_empty() {
        return Err(format!(
            "base branch origin/{base_name} is not available locally; fetch it and retry"
        ));
    }
    if rerun {
        for downstream in DOCS.iter().skip(layer as usize) {
            let stale = format!("{spec_dir}/{downstream}.md");
            let _ = std::fs::remove_file(stale);
        }
        if layer <= 2 {
            for stale in [
                format!("{spec_dir}/spec.json"),
                format!("{spec_dir}/research.md"),
            ] {
                let _ = std::fs::remove_file(stale);
            }
        } else if layer == 3 {
            let _ = std::fs::remove_file(format!("{spec_dir}/research.md"));
        }
    }
    let index = ".git/kiro-spec-lock-index";
    let _ = std::fs::remove_file(index);
    let envs = vec![("GIT_INDEX_FILE", index.to_string())];
    run_env(&["git", "read-tree", base.as_str()], &envs)?;
    run_env(&["git", "add", "-A", "--", spec_dir.as_str()], &envs)?;
    let tree = run_env(&["git", "write-tree"], &envs)?;
    let _ = std::fs::remove_file(index);
    let mut ident = crate::common::commit_ident_args();
    let mut commit = vec!["git".to_string()];
    commit.append(&mut ident);
    commit.extend([
        "commit-tree".to_string(),
        tree.clone(),
        "-p".to_string(),
        base,
        "-m".to_string(),
        format!("docs({spec}): add {doc}"),
    ]);
    let tip = run_cmd(&commit)?;
    let branch = format!("stack/{spec}/{layer}-{doc}");
    let old = layers
        .iter()
        .find(|item| item.get("doc").and_then(Value::as_str) == Some(doc));
    let lease = if let Some(old) = old {
        format!(
            "--force-with-lease=refs/heads/{branch}:{}",
            old.get("sha").and_then(Value::as_str).unwrap_or("")
        )
    } else {
        "--force-with-lease".to_string()
    };
    let push_ref = format!("{tip}:refs/heads/{branch}");
    run_cmd(&[
        "git",
        "push",
        "--quiet",
        lease.as_str(),
        "origin",
        push_ref.as_str(),
    ])?;
    let mut updated_layers: Vec<Value> = layers
        .iter()
        .filter(|item| item.get("layer").and_then(Value::as_i64).unwrap_or(0) < layer)
        .cloned()
        .collect();
    updated_layers.push(json!({"layer": layer, "doc": doc, "branch": branch, "sha": tip}));
    updated_layers.sort_by_key(|item| item["layer"].as_i64().unwrap_or(0));
    state["layers"] = Value::Array(updated_layers);
    state["current"] = Value::Null;
    save_state(&state)?;
    eprintln!(
        "kiro-spec lock: doc={doc} layer={layer} branch={branch} sha={}",
        &tip[..tip.len().min(12)]
    );
    if rerun {
        let feedback = state
            .get("feedback")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let repo_slug = state
            .get("repo")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let (owner, repo) = repo_slug.split_once('/').unwrap_or(("", ""));
        let pr = state.get("rerun_pr").and_then(Value::as_i64).unwrap_or(0);
        resolve_feedback(owner, repo, pr, &feedback, &mut state)?;
        eprintln!(
            "kiro-spec lock: replied to and resolved {} review comments on PR #{pr}",
            feedback.len()
        );
        state["feedback_resolved"] = json!(true);
        save_state(&state)?;
    }
    if doc == "tasks" && state.get("rerun_doc").and_then(Value::as_str).is_some() {
        if let Some(object) = state.as_object_mut() {
            for key in [
                "rerun_doc",
                "rerun_pr",
                "feedback",
                "feedback_resolved",
                "replied_comment_ids",
            ] {
                object.remove(key);
            }
        }
        save_state(&state)?;
    }
    Ok(())
}

fn find_open_pr(slug: &str, owner: &str, head: &str) -> Result<Option<Value>, String> {
    let query = urlencode_pairs(&[
        ("state", "open"),
        ("head", &format!("{owner}:{head}")),
        ("per_page", "100"),
    ]);
    let (_, prs) = gh_spec(
        "GET",
        &format!("/repos/{slug}/pulls?{query}"),
        None,
        &[200, 201, 204],
    )?;
    let prs = prs
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default();
    if prs.len() > 1 {
        let numbers: Vec<Value> = prs
            .iter()
            .filter_map(|pr| pr.get("number").cloned())
            .collect();
        return Err(format!(
            "multiple open pull requests for head {head}: {numbers:?}"
        ));
    }
    Ok(prs.into_iter().next())
}

fn publish() -> Result<(), String> {
    let state = load_state()?;
    let layers = state
        .get("layers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if layers.is_empty() {
        eprintln!("kiro-spec publish: no stack layers exist; nothing to do");
        return Ok(());
    }
    let docs: Vec<String> = layers
        .iter()
        .filter_map(|layer| layer.get("doc").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    if docs != DOCS {
        return Err(format!(
            "expected four stack layers {DOCS:?} but found {docs:?}; refusing to publish"
        ));
    }
    let (owner, repo) = origin_repo()?;
    let slug = format!("{owner}/{repo}");
    let spec = state
        .get("spec")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let issue_number = state.get("issue").and_then(Value::as_i64).unwrap_or(0);
    let issue_url = state.get("issue_url").and_then(Value::as_str).unwrap_or("");
    let stack_base = state
        .get("stack_base")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .or_else(|| state.get("trunk").and_then(Value::as_str))
        .unwrap_or("main")
        .to_string();
    let blurb = |doc: &str| -> &str {
        match doc {
            "brief" => "Problem statement, current state, chosen approach, and scope.",
            "requirements" => {
                "EARS-formatted requirements with acceptance criteria and boundary context."
            }
            "design" => "Technical design, interfaces, and requirements traceability.",
            "tasks" => "Ready-to-implement task breakdown with requirement mappings.",
            _ => "",
        }
    };
    let mut base = stack_base;
    let mut pr_numbers = Vec::new();
    for layer in &layers {
        let head = layer
            .get("branch")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let doc = layer.get("doc").and_then(Value::as_str).unwrap_or("");
        let pr = if let Some(pr) = find_open_pr(&slug, &owner, &head)? {
            eprintln!(
                "kiro-spec publish: reusing PR #{} for {head}",
                pr.get("number").map(value_text).unwrap_or_default()
            );
            pr
        } else {
            let mut body = format!(
                "Part {}/4 of the Kiro spec `{spec}` for issue #{issue_number}.\n\n{}\n\nRefs #{issue_number} - {issue_url}\n\nSpec directory: `.kiro/specs/{spec}/`. Generated by the kiro-spec workflow; the stack delivers the ready-to-implement spec.",
                layer.get("layer").and_then(Value::as_i64).unwrap_or(0),
                blurb(doc)
            );
            if doc == "tasks" {
                body.push_str(&format!("\n\nCloses #{issue_number}"));
            }
            let (status, created) = gh_spec(
                "POST",
                &format!("/repos/{slug}/pulls"),
                Some(&json!({
                    "title": format!("docs({spec}): add {doc}"),
                    "head": head,
                    "base": base,
                    "draft": false,
                    "body": body,
                })),
                &[201, 422],
            )?;
            if status == 422 {
                find_open_pr(&slug, &owner, &head)?.ok_or_else(|| {
                    format!(
                        "pull request create for head {head} returned 422 and no open PR exists"
                    )
                })?
            } else {
                created.unwrap_or_else(|| json!({}))
            }
        };
        if doc != "tasks" || !state.get("rerun_doc").map(Value::is_null).unwrap_or(true) {
            eprintln!(
                "kiro-spec publish: created/reused PR #{} for {head} -> {base}",
                pr.get("number").map(value_text).unwrap_or_default()
            );
        }
        let pr_base = pr
            .pointer("/base/ref")
            .and_then(Value::as_str)
            .unwrap_or("");
        if pr_base != base {
            return Err(format!(
                "PR #{} base is '{pr_base}' but expected '{base}'; refusing to continue",
                pr.get("number").map(value_text).unwrap_or_default()
            ));
        }
        pr_numbers.push(pr.get("number").and_then(Value::as_i64).unwrap_or(0));
        base = head;
    }
    let mut stack_number: Option<i64> = None;
    let mut stack_members: Vec<i64> = Vec::new();
    let (_, stacks) = gh_spec(
        "GET",
        &format!("/repos/{slug}/stacks?per_page=100"),
        None,
        &[200, 201, 204],
    )?;
    for stack in stacks
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default()
    {
        let members: Vec<i64> = stack
            .get("pull_requests")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|pr| pr.get("number").and_then(Value::as_i64))
            .collect();
        if members.iter().any(|number| pr_numbers.contains(number)) {
            stack_number = stack.get("number").and_then(Value::as_i64);
            stack_members = members;
            break;
        }
    }
    if pr_numbers.len() < 2 {
        eprintln!(
            "kiro-spec publish: single PR #{}; GitHub native stacks require at least two PRs, skipping stack creation",
            pr_numbers[0]
        );
        return Ok(());
    }
    if stack_number.is_none() {
        let (_, created) = gh_spec(
            "POST",
            &format!("/repos/{slug}/stacks"),
            Some(&json!({"pull_requests": pr_numbers})),
            &[200, 201, 204],
        )?;
        let created = created.unwrap_or_else(|| json!({}));
        stack_number = created.get("number").and_then(Value::as_i64);
        eprintln!(
            "kiro-spec publish: created stack #{} {pr_numbers:?}",
            stack_number
                .map(|number| number.to_string())
                .unwrap_or_default()
        );
    } else if let Some(number) = stack_number {
        let missing: Vec<i64> = pr_numbers
            .iter()
            .copied()
            .filter(|pr| !stack_members.contains(pr))
            .collect();
        if !missing.is_empty() {
            if !stack_members.is_empty() {
                let (_, top_pr) = gh_spec(
                    "GET",
                    &format!(
                        "/repos/{slug}/pulls/{}",
                        stack_members[stack_members.len() - 1]
                    ),
                    None,
                    &[200, 201, 204],
                )?;
                let (_, first_new) = gh_spec(
                    "GET",
                    &format!("/repos/{slug}/pulls/{}", missing[0]),
                    None,
                    &[200, 201, 204],
                )?;
                let top_head = top_pr
                    .as_ref()
                    .and_then(|pr| pr.pointer("/head/ref"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let first_base = first_new
                    .as_ref()
                    .and_then(|pr| pr.pointer("/base/ref"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if first_base != top_head {
                    return Err(format!(
                        "stack #{number} append precondition failed: PR #{} base '{first_base}' != current top PR #{} head '{top_head}'",
                        missing[0],
                        stack_members[stack_members.len() - 1]
                    ));
                }
            }
            gh_spec(
                "POST",
                &format!("/repos/{slug}/stacks/{number}/add"),
                Some(&json!({"pull_requests": missing})),
                &[200, 201, 204],
            )?;
            eprintln!("kiro-spec publish: appended {missing:?} to stack #{number}");
        } else {
            eprintln!(
                "kiro-spec publish: stack #{number} already contains all {} PRs",
                pr_numbers.len()
            );
        }
        let (_, final_value) = gh_spec(
            "GET",
            &format!("/repos/{slug}/stacks/{number}"),
            None,
            &[200, 201, 204],
        )?;
        let final_value = final_value.unwrap_or_else(|| json!({}));
        let order: Vec<i64> = final_value
            .get("pull_requests")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|pr| pr.get("number").and_then(Value::as_i64))
            .collect();
        eprintln!(
            "kiro-spec publish: stack #{number} bottom-to-top: {order:?} (base {})",
            final_value
                .pointer("/base/ref")
                .and_then(Value::as_str)
                .unwrap_or("")
        );
    }
    Ok(())
}

pub fn run(args: &[String]) -> Result<(), String> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err("usage: tools.py <prepare|lock|publish> [args]".to_string());
    };
    let rest = &args[1..];
    match command {
        "prepare" => prepare(rest),
        "lock" => lock(rest),
        "publish" => publish(),
        other => Err(format!("unknown command '{other}'")),
    }
}
