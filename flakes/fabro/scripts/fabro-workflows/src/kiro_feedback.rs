use crate::common::{
    context_updates, gh, http_send, now_iso, origin_repo, parse_pr_ref, print_context, remote_head,
    run as run_cmd, run_allow, run_output, run_with_env, stdout_trim,
};
use serde_json::{json, Value};
use std::time::Duration;

const STATE_PATH: &str = ".git/kiro-feedback-state.json";
const FEEDBACK_PATH: &str = ".git/kiro-feedback.json";
const FEEDBACK_MD: &str = ".git/kiro-feedback.md";
const CI_MD: &str = ".git/kiro-feedback-ci.md";
const USER_AGENT: &str = "fabro-kiro-feedback-workflow";
const MAX_FIX_ROUNDS: i64 = 2;
const FAILED_STATES: &[&str] = &[
    "FAILURE",
    "ERROR",
    "TIMED_OUT",
    "CANCELLED",
    "CANCELED",
    "ACTION_REQUIRED",
    "STARTUP_FAILURE",
    "STALE",
];
const GREEN_STATES: &[&str] = &["SUCCESS", "NEUTRAL", "SKIPPED"];

fn api_base() -> String {
    std::env::var("KIRO_FEEDBACK_GITHUB_API_BASE")
        .unwrap_or_else(|_| "https://api.github.com".to_string())
        .trim_end_matches('/')
        .to_string()
}

fn gh_call(method: &str, path: &str, body: Option<&Value>) -> Result<(u16, Option<Value>), String> {
    gh(
        method,
        &api_base(),
        path,
        body,
        &[200, 201, 204],
        "GITHUB_TOKEN",
        USER_AGENT,
    )
}

fn graphql(query: &str, variables: Value) -> Result<Value, String> {
    let token = std::env::var("GITHUB_TOKEN").unwrap_or_default();
    let token = token.trim();
    if token.is_empty() {
        return Err(
            "GITHUB_TOKEN is not set; declare [run.integrations.github.permissions] on this workflow"
                .to_string(),
        );
    }
    let base = std::env::var("KIRO_FEEDBACK_GITHUB_GRAPHQL_URL")
        .unwrap_or_else(|_| "https://api.github.com/graphql".to_string());
    let headers = vec![
        ("Authorization", format!("Bearer {token}")),
        ("Accept", "application/vnd.github+json".to_string()),
        ("Content-Type", "application/json".to_string()),
        ("User-Agent", USER_AGENT.to_string()),
    ];
    let body = json!({"query": query, "variables": variables});
    let response = http_send("POST", &base, &headers, Some(&body))
        .map_err(|error| format!("GitHub GraphQL failed: {error}"))?;
    if response.status >= 400 {
        let raw: String = response.raw.chars().take(1000).collect();
        return Err(format!(
            "GitHub GraphQL failed: HTTP {}\n{raw}",
            response.status
        ));
    }
    let body = response.json.unwrap_or_else(|| json!({}));
    if let Some(errors) = body.get("errors") {
        let errors = errors.to_string();
        return Err(format!(
            "GitHub GraphQL errors: {}",
            errors.chars().take(1000).collect::<String>()
        ));
    }
    Ok(body.get("data").cloned().unwrap_or_else(|| json!({})))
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

fn fetch_branch(refname: &str) -> Result<String, String> {
    let refspec = format!("refs/heads/{refname}");
    run_cmd(&["git", "fetch", "--quiet", "origin", refspec.as_str()])?;
    run_cmd(&["git", "rev-parse", "FETCH_HEAD"])
}

fn resolve_conflicts_take_theirs() -> Result<bool, String> {
    let paths: Vec<String> = run_allow(&["git", "diff", "--name-only", "--diff-filter=U"])
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect();
    for path in &paths {
        let checkout = run_output(&["git", "checkout", "--theirs", "--", path.as_str()])?;
        if !checkout.status.success() {
            let _ = run_allow(&["git", "rm", "-q", "--", path.as_str()]);
        }
        let _ = run_allow(&["git", "add", "--", path.as_str()]);
    }
    Ok(!paths.is_empty())
}

fn rebase_onto(sha: &str) -> Result<(), String> {
    let mut cmd = vec!["git".to_string()];
    cmd.extend(crate::common::commit_ident_args());
    cmd.extend([
        "rebase".to_string(),
        "-X".to_string(),
        "theirs".to_string(),
        sha.to_string(),
    ]);
    let envs = vec![("GIT_EDITOR", "true".to_string())];
    let mut output = run_with_env(&cmd, &envs)?;
    while !output.status.success() {
        if !resolve_conflicts_take_theirs()? {
            let _ = run_output(&["git", "rebase", "--abort"]);
            let detail = if !crate::common::stderr_trim(&output).is_empty() {
                crate::common::stderr_trim(&output)
            } else {
                stdout_trim(&output)
            };
            return Err(format!(
                "rebase onto {} failed: {}",
                &sha[..sha.len().min(12)],
                detail
            ));
        }
        let mut cont = vec!["git".to_string()];
        cont.extend(crate::common::commit_ident_args());
        cont.extend(["rebase".to_string(), "--continue".to_string()]);
        output = run_with_env(&cont, &envs)?;
    }
    Ok(())
}

fn unresolved_threads(slug: &str, number: i64) -> Result<Vec<Value>, String> {
    let (owner, repo) = slug
        .split_once('/')
        .ok_or_else(|| format!("invalid repository slug {slug}"))?;
    let query = r#"
    query($owner:String!,$repo:String!,$number:Int!,$cursor:String){
      repository(owner:$owner,name:$repo){pullRequest(number:$number){
        reviewThreads(first:100,after:$cursor){
          nodes{id isResolved path line comments(first:20){nodes{author{login} body}}}
          pageInfo{hasNextPage endCursor}
        }
      }}
    }
    "#;
    let mut threads = Vec::new();
    let mut cursor = Value::Null;
    loop {
        let data = graphql(
            query,
            json!({"owner": owner, "repo": repo, "number": number, "cursor": cursor}),
        )?;
        let pr = data
            .pointer("/repository/pullRequest")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let page = pr
            .get("reviewThreads")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let nodes = page
            .get("nodes")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for thread in nodes {
            if thread
                .get("isResolved")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                continue;
            }
            let comments: Vec<Value> = thread
                .pointer("/comments/nodes")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|comment| {
                    !comment
                        .get("body")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .is_empty()
                })
                .map(|comment| {
                    json!({
                        "author": comment.pointer("/author/login").and_then(Value::as_str).unwrap_or(""),
                        "body": comment.get("body").and_then(Value::as_str).unwrap_or(""),
                    })
                })
                .collect();
            if comments.is_empty() {
                continue;
            }
            threads.push(json!({
                "id": thread.get("id").and_then(Value::as_str).unwrap_or(""),
                "path": thread.get("path").and_then(Value::as_str).unwrap_or(""),
                "line": thread.get("line").cloned().unwrap_or(Value::Null),
                "comments": comments,
            }));
        }
        let info = page.get("pageInfo").cloned().unwrap_or_else(|| json!({}));
        if !info
            .get("hasNextPage")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return Ok(threads);
        }
        cursor = info.get("endCursor").cloned().unwrap_or(Value::Null);
    }
}

fn truthy_line(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::Bool(flag) if !*flag => None,
        Value::Number(number) if number.as_i64() == Some(0) => None,
        Value::String(text) if text.is_empty() => None,
        Value::Number(number) => Some(number.to_string()),
        Value::String(text) => Some(text.clone()),
        other => Some(other.to_string()),
    }
}

fn write_feedback_md(state: &Value, threads: &[Value]) -> Result<(), String> {
    let pr = state.get("pr").map(value_text).unwrap_or_default();
    let mut lines = vec![
        format!("# Unresolved review feedback for pull request #{pr}"),
        String::new(),
    ];
    for thread in threads {
        let mut location = thread
            .get("path")
            .and_then(Value::as_str)
            .filter(|path| !path.is_empty())
            .unwrap_or("(file)")
            .to_string();
        if let Some(line) = thread.get("line").and_then(truthy_line) {
            location = format!("{location}:{line}");
        }
        lines.push(format!("## {location}"));
        if let Some(comments) = thread.get("comments").and_then(Value::as_array) {
            for comment in comments {
                let author = comment
                    .get("author")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .unwrap_or("unknown");
                let body = comment
                    .get("body")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                lines.push(format!("- @{author}: {body}"));
            }
        }
        lines.push(String::new());
    }
    std::fs::write(FEEDBACK_MD, format!("{}\n", lines.join("\n")))
        .map_err(|error| format!("failed to write {FEEDBACK_MD}: {error}"))
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn prepare(args: &[String]) -> Result<(), String> {
    let number = parse_pr_ref(args.first().map(String::as_str).unwrap_or(""))?;
    let branch_in = args
        .get(1)
        .map(|value| value.trim().to_string())
        .unwrap_or_default();
    let base_in = args
        .get(2)
        .map(|value| value.trim().to_string())
        .unwrap_or_default();
    let slug = origin_repo().map(|(owner, repo)| format!("{owner}/{repo}"))?;
    run_cmd(&["git", "fetch", "--prune", "--quiet", "origin"])?;
    if run_allow(&["git", "rev-parse", "--is-shallow-repository"]) == "true" {
        run_cmd(&["git", "fetch", "--quiet", "--unshallow", "origin"])?;
    }
    let (_, pr) = gh_call("GET", &format!("/repos/{slug}/pulls/{number}"), None)?;
    let pr = pr.ok_or_else(|| format!("pull request #{number} response was empty"))?;
    let head = pr.get("head").cloned().unwrap_or(Value::Null);
    let base = pr.get("base").cloned().unwrap_or(Value::Null);
    if pr.get("merged").and_then(Value::as_bool).unwrap_or(false)
        || pr.get("state").and_then(Value::as_str).unwrap_or("") != "open"
    {
        let state = if pr.get("merged").and_then(Value::as_bool).unwrap_or(false) {
            "merged".to_string()
        } else {
            pr.get("state")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_string()
        };
        return Err(format!(
            "pull request #{number} is {state}; refusing to work on a non-open pull request"
        ));
    }
    let head_slug = head
        .pointer("/repo/full_name")
        .and_then(Value::as_str)
        .unwrap_or("");
    if head_slug != slug {
        let label = head
            .get("label")
            .and_then(Value::as_str)
            .or_else(|| head.get("ref").and_then(Value::as_str))
            .unwrap_or("?");
        return Err(format!(
            "pull request #{number} head '{label}' is not in {slug}; fork pull requests are unsupported"
        ));
    }
    let branch = head
        .get("ref")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if branch.is_empty() {
        return Err(format!("pull request #{number} has no head branch"));
    }
    if !branch_in.is_empty() && branch_in != branch {
        return Err(format!(
            "pull request #{number} head is '{branch}' but the stack records '{branch_in}'; refusing to act on a moved branch"
        ));
    }
    let base_ref = if !base_in.is_empty() {
        base_in.clone()
    } else {
        base.get("ref")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    if base_ref.is_empty() {
        return Err(format!(
            "pull request #{number} has no base branch and no base input was given"
        ));
    }
    let pr_base = base.get("ref").and_then(Value::as_str).unwrap_or("");
    if !base_in.is_empty() && !pr_base.is_empty() && base_in != pr_base {
        return Err(format!(
            "pull request #{number} base is '{pr_base}' but the stack records '{base_in}'; refusing to rebase on a mismatched base"
        ));
    }
    let refspec = format!("refs/heads/{branch}");
    run_cmd(&["git", "fetch", "--quiet", "origin", refspec.as_str()])?;
    run_cmd(&[
        "git",
        "checkout",
        "--quiet",
        "-B",
        branch.as_str(),
        "FETCH_HEAD",
    ])?;
    let remote_sha = run_cmd(&["git", "rev-parse", "HEAD"])?;
    let base_sha = fetch_branch(&base_ref)?;
    let mut state = json!({
        "pr": number,
        "repo": slug,
        "branch": branch,
        "base": base_ref,
        "base_sha": base_sha,
        "remote_sha": remote_sha,
        "head_sha": remote_sha,
        "rebased": false,
        "fix_round": 0,
        "created_at": now_iso(),
    });
    save_state(&state)?;
    rebase_onto(&base_sha)?;
    let head_sha = run_cmd(&["git", "rev-parse", "HEAD"])?;
    state["head_sha"] = Value::String(head_sha.clone());
    state["rebased"] = Value::Bool(head_sha != remote_sha);
    save_state(&state)?;
    let rebased = state["rebased"].as_bool().unwrap_or(false);
    eprintln!(
        "kiro-feedback prepare: pr=#{number} branch={branch} base={base_ref} rebased={rebased}"
    );
    print_context(context_updates(json!({
        "pr_number": number.to_string(),
        "pr_branch": branch,
        "base_branch": base_ref,
        "rebased": if rebased { "true" } else { "false" },
    })));
    Ok(())
}

fn collect() -> Result<(), String> {
    let state = load_state()?;
    let repo = state.get("repo").and_then(Value::as_str).unwrap_or("");
    let number = state.get("pr").and_then(Value::as_i64).unwrap_or(0);
    let threads = unresolved_threads(repo, number)?;
    write_feedback_md(&state, &threads)?;
    let feedback = json!({"pr": number, "repo": repo, "threads": threads});
    crate::common::write_json(FEEDBACK_PATH, &feedback)?;
    eprintln!(
        "kiro-feedback collect: pr=#{number} unresolved_threads={}",
        threads.len()
    );
    print_context(context_updates(json!({
        "has_feedback": if threads.is_empty() { "false" } else { "true" },
        "feedback_threads": threads.len().to_string(),
    })));
    Ok(())
}

fn amend() -> Result<(), String> {
    let mut state = load_state()?;
    let branch = state
        .get("branch")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let base_sha = state
        .get("base_sha")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if branch.is_empty() || base_sha.is_empty() {
        return Err(format!(
            "state file {STATE_PATH} is missing branch/base_sha; start a fresh run"
        ));
    }
    if std::path::Path::new(".git/rebase-merge").is_dir()
        || std::path::Path::new(".git/rebase-apply").is_dir()
    {
        return Err(
            "a git rebase is still in progress; finish or abort it before pushing".to_string(),
        );
    }
    let range = format!("{base_sha}..HEAD");
    let count = run_cmd(&["git", "rev-list", "--count", range.as_str()])?
        .parse::<i64>()
        .unwrap_or(0);
    if count != 1 {
        return Err(format!(
            "branch {branch} carries {count} commits over its base; the stack requires exactly one commit per layer"
        ));
    }
    run_cmd(&["git", "add", "-A"])?;
    let staged = run_output(&["git", "diff", "--cached", "--quiet"])?
        .status
        .code()
        .unwrap_or(0)
        == 1;
    if staged {
        let mut cmd = vec!["git".to_string()];
        cmd.extend(crate::common::commit_ident_args());
        cmd.extend([
            "commit".to_string(),
            "--amend".to_string(),
            "--no-edit".to_string(),
            "--no-gpg-sign".to_string(),
            "--no-verify".to_string(),
        ]);
        run_cmd(&cmd)?;
    }
    let head = run_cmd(&["git", "rev-parse", "HEAD"])?;
    let mut pushed = false;
    let remote = remote_head(&branch);
    if remote.as_deref() != Some(head.as_str()) {
        let expected = state
            .get("remote_sha")
            .and_then(Value::as_str)
            .map(str::to_string);
        if let (Some(remote_sha), Some(expected_sha)) = (&remote, &expected) {
            if !expected_sha.is_empty() && remote_sha != expected_sha {
                return Err(format!(
                    "push_stale: remote branch {branch} moved from {} to {} while this run was working; refusing to overwrite it",
                    &expected_sha[..expected_sha.len().min(12)],
                    &remote_sha[..remote_sha.len().min(12)]
                ));
            }
        }
        let mut cmd = vec!["git".to_string(), "push".to_string(), "--quiet".to_string()];
        if let Some(remote_sha) = &remote {
            cmd.push(format!(
                "--force-with-lease=refs/heads/{branch}:{remote_sha}"
            ));
        }
        cmd.push("origin".to_string());
        cmd.push(format!("HEAD:refs/heads/{branch}"));
        let push = run_output(&cmd)?;
        if !push.status.success() {
            let detail = if !crate::common::stderr_trim(&push).is_empty() {
                crate::common::stderr_trim(&push)
            } else {
                stdout_trim(&push)
            };
            return Err(format!("command failed: {}\n{detail}", cmd.join(" ")));
        }
        pushed = true;
    }
    state["head_sha"] = Value::String(head.clone());
    state["remote_sha"] = Value::String(head.clone());
    state["pushed"] = Value::Bool(pushed);
    save_state(&state)?;
    let pr = state.get("pr").and_then(Value::as_i64).unwrap_or(0);
    eprintln!(
        "kiro-feedback amend: pr=#{pr} head={} amended={staged} pushed={pushed}",
        &head[..head.len().min(12)]
    );
    print_context(context_updates(json!({
        "head_sha": head,
        "amended": if staged { "true" } else { "false" },
        "pushed": if pushed { "true" } else { "false" },
    })));
    Ok(())
}

fn ci_contexts(slug: &str, sha: &str) -> Result<Vec<Value>, String> {
    let mut contexts = Vec::new();
    let (_, runs) = gh_call(
        "GET",
        &format!("/repos/{slug}/commits/{sha}/check-runs?filter=latest&per_page=100"),
        None,
    )?;
    for check in runs
        .and_then(|value| value.get("check_runs").and_then(Value::as_array).cloned())
        .unwrap_or_default()
    {
        let status = check.get("status").and_then(Value::as_str).unwrap_or("");
        let state = if status == "completed" {
            check
                .get("conclusion")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_uppercase()
        } else {
            status.to_uppercase()
        };
        contexts.push(json!({
            "name": check.get("name").and_then(Value::as_str).unwrap_or(""),
            "state": state,
            "url": check.get("details_url").and_then(Value::as_str).unwrap_or(""),
        }));
    }
    let (_, status) = gh_call(
        "GET",
        &format!("/repos/{slug}/commits/{sha}/status?per_page=100"),
        None,
    )?;
    for item in status
        .and_then(|value| value.get("statuses").and_then(Value::as_array).cloned())
        .unwrap_or_default()
    {
        contexts.push(json!({
            "name": item.get("context").and_then(Value::as_str).unwrap_or(""),
            "state": item.get("state").and_then(Value::as_str).unwrap_or("").to_uppercase(),
            "url": item.get("target_url").and_then(Value::as_str).unwrap_or(""),
        }));
    }
    Ok(contexts)
}

pub fn ci_state(contexts: &[Value]) -> String {
    if contexts.is_empty() {
        return "none".to_string();
    }
    if contexts.iter().any(|context| {
        context
            .get("state")
            .and_then(Value::as_str)
            .map(|state| FAILED_STATES.contains(&state))
            .unwrap_or(false)
    }) {
        return "failed".to_string();
    }
    if contexts.iter().any(|context| {
        context
            .get("state")
            .and_then(Value::as_str)
            .map(|state| !GREEN_STATES.contains(&state))
            .unwrap_or(true)
    }) {
        return "pending".to_string();
    }
    "success".to_string()
}

fn write_ci_md(state: &Value, failures: &[Value]) -> Result<(), String> {
    let pr = state.get("pr").map(value_text).unwrap_or_default();
    let mut lines = vec![
        format!("# Failed CI checks for pull request #{pr}"),
        String::new(),
    ];
    for failure in failures {
        lines.push(format!(
            "- `{}` ({}): {}",
            failure
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("check"),
            failure
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("FAILURE"),
            failure.get("url").and_then(Value::as_str).unwrap_or("")
        ));
    }
    std::fs::write(CI_MD, format!("{}\n", lines.join("\n")))
        .map_err(|error| format!("failed to write {CI_MD}: {error}"))
}

fn await_ci() -> Result<(), String> {
    let state = load_state()?;
    let sha = state
        .get("head_sha")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .or_else(|| state.get("remote_sha").and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    if sha.is_empty() {
        return Err(format!(
            "state file {STATE_PATH} has no head_sha; prepare must run first"
        ));
    }
    let max_attempts = std::env::var("KIRO_FEEDBACK_CI_ATTEMPTS")
        .ok()
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(20);
    let poll_seconds = std::env::var("KIRO_FEEDBACK_CI_POLL_SECONDS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(60);
    let repo = state.get("repo").and_then(Value::as_str).unwrap_or("");
    for attempt in 1..=max_attempts {
        let contexts = ci_contexts(repo, &sha)?;
        let result = ci_state(&contexts);
        eprintln!(
            "kiro-feedback await-ci: attempt={attempt} state={result} checks={}",
            contexts.len()
        );
        if result == "failed" {
            let failures: Vec<Value> = contexts
                .iter()
                .filter(|context| {
                    context
                        .get("state")
                        .and_then(Value::as_str)
                        .map(|state| FAILED_STATES.contains(&state))
                        .unwrap_or(false)
                })
                .cloned()
                .collect();
            write_ci_md(&state, &failures)?;
            print_context(context_updates(json!({
                "ci_result": "failed",
                "ci_failures": failures.len().to_string(),
            })));
            return Ok(());
        }
        if result == "success" {
            print_context(context_updates(json!({
                "ci_result": "success",
                "ci_checks": contexts.len().to_string(),
            })));
            return Ok(());
        }
        if result == "none" && attempt >= 3 {
            eprintln!(
                "kiro-feedback await-ci: no checks registered for {}; treating CI as satisfied",
                &sha[..sha.len().min(12)]
            );
            print_context(context_updates(json!({
                "ci_result": "success",
                "ci_checks": "0",
            })));
            return Ok(());
        }
        if attempt < max_attempts {
            std::thread::sleep(Duration::from_secs(poll_seconds));
        }
    }
    Err(format!(
        "CI for {} did not finish within {max_attempts} polls; refusing to mark the layer complete",
        &sha[..sha.len().min(12)]
    ))
}

fn rework() -> Result<(), String> {
    use std::io::IsTerminal;
    use std::io::Read;
    let raw = if std::io::stdin().is_terminal() {
        String::new()
    } else {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|error| format!("failed to read stdin: {error}"))?;
        text.trim().to_string()
    };
    let current = raw.parse::<i64>().unwrap_or(0);
    let round = current + 1;
    let mut state = load_state()?;
    state["fix_round"] = json!(round);
    save_state(&state)?;
    let mut updates = json!({"fix_round": round.to_string()});
    if round > MAX_FIX_ROUNDS {
        updates["stage_failure"] = Value::String(format!(
            "CI still fails after {MAX_FIX_ROUNDS} fix rounds; inspect {CI_MD}"
        ));
    }
    println!(
        "{}",
        serde_json::to_string(&json!({"outcome": "succeeded", "context_updates": updates}))
            .expect("JSON serialization")
    );
    Ok(())
}

fn reply_and_resolve(thread_id: &str, body: &str) -> bool {
    let reply = r#"mutation($threadId:ID!,$body:String!){
      addPullRequestReviewThreadReply(input:{pullRequestReviewThreadId:$threadId,body:$body}){clientMutationId}}"#;
    let resolve = r#"mutation($threadId:ID!){resolveReviewThread(input:{threadId:$threadId}){thread{isResolved}}}"#;
    let _ = graphql(reply, json!({"threadId": thread_id, "body": body}));
    graphql(resolve, json!({"threadId": thread_id})).is_ok()
}

fn finish() -> Result<(), String> {
    let state = load_state()?;
    let threads: Vec<Value> = if std::path::Path::new(FEEDBACK_PATH).exists() {
        crate::common::read_json(FEEDBACK_PATH)?
            .get("threads")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let head = state
        .get("head_sha")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let short = &head[..head.len().min(12)];
    let resolved = threads
        .iter()
        .filter(|thread| {
            let id = thread.get("id").and_then(Value::as_str).unwrap_or("");
            !id.is_empty() && reply_and_resolve(id, &format!("Addressed in {short}."))
        })
        .count();
    let pr = state.get("pr").and_then(Value::as_i64).unwrap_or(0);
    eprintln!(
        "kiro-feedback finish: pr=#{pr} threads={} resolved={resolved}",
        threads.len()
    );
    print_context(context_updates(json!({
        "threads_resolved": resolved.to_string(),
        "threads_seen": threads.len().to_string(),
    })));
    Ok(())
}

pub fn run(args: &[String]) -> Result<(), String> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err(
            "usage: tools.py <prepare|collect|amend|await-ci|rework|finish> [args]".to_string(),
        );
    };
    match command {
        "prepare" => prepare(&args[1..]),
        "collect" => collect(),
        "amend" => amend(),
        "await-ci" => await_ci(),
        "rework" => rework(),
        "finish" => finish(),
        other => Err(format!("unknown command '{other}'")),
    }
}
