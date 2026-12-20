use crate::common::{
    collapse_ws, context_updates, http_send, http_send_with_timeout, now_epoch_secs, origin_repo,
    print_context, read_json, truncate_chars, urlencode_component, urlencode_pairs, write_json,
};
use crate::dispatch::{
    api_base, github_base, scan_security, FAILURE_PATH, PAGE_SIZE, QUEUE_PATH, STAGE_PATH,
    USER_AGENT,
};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

const PLAN_PATH: &str = ".git/dispatch-plan.json";
const RESULT_PATH: &str = ".git/dispatch-result.json";
const ARCHIVE_PATH: &str = ".git/dispatch-archive.json";
const MAX_PAGES: i64 = 10;
const PRUNE_MAX_PAGES: i64 = 200;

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

fn py_list(items: &[String]) -> String {
    let inner = items
        .iter()
        .map(|item| format!("'{}'", item.replace('\\', "\\\\").replace('\'', "\\'")))
        .collect::<Vec<_>>()
        .join(", ");
    format!("[{inner}]")
}

pub(crate) fn begin_stage(stage: &str) {
    let normalized = collapse_ws(stage);
    let _ = std::fs::write(STAGE_PATH, &normalized);
    let _ = write_json(FAILURE_PATH, &json!({"stage": normalized, "error": ""}));
}

pub(crate) fn record_failure(stage: &str, error: &str) {
    let normalized = collapse_ws(stage);
    let error = collapse_ws(error);
    let _ = write_json(FAILURE_PATH, &json!({"stage": normalized, "error": error}));
}

pub(crate) fn run_stage<F>(stage: &str, f: F) -> Result<(), String>
where
    F: FnOnce() -> Result<(), String>,
{
    begin_stage(stage);
    match f() {
        Ok(()) => Ok(()),
        Err(error) => {
            if !error.is_empty() {
                record_failure(stage, &error);
            }
            Err(error)
        }
    }
}

fn github_token() -> Result<String, String> {
    let token = std::env::var("GITHUB_TOKEN").unwrap_or_default();
    if token.is_empty() {
        return Err(
            "GITHUB_TOKEN is not set; declare [run.integrations.github.permissions] on this workflow"
                .to_string(),
        );
    }
    Ok(token)
}

fn scan_github(method: &str, path: &str) -> Result<Value, String> {
    let token = github_token()?;
    let headers = vec![
        ("Authorization", format!("Bearer {token}")),
        ("Accept", "application/vnd.github+json".to_string()),
        ("X-GitHub-Api-Version", "2026-03-10".to_string()),
        ("User-Agent", USER_AGENT.to_string()),
    ];
    let response = http_send(method, &format!("{}{path}", github_base()), &headers, None)
        .map_err(|error| format!("GitHub API {method} {path} failed: {error}"))?;
    if response.status >= 400 {
        return Err(format!(
            "GitHub API {method} {path} failed: HTTP {}\n{}",
            response.status,
            truncate_chars(&response.raw, 1000)
        ));
    }
    if response.raw.trim().is_empty() {
        return Ok(json!([]));
    }
    Ok(response.json.unwrap_or(Value::Null))
}

fn scan_github_delete(path: &str) -> Result<u16, String> {
    let token = github_token()?;
    let headers = vec![
        ("Authorization", format!("Bearer {token}")),
        ("Accept", "application/vnd.github+json".to_string()),
        ("X-GitHub-Api-Version", "2026-03-10".to_string()),
        ("User-Agent", USER_AGENT.to_string()),
    ];
    let response = http_send(
        "DELETE",
        &format!("{}{path}", github_base()),
        &headers,
        None,
    )?;
    if response.status == 404 {
        return Ok(404);
    }
    if response.status >= 400 {
        eprintln!(
            "dispatch scan: label cleanup failed for {path}: HTTP {} {}",
            response.status,
            truncate_chars(&response.raw, 300)
        );
        return Ok(response.status);
    }
    Ok(response.status)
}

fn scan_graphql(query: &str, variables: Value) -> Result<Value, String> {
    let token = github_token()?;
    let url = std::env::var("DISPATCH_GITHUB_GRAPHQL_URL")
        .unwrap_or_else(|_| "https://api.github.com/graphql".to_string());
    let headers = vec![
        ("Authorization", format!("Bearer {token}")),
        ("Content-Type", "application/json".to_string()),
        ("User-Agent", USER_AGENT.to_string()),
    ];
    let response = http_send(
        "POST",
        &url,
        &headers,
        Some(&json!({"query": query, "variables": variables})),
    )
    .map_err(|error| format!("GitHub GraphQL failed: {error}"))?;
    if response.status >= 400 {
        return Err(format!(
            "GitHub GraphQL failed: HTTP {}\n{}",
            response.status,
            truncate_chars(&response.raw, 1000)
        ));
    }
    Ok(response.json.unwrap_or_else(|| json!({})))
}

fn fabro_runs_scan() -> Result<Vec<Value>, String> {
    let query = urlencode_pairs(&[
        ("page[limit]", "100"),
        ("status", "pending"),
        ("status", "runnable"),
        ("status", "initializing"),
        ("status", "running"),
        ("status", "blocked"),
    ]);
    let headers = vec![
        ("Accept", "application/json".to_string()),
        ("User-Agent", USER_AGENT.to_string()),
    ];
    let response = http_send(
        "GET",
        &format!("{}/runs?{query}", api_base()),
        &headers,
        None,
    )
    .map_err(|error| format!("Fabro API GET /runs failed: {error}"))?;
    if response.status >= 400 {
        return Err(format!(
            "Fabro API GET /runs failed: HTTP {}\n{}",
            response.status,
            truncate_chars(&response.raw, 1000)
        ));
    }
    let body = response.json.unwrap_or_else(|| json!({}));
    Ok(body
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

fn scan_origin_repo() -> Result<(String, String), String> {
    origin_repo().map_err(|error| format!("{error}; pass -I repo=<owner/name>"))
}

fn run_pr_number(run: &Value) -> Option<i64> {
    if let Some(labels) = run.get("labels").and_then(Value::as_object) {
        if let Some(value) = labels.get("pr") {
            if !value.is_null() {
                let text = value_text(value);
                let re = Regex::new(r"(\d+)").ok()?;
                if let Some(captures) = re.captures(&text) {
                    if let Ok(number) = captures[1].parse::<i64>() {
                        return Some(number);
                    }
                }
            }
        }
    }
    let goal = run.get("goal").and_then(Value::as_str).unwrap_or("");
    let re = Regex::new(r"pull request (\d+)").ok()?;
    let captures = re.captures(goal)?;
    captures[1].parse::<i64>().ok()
}

const PR_QUERY: &str = r#"
query($owner:String!,$repo:String!,$number:Int!){
  repository(owner:$owner,name:$repo){
    pullRequest(number:$number){
      number
      headRefOid
      mergeable
      mergeStateStatus
      autoMergeRequest{enabledAt}
      commits(last:1){nodes{commit{
        committedDate
        statusCheckRollup{
          state
          contexts(first:100){nodes{
            __typename
            ... on CheckRun{name conclusion status detailsUrl startedAt completedAt}
            ... on StatusContext{context state targetUrl}
          }}
        }
      }}}
    }
  }
}
"#;

fn pull_request_detail(slug: &str, number: i64) -> Result<Option<Value>, String> {
    let (owner, repo) = slug
        .split_once('/')
        .ok_or_else(|| format!("invalid repository slug {slug}"))?;
    let body = scan_graphql(
        PR_QUERY,
        json!({"owner": owner, "repo": repo, "number": number}),
    )?;
    if let Some(errors) = body.get("errors") {
        if value_truthy(Some(errors)) {
            let text = serde_json::to_string(errors).unwrap_or_default();
            return Err(format!(
                "GitHub GraphQL pull request {slug}#{number} failed: {}",
                truncate_chars(&text, 1000)
            ));
        }
    }
    let pr = body
        .pointer("/data/repository/pullRequest")
        .cloned()
        .unwrap_or(Value::Null);
    Ok(if pr.is_null() { None } else { Some(pr) })
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn parse_rfc3339_epoch(value: &str) -> Option<i64> {
    let re = Regex::new(
        r"^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2}):(\d{2})(?:\.\d+)?(Z|[+-]\d{2}:\d{2})$",
    )
    .ok()?;
    let captures = re.captures(value)?;
    let year = captures[1].parse::<i64>().ok()?;
    let month = captures[2].parse::<i64>().ok()?;
    let day = captures[3].parse::<i64>().ok()?;
    let hour = captures[4].parse::<i64>().ok()?;
    let minute = captures[5].parse::<i64>().ok()?;
    let second = captures[6].parse::<i64>().ok()?;
    let days = days_from_civil(year, month, day);
    let mut seconds = days * 86_400 + hour * 3600 + minute * 60 + second;
    let timezone = &captures[7];
    if timezone != "Z" {
        let sign = if timezone.starts_with('-') { -1 } else { 1 };
        let offset_hours = timezone[1..3].parse::<i64>().ok()?;
        let offset_minutes = timezone[4..6].parse::<i64>().ok()?;
        seconds -= sign * (offset_hours * 3600 + offset_minutes * 60);
    }
    Some(seconds)
}

fn compact_failures(failures: &[Value]) -> String {
    let parts = failures
        .iter()
        .map(|failure| {
            let name =
                serde_json::to_string(failure.get("name").and_then(Value::as_str).unwrap_or(""))
                    .unwrap_or_else(|_| "\"\"".to_string());
            let conclusion = serde_json::to_string(
                failure
                    .get("conclusion")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            )
            .unwrap_or_else(|_| "\"\"".to_string());
            let details_url = serde_json::to_string(
                failure
                    .get("detailsUrl")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            )
            .unwrap_or_else(|_| "\"\"".to_string());
            format!("{{\"name\":{name},\"conclusion\":{conclusion},\"detailsUrl\":{details_url}}}")
        })
        .collect::<Vec<_>>()
        .join(",");
    format!("[{parts}]")
}

fn analyze_pull_request(pr: &Value) -> Value {
    let node = pr
        .get("commits")
        .and_then(|commits| commits.get("nodes"))
        .and_then(Value::as_array)
        .and_then(|nodes| nodes.last())
        .cloned()
        .unwrap_or_else(|| json!({}));
    let commit = node.get("commit").cloned().unwrap_or_else(|| json!({}));
    let rollup = commit
        .get("statusCheckRollup")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let contexts = rollup
        .pointer("/contexts/nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mergeable = pr.get("mergeable").and_then(Value::as_str).unwrap_or("");
    let merge_state = pr
        .get("mergeStateStatus")
        .and_then(Value::as_str)
        .unwrap_or("");
    let conflict = mergeable == "CONFLICTING" || merge_state == "DIRTY";
    let unknown = mergeable == "UNKNOWN" || merge_state == "UNKNOWN";
    let mut running = matches!(
        rollup.get("state").and_then(Value::as_str),
        Some("PENDING" | "EXPECTED")
    );
    let mut failures: Vec<Value> = Vec::new();
    for context in contexts {
        let kind = context
            .get("__typename")
            .and_then(Value::as_str)
            .unwrap_or("");
        if kind == "CheckRun" {
            if let Some(status) = context.get("status").and_then(Value::as_str) {
                if matches!(
                    status,
                    "QUEUED" | "IN_PROGRESS" | "WAITING" | "REQUESTED" | "PENDING"
                ) {
                    running = true;
                }
            }
            if let Some(conclusion) = context.get("conclusion").and_then(Value::as_str) {
                if matches!(conclusion, "FAILURE" | "TIMED_OUT") {
                    failures.push(json!({
                        "name": context.get("name").and_then(Value::as_str).unwrap_or(""),
                        "conclusion": conclusion,
                        "detailsUrl": context.get("detailsUrl").and_then(Value::as_str).unwrap_or(""),
                    }));
                }
            }
        } else if kind == "StatusContext" {
            if let Some(state) = context.get("state").and_then(Value::as_str) {
                if matches!(state, "PENDING" | "EXPECTED") {
                    running = true;
                }
                if matches!(state, "ERROR" | "FAILURE") {
                    failures.push(json!({
                        "name": context.get("context").and_then(Value::as_str).unwrap_or(""),
                        "conclusion": state,
                        "detailsUrl": context.get("targetUrl").and_then(Value::as_str).unwrap_or(""),
                    }));
                }
            }
        }
    }
    let mut stalled = false;
    if conflict && running {
        if let Some(committed) = commit.get("committedDate").and_then(Value::as_str) {
            if let Some(stamp) = parse_rfc3339_epoch(committed) {
                stalled = now_epoch_secs() - stamp > 30 * 60;
            }
        }
    }
    if stalled {
        running = false;
    }
    let ci_failing = !failures.is_empty();
    let reason = if conflict && ci_failing {
        "both"
    } else if conflict {
        "merge_conflict"
    } else {
        "ci_failure"
    };
    let failures = failures.into_iter().take(20).collect::<Vec<_>>();
    json!({
        "ci_running": running,
        "ci_failing": ci_failing,
        "conflict": conflict,
        "unknown": unknown,
        "reason": reason,
        "failures": failures,
    })
}

fn dispatch_scan(args: &[String]) -> Result<(), String> {
    let repo_in = args
        .first()
        .map(|value| value.trim().to_string())
        .unwrap_or_default();
    let ready = args
        .get(1)
        .map(|value| value.trim().to_string())
        .unwrap_or_default();
    let running = args
        .get(2)
        .map(|value| value.trim().to_string())
        .unwrap_or_default();
    let failed = args
        .get(3)
        .map(|value| value.trim().to_string())
        .unwrap_or_default();
    if ready.is_empty() {
        return Err(
            "input 'ready_label' is empty; pass the label that marks issues as ready, for example -I ready_label=fabro-ready"
                .to_string(),
        );
    }
    if running.is_empty() {
        return Err(
            "input 'running_label' is empty; pass the label that marks dispatched items, for example -I running_label=fabro-running"
                .to_string(),
        );
    }
    let (owner, repo) = if !repo_in.is_empty() {
        let re =
            Regex::new(r"^([^/\s]+)/([^/\s]+?)(?:\.git)?$").map_err(|error| error.to_string())?;
        let captures = re
            .captures(&repo_in)
            .ok_or_else(|| format!("input 'repo' must be owner/name; got {repo_in:?}"))?;
        (captures[1].to_string(), captures[2].to_string())
    } else {
        scan_origin_repo()?
    };
    let slug = format!("{owner}/{repo}");
    let info = scan_github("GET", &format!("/repos/{slug}"))?;
    let default_branch = info
        .get("default_branch")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or("main")
        .to_string();

    let mut issues: Vec<Value> = Vec::new();
    let mut page = 1;
    while page <= MAX_PAGES {
        let query = urlencode_pairs(&[
            ("state", "open"),
            ("labels", ready.as_str()),
            ("per_page", "100"),
            ("page", page.to_string().as_str()),
        ]);
        let batch = scan_github("GET", &format!("/repos/{slug}/issues?{query}"))?;
        let batch = batch.as_array().cloned().unwrap_or_default();
        for issue in &batch {
            let is_pr = issue
                .get("pull_request")
                .map(|value| !value.is_null() && value != &Value::Bool(false))
                .unwrap_or(false);
            if !is_pr {
                issues.push(issue.clone());
            }
        }
        if batch.len() < PAGE_SIZE as usize {
            break;
        }
        page += 1;
    }
    issues.sort_by_key(|issue| issue.get("number").and_then(Value::as_i64).unwrap_or(0));

    let runs = fabro_runs_scan()?;
    let mut active: BTreeMap<i64, Value> = BTreeMap::new();
    for run in &runs {
        if run.pointer("/workflow/slug").and_then(Value::as_str) != Some("dependabot") {
            continue;
        }
        if run
            .pointer("/repository/name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase()
            != slug.to_lowercase()
        {
            continue;
        }
        if let Some(number) = run_pr_number(run) {
            active.insert(number, run.get("id").cloned().unwrap_or(Value::Null));
        }
    }

    let mut pull_requests: Vec<Value> = Vec::new();
    let mut skipper: BTreeMap<String, i64> = BTreeMap::new();
    for key in [
        "running",
        "failed",
        "ci_running",
        "passing",
        "stale_running",
        "unknown",
    ] {
        skipper.insert(key.to_string(), 0);
    }
    let mut page = 1;
    while page <= MAX_PAGES {
        let query = urlencode_pairs(&[
            ("state", "open"),
            ("base", default_branch.as_str()),
            ("per_page", "100"),
            ("page", page.to_string().as_str()),
            ("sort", "created"),
            ("direction", "asc"),
        ]);
        let batch = scan_github("GET", &format!("/repos/{slug}/pulls?{query}"))?;
        let batch = batch.as_array().cloned().unwrap_or_default();
        for pr in &batch {
            if pr.pointer("/user/login").and_then(Value::as_str) != Some("dependabot[bot]") {
                continue;
            }
            if pr.get("draft").and_then(Value::as_bool).unwrap_or(false) {
                continue;
            }
            let head = pr.get("head").cloned().unwrap_or_else(|| json!({}));
            if head
                .pointer("/repo/full_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                != slug
            {
                continue;
            }
            let number = pr.get("number").and_then(Value::as_i64).unwrap_or(0);
            let mut labels: Vec<String> = pr
                .get("labels")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|label| label.get("name").and_then(Value::as_str))
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if !failed.is_empty() && labels.iter().any(|label| label == &failed) {
                *skipper.entry("failed".to_string()).or_default() += 1;
                continue;
            }
            if labels.iter().any(|label| label == &running) && !active.contains_key(&number) {
                let label_path = format!(
                    "/repos/{slug}/issues/{number}/labels/{}",
                    urlencode_component(&running)
                );
                let status = scan_github_delete(&label_path)?;
                if matches!(status, 200 | 204 | 404) {
                    labels.retain(|label| label != &running);
                    *skipper.entry("stale_running".to_string()).or_default() += 1;
                    eprintln!("dispatch scan: removed stale {running} from {slug}#{number}");
                }
            }
            if labels.iter().any(|label| label == &running) {
                *skipper.entry("running".to_string()).or_default() += 1;
                continue;
            }
            if active.contains_key(&number) {
                *skipper.entry("running".to_string()).or_default() += 1;
                continue;
            }
            let detail = pull_request_detail(&slug, number)?;
            let Some(detail) = detail else {
                *skipper.entry("unknown".to_string()).or_default() += 1;
                continue;
            };
            let state = analyze_pull_request(&detail);
            if state
                .get("unknown")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                *skipper.entry("unknown".to_string()).or_default() += 1;
                continue;
            }
            if state
                .get("ci_running")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                *skipper.entry("ci_running".to_string()).or_default() += 1;
                continue;
            }
            let ci_failing = state
                .get("ci_failing")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let conflict = state
                .get("conflict")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !ci_failing && !conflict {
                *skipper.entry("passing".to_string()).or_default() += 1;
                continue;
            }
            let failures = state
                .get("failures")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            pull_requests.push(json!({
                "number": number,
                "title": pr.get("title").and_then(Value::as_str).unwrap_or("").trim(),
                "url": pr.get("html_url").and_then(Value::as_str).unwrap_or(""),
                "head_ref": head.get("ref").and_then(Value::as_str).unwrap_or(""),
                "labels": labels,
                "reason": state.get("reason").and_then(Value::as_str).unwrap_or(""),
                "ci_failures": compact_failures(&failures),
            }));
        }
        if batch.len() < PAGE_SIZE as usize {
            break;
        }
        page += 1;
    }
    pull_requests.sort_by_key(|pr| pr.get("number").and_then(Value::as_i64).unwrap_or(0));

    let issue_entries: Vec<Value> = issues
        .iter()
        .map(|issue| {
            json!({
                "number": issue.get("number").cloned().unwrap_or(Value::Null),
                "title": issue.get("title").and_then(Value::as_str).unwrap_or("").trim(),
                "url": issue.get("html_url").and_then(Value::as_str).unwrap_or(""),
                "labels": issue
                    .get("labels")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|label| label.get("name").and_then(Value::as_str))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default(),
            })
        })
        .collect();
    let mut queue = json!({
        "repo": slug,
        "ready_label": ready,
        "running_label": running,
        "failed_label": failed,
        "default_branch": default_branch,
        "issues": issue_entries,
        "pull_requests": pull_requests,
    });
    let security = scan_security(&slug, &runs)?;
    queue["findings"] = security
        .get("findings")
        .cloned()
        .unwrap_or_else(|| json!([]));
    queue["remediation"] = security
        .get("remediation")
        .cloned()
        .unwrap_or_else(|| json!({}));
    write_json(QUEUE_PATH, &queue)?;

    let remediation = queue
        .get("remediation")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let selected = remediation.get("selected").cloned().unwrap_or(Value::Null);
    let selected_truthy = value_truthy(Some(&selected));
    let selected_source = if selected_truthy {
        selected
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    } else {
        String::new()
    };
    let selected_number = if selected_truthy {
        selected.get("number").map(value_text).unwrap_or_default()
    } else {
        String::new()
    };
    let selected_label = if selected_truthy {
        format!("{selected_source}:{selected_number}")
    } else {
        "none".to_string()
    };
    let active_security_run = remediation
        .get("active_run")
        .map(|value| {
            if value_truthy(Some(value)) {
                value_text(value)
            } else {
                String::new()
            }
        })
        .unwrap_or_default();
    let issues_count = queue
        .get("issues")
        .and_then(Value::as_array)
        .map(|items| items.len())
        .unwrap_or(0);
    let pull_request_count = queue
        .get("pull_requests")
        .and_then(Value::as_array)
        .map(|items| items.len())
        .unwrap_or(0);
    let findings_count = queue
        .get("findings")
        .and_then(Value::as_array)
        .map(|items| items.len())
        .unwrap_or(0);
    let has_queue = issues_count > 0 || pull_request_count > 0 || findings_count > 0;
    let skipped_text = format!(
        "{{{}}}",
        skipper
            .iter()
            .map(|(key, value)| format!("{key:?}: {value}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    eprintln!(
        "dispatch scan: repo={} issues={issues_count} dependabot_prs={pull_request_count} active_runs={} findings={findings_count} selected={selected_label} skipped={skipped_text}",
        queue.get("repo").map(value_text).unwrap_or_default(),
        active.len()
    );
    print_context(context_updates(json!({
        "has_queue": if has_queue { "true" } else { "false" },
        "has_issues": if issues_count > 0 { "true" } else { "false" },
        "has_pull_requests": if pull_request_count > 0 { "true" } else { "false" },
        "issue_count": issues_count.to_string(),
        "pull_request_count": pull_request_count.to_string(),
        "active_dependabot_runs": active.len().to_string(),
        "finding_count": findings_count.to_string(),
        "finding_source": selected_source,
        "finding_number": selected_number,
        "active_security_remediation_run": active_security_run,
    })));
    Ok(())
}

fn dispatch_match(args: &[String]) -> Result<(), String> {
    let kiro_spec_version = args.first().cloned().unwrap_or_default();
    let oneshot_version = args.get(1).cloned().unwrap_or_default();
    let dependabot_version = args.get(2).cloned().unwrap_or_default();
    let remediation_version = args.get(3).cloned().unwrap_or_default();
    let queue = read_json(QUEUE_PATH)?;
    let repo = queue
        .get("repo")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut entries: Vec<Value> = Vec::new();
    let mut ambiguous: Vec<Value> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    let issues = queue
        .get("issues")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for issue in issues {
        let labels: Vec<String> = issue
            .get("labels")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let mut matched: Vec<(&str, &str, &str, &str, &str)> = Vec::new();
        if labels.iter().any(|label| label == "type/kiro-spec") {
            matched.push((
                "type/kiro-spec",
                "kiro-spec",
                kiro_spec_version.as_str(),
                "dispatcher",
                "issue",
            ));
        }
        if labels.iter().any(|label| label == "type/oneshot") {
            matched.push((
                "type/oneshot",
                "oneshot",
                oneshot_version.as_str(),
                "child",
                "issue",
            ));
        }
        let number = issue.get("number").cloned().unwrap_or(Value::Null);
        if matched.len() == 1 {
            let (_, workflow, version, label_swap, input_key) = matched[0];
            entries.push(json!({
                "kind": "issue",
                "number": number,
                "title": issue.get("title").and_then(Value::as_str).unwrap_or(""),
                "url": issue.get("url").and_then(Value::as_str).unwrap_or(""),
                "workflow": workflow,
                "workflow_version_id": version,
                "input_key": input_key,
                "label_swap": label_swap,
            }));
        } else if matched.len() > 1 {
            let mut matched_labels: Vec<String> = matched
                .iter()
                .map(|(label, ..)| label.to_string())
                .collect();
            matched_labels.sort();
            ambiguous.push(json!({"number": number, "labels": matched_labels}));
        } else {
            let mut sorted = labels.clone();
            sorted.sort();
            skipped.push(json!({"number": number, "labels": sorted}));
        }
    }
    let pull_requests = queue
        .get("pull_requests")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for pr in &pull_requests {
        entries.push(json!({
            "kind": "pr",
            "number": pr.get("number").cloned().unwrap_or(Value::Null),
            "title": pr.get("title").and_then(Value::as_str).unwrap_or(""),
            "url": pr.get("url").and_then(Value::as_str).unwrap_or(""),
            "workflow": "dependabot",
            "workflow_version_id": dependabot_version,
            "input_key": "pr",
            "label_swap": "dispatcher",
            "ci_failures": pr.get("ci_failures").cloned().unwrap_or_else(|| json!("")),
            "reason": pr.get("reason").cloned().unwrap_or_else(|| json!("")),
        }));
    }
    let remediation = queue
        .get("remediation")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let selected = remediation.get("selected").cloned().unwrap_or(Value::Null);
    if value_truthy(Some(&selected)) && !value_truthy(remediation.get("active_run")) {
        let source = selected.get("source").map(value_text).unwrap_or_default();
        let number = selected.get("number").map(value_text).unwrap_or_default();
        entries.push(json!({
            "kind": "finding",
            "number": format!("{source}:{number}"),
            "alert_source": selected.get("source").cloned().unwrap_or(Value::Null),
            "alert_number": selected.get("number").cloned().unwrap_or(Value::Null),
            "title": selected.get("title").and_then(Value::as_str).unwrap_or(""),
            "url": selected.get("url").and_then(Value::as_str).unwrap_or(""),
            "workflow": "security-remediation",
            "workflow_version_id": remediation_version,
            "input_key": "finding",
            "label_swap": "none",
        }));
    }
    let plan = json!({
        "repo": queue.get("repo").cloned().unwrap_or(Value::Null),
        "default_branch": queue.get("default_branch").cloned().unwrap_or(Value::Null),
        "entries": entries.clone(),
        "ambiguous": ambiguous.clone(),
        "skipped": skipped.clone(),
    });
    write_json(PLAN_PATH, &plan)?;
    for entry in &skipped {
        let labels = entry
            .get("labels")
            .and_then(Value::as_array)
            .map(|items| items.iter().map(value_text).collect::<Vec<_>>())
            .unwrap_or_default();
        eprintln!(
            "dispatch match: skipping {repo}#{} (labels {})",
            entry.get("number").map(value_text).unwrap_or_default(),
            py_list(&labels)
        );
    }
    if !ambiguous.is_empty() {
        let details = ambiguous
            .iter()
            .map(|entry| {
                let labels = entry
                    .get("labels")
                    .and_then(Value::as_array)
                    .map(|items| items.iter().map(value_text).collect::<Vec<_>>())
                    .unwrap_or_default()
                    .join("+");
                format!(
                    "#{} ({labels})",
                    entry.get("number").map(value_text).unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "dispatch match: ambiguous type labels on {repo}; refusing to dispatch the batch: {details}"
        ));
    }
    let entry_count = entries.len();
    let pr_count = pull_requests.len();
    let finding_count = entries
        .iter()
        .filter(|entry| entry.get("kind").and_then(Value::as_str) == Some("finding"))
        .count();
    eprintln!(
        "dispatch match: repo={repo} matched={entry_count} (issues={} prs={pr_count} findings={finding_count}) skipped={}",
        entry_count - pr_count - finding_count,
        skipped.len()
    );
    print_context(context_updates(json!({
        "has_plan": if entry_count > 0 { "true" } else { "false" },
        "matched_count": entry_count.to_string(),
        "skipped_count": skipped.len().to_string(),
    })));
    Ok(())
}

fn dispatch_disable_remediation() -> Result<(), String> {
    let mut plan = read_json(PLAN_PATH)?;
    let entries = plan
        .get("entries")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut kept: Vec<Value> = Vec::new();
    let mut blocked: Vec<Value> = Vec::new();
    for entry in entries {
        let kind = entry.get("kind").and_then(Value::as_str).unwrap_or("");
        let workflow = entry.get("workflow").and_then(Value::as_str).unwrap_or("");
        if kind == "finding" || workflow == "security-remediation" {
            blocked.push(json!({
                "finding": value_text(entry.get("number").unwrap_or(&Value::Null)),
                "reason": "security_remediation_disabled",
            }));
        } else {
            kept.push(entry);
        }
    }
    let has_plan = !kept.is_empty();
    if let Some(obj) = plan.as_object_mut() {
        obj.insert("entries".to_string(), Value::Array(kept));
        let skipped = obj
            .entry("skipped".to_string())
            .or_insert_with(|| json!([]));
        if let Some(items) = skipped.as_array_mut() {
            items.extend(blocked);
        }
    }
    write_json(PLAN_PATH, &plan)?;
    print_context(context_updates(json!({
        "has_plan": if has_plan { "true" } else { "false" },
    })));
    Ok(())
}

fn dispatch_normalize() -> Result<(), String> {
    let queue = read_json(QUEUE_PATH)?;
    let mut plan = read_json(PLAN_PATH)?;
    let stack_issues: BTreeSet<i64> = queue
        .get("kiro_spec_issues")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("issue").and_then(Value::as_i64))
                .collect()
        })
        .unwrap_or_default();
    if let Some(entries) = plan.get_mut("entries").and_then(Value::as_array_mut) {
        for entry in entries {
            let kind = entry.get("kind").and_then(Value::as_str).unwrap_or("");
            let number = entry.get("number").and_then(Value::as_i64);
            if kind == "issue"
                && number
                    .map(|value| stack_issues.contains(&value))
                    .unwrap_or(false)
            {
                if let Some(obj) = entry.as_object_mut() {
                    obj.insert("label_swap".to_string(), json!("none"));
                    obj.insert("source".to_string(), json!("open_kiro_spec_stack"));
                }
            }
        }
    }
    write_json(PLAN_PATH, &plan)?;
    let has_plan = plan
        .get("entries")
        .and_then(Value::as_array)
        .map(|entries| !entries.is_empty())
        .unwrap_or(false);
    print_context(context_updates(json!({
        "has_plan": if has_plan { "true" } else { "false" },
    })));
    Ok(())
}

fn dispatch_api(
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<(u16, Option<Value>), String> {
    let headers = vec![
        ("Accept", "application/json".to_string()),
        ("Content-Type", "application/json".to_string()),
        ("User-Agent", USER_AGENT.to_string()),
    ];
    let response = http_send_with_timeout(
        method,
        &format!("{}{path}", api_base()),
        &headers,
        body,
        120,
    )
    .map_err(|error| error.to_string())?;
    if response.status >= 400 {
        return Err(format!(
            "HTTP {} from {method} {path}: {}",
            response.status,
            truncate_chars(&response.raw, 500)
        ));
    }
    Ok((response.status, response.json))
}

fn dispatch_gh(
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<(u16, Option<Value>), String> {
    let token = std::env::var("GITHUB_TOKEN").unwrap_or_default();
    if token.is_empty() {
        return Err("GITHUB_TOKEN is not set".to_string());
    }
    let headers = vec![
        ("Authorization", format!("Bearer {token}")),
        ("Accept", "application/vnd.github+json".to_string()),
        ("X-GitHub-Api-Version", "2026-03-10".to_string()),
        ("User-Agent", USER_AGENT.to_string()),
    ];
    let response = http_send(method, &format!("{}{path}", github_base()), &headers, body)
        .map_err(|error| error.to_string())?;
    if response.status >= 400 {
        return Err(format!(
            "GitHub API HTTP {} from {method} {path}: {}",
            response.status,
            truncate_chars(&response.raw, 500)
        ));
    }
    Ok((response.status, response.json))
}

fn active_runs(repo: &str) -> Result<BTreeMap<String, Option<Value>>, String> {
    let query = urlencode_pairs(&[
        ("page[limit]", "100"),
        ("status", "pending"),
        ("status", "runnable"),
        ("status", "initializing"),
        ("status", "running"),
        ("status", "blocked"),
    ]);
    let (_, body) = dispatch_api("GET", &format!("/runs?{query}"), None)?;
    let mut active: BTreeMap<String, Option<Value>> = BTreeMap::new();
    active.insert("dependabot".to_string(), None);
    active.insert("security-remediation".to_string(), None);
    let data = body
        .and_then(|value| value.get("data").and_then(Value::as_array).cloned())
        .unwrap_or_default();
    for run in data {
        let slug = run
            .pointer("/workflow/slug")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !active.contains_key(&slug) {
            continue;
        }
        if run
            .pointer("/repository/name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase()
            != repo.to_lowercase()
        {
            continue;
        }
        if active
            .get(&slug)
            .map(|value| value.is_none())
            .unwrap_or(false)
        {
            active.insert(slug, run.get("id").cloned());
        }
    }
    Ok(active)
}

fn push_skipped(result: &mut Value, item: Value) {
    if let Some(items) = result.get_mut("skipped").and_then(Value::as_array_mut) {
        items.push(item);
    }
}

fn push_failed(result: &mut Value, kind: &str, number: &str, error: &str) {
    if let Some(items) = result.get_mut("failed").and_then(Value::as_array_mut) {
        let mut map = Map::new();
        map.insert(kind.to_string(), json!(number));
        map.insert("error".to_string(), json!(truncate_chars(error, 500)));
        items.push(Value::Object(map));
    }
}

fn dispatch_dispatch(args: &[String]) -> Result<(), String> {
    let ready = args
        .first()
        .map(|value| value.trim().to_string())
        .unwrap_or_default();
    let running = args
        .get(1)
        .map(|value| value.trim().to_string())
        .unwrap_or_default();
    let plan = read_json(PLAN_PATH)?;
    let repo = plan.get("repo").map(value_text).unwrap_or_default();
    let branch = plan
        .get("default_branch")
        .map(value_text)
        .unwrap_or_default();
    let mut result = json!({
        "repo": repo,
        "dispatched": [],
        "failed": [],
        "skipped": plan.get("skipped").cloned().unwrap_or_else(|| json!([])),
        "selected_finding": "",
        "active_security_remediation_run": "",
    });
    let active = active_runs(&repo)?;
    let dependabot_run = active.get("dependabot").cloned().flatten();
    let security_run = active.get("security-remediation").cloned().flatten();
    let dependabot_truthy = value_truthy(dependabot_run.as_ref());
    let security_truthy = value_truthy(security_run.as_ref());
    if dependabot_truthy {
        let run_text = dependabot_run.as_ref().map(value_text).unwrap_or_default();
        result["active_dependabot_run"] = dependabot_run.clone().unwrap_or(Value::Null);
        eprintln!("dispatch: skipping dependabot PRs for {repo}; active run {run_text}");
    }
    if security_truthy {
        let run_text = security_run.as_ref().map(value_text).unwrap_or_default();
        result["active_security_remediation_run"] = security_run.clone().unwrap_or(Value::Null);
        eprintln!("dispatch: skipping security remediation for {repo}; active run {run_text}");
    }
    let mut dependabot_dispatched = false;
    let mut security_remediation_dispatched = false;
    write_json(RESULT_PATH, &result)?;
    let entries = plan
        .get("entries")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for entry in entries {
        let number = entry.get("number").map(value_text).unwrap_or_default();
        let kind = entry
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("issue")
            .to_string();
        let input_key = entry
            .get("input_key")
            .and_then(Value::as_str)
            .unwrap_or("issue")
            .to_string();
        if kind == "pr" {
            if dependabot_truthy {
                push_skipped(
                    &mut result,
                    json!({"pr": number, "reason": "active_dependabot_run"}),
                );
                write_json(RESULT_PATH, &result)?;
                continue;
            }
            if dependabot_dispatched {
                push_skipped(&mut result, json!({"pr": number, "reason": "serialized"}));
                write_json(RESULT_PATH, &result)?;
                continue;
            }
        } else if kind == "finding" {
            if result
                .get("selected_finding")
                .and_then(Value::as_str)
                .unwrap_or("")
                .is_empty()
            {
                result["selected_finding"] = json!(number);
            }
            if security_truthy {
                push_skipped(
                    &mut result,
                    json!({"finding": number, "reason": "active_security_remediation_run"}),
                );
                write_json(RESULT_PATH, &result)?;
                continue;
            }
            if security_remediation_dispatched {
                push_skipped(
                    &mut result,
                    json!({"finding": number, "reason": "serialized"}),
                );
                write_json(RESULT_PATH, &result)?;
                continue;
            }
            security_remediation_dispatched = true;
        }
        let mut inputs = Map::new();
        inputs.insert(input_key, json!(number));
        let mut labels = Map::new();
        labels.insert("source".to_string(), json!("dispatch"));
        labels.insert("repo".to_string(), json!(repo));
        labels.insert(kind.clone(), json!(number));
        if kind == "pr" {
            inputs.insert(
                "ci_failures".to_string(),
                entry
                    .get("ci_failures")
                    .cloned()
                    .unwrap_or_else(|| json!("")),
            );
            inputs.insert(
                "reason".to_string(),
                entry.get("reason").cloned().unwrap_or_else(|| json!("")),
            );
            let reason = entry.get("reason").cloned().unwrap_or(Value::Null);
            if value_truthy(Some(&reason)) {
                labels.insert("reason".to_string(), reason);
            }
        }
        let title;
        if kind == "finding" {
            let source = entry
                .get("alert_source")
                .map(value_text)
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| {
                    number
                        .split_once(':')
                        .map(|(source, _)| source.to_string())
                        .unwrap_or_default()
                });
            let alert_number = match entry.get("alert_number") {
                Some(value) if !value.is_null() => value_text(value),
                _ => number
                    .split_once(':')
                    .map(|(_, number)| number.to_string())
                    .unwrap_or_else(|| number.clone()),
            };
            title = format!("security-remediation for {repo} {source} #{alert_number}");
        } else {
            let workflow = entry.get("workflow").map(value_text).unwrap_or_default();
            title = format!("{workflow} for {repo}#{number}");
        }
        let body = json!({
            "workflow_version_id": entry.get("workflow_version_id").cloned().unwrap_or(Value::Null),
            "title": title,
            "target": {"kind": "git", "repo": repo, "branch": branch},
            "args": {
                "inputs": Value::Object(inputs),
                "labels": Value::Object(labels),
                "auto_approve": true,
            },
        });
        match dispatch_api("POST", "/runs", Some(&body)) {
            Ok((_status, run)) => {
                let run = run.unwrap_or(Value::Null);
                let run_id = run
                    .get("id")
                    .filter(|value| !value.is_null())
                    .or_else(|| run.get("run_id").filter(|value| !value.is_null()))
                    .cloned()
                    .unwrap_or(Value::Null);
                if !value_truthy(Some(&run_id)) {
                    push_failed(
                        &mut result,
                        &kind,
                        &number,
                        &format!("run create returned no run id: {run}"),
                    );
                } else {
                    match dispatch_api(
                        "POST",
                        &format!("/runs/{}/start", value_text(&run_id)),
                        Some(&json!({})),
                    ) {
                        Ok(_) => {
                            let mut item = Map::new();
                            item.insert(kind.clone(), json!(number));
                            item.insert(
                                "workflow".to_string(),
                                entry.get("workflow").cloned().unwrap_or(Value::Null),
                            );
                            item.insert("run_id".to_string(), run_id);
                            if entry.get("label_swap").and_then(Value::as_str) == Some("dispatcher")
                            {
                                let label_result = (|| -> Result<(), String> {
                                    dispatch_gh(
                                        "POST",
                                        &format!("/repos/{repo}/issues/{number}/labels"),
                                        Some(&json!({"labels": [running]})),
                                    )?;
                                    if kind != "pr" {
                                        dispatch_gh(
                                            "DELETE",
                                            &format!(
                                                "/repos/{repo}/issues/{number}/labels/{}",
                                                urlencode_component(&ready)
                                            ),
                                            None,
                                        )?;
                                    }
                                    Ok(())
                                })();
                                if let Err(error) = label_result {
                                    item.insert(
                                        "label_error".to_string(),
                                        json!(truncate_chars(&error, 500)),
                                    );
                                }
                            }
                            if kind == "pr" {
                                dependabot_dispatched = true;
                            }
                            if let Some(dispatched) =
                                result.get_mut("dispatched").and_then(Value::as_array_mut)
                            {
                                dispatched.push(Value::Object(item));
                            }
                        }
                        Err(error) => push_failed(&mut result, &kind, &number, &error),
                    }
                }
            }
            Err(error) => push_failed(&mut result, &kind, &number, &error),
        }
        write_json(RESULT_PATH, &result)?;
    }
    let dispatched_count = result
        .get("dispatched")
        .and_then(Value::as_array)
        .map(|items| items.len())
        .unwrap_or(0);
    let failed_count = result
        .get("failed")
        .and_then(Value::as_array)
        .map(|items| items.len())
        .unwrap_or(0);
    let skipped_count = result
        .get("skipped")
        .and_then(Value::as_array)
        .map(|items| items.len())
        .unwrap_or(0);
    eprintln!(
        "dispatch: repo={repo} dispatched={dispatched_count} failed={failed_count} skipped={skipped_count}"
    );
    let failures = result
        .get("failed")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for failure in &failures {
        let number = ["issue", "pr", "finding"]
            .iter()
            .find_map(|key| failure.get(*key))
            .map(value_text)
            .unwrap_or_default();
        eprintln!(
            "dispatch: failed {repo}#{number}: {}",
            failure.get("error").map(value_text).unwrap_or_default()
        );
    }
    if !failures.is_empty() {
        let details = failures
            .iter()
            .map(|failure| {
                for key in ["issue", "pr", "finding"] {
                    if let Some(value) = failure.get(key) {
                        return format!(
                            "{key}#{}: {}",
                            value_text(value),
                            failure.get("error").map(value_text).unwrap_or_default()
                        );
                    }
                }
                String::new()
            })
            .filter(|detail| !detail.is_empty())
            .collect::<Vec<_>>()
            .join("; ");
        let message = format!("failed {} queue item(s): {details}", failures.len());
        eprintln!("dispatch: {message}");
        record_failure("dispatch (dispatch child runs)", &message);
        print_context(context_updates(json!({
            "dispatch_result": "failed",
            "dispatched_count": dispatched_count.to_string(),
            "failed_count": failed_count.to_string(),
        })));
        return Err(String::new());
    }
    print_context(context_updates(json!({
        "dispatch_result": "success",
        "dispatched_count": dispatched_count.to_string(),
        "failed_count": "0",
    })));
    Ok(())
}

fn previous_successful_runs(repo: &str) -> Result<Vec<Value>, String> {
    let mut run_ids: Vec<Value> = Vec::new();
    let mut offset = 0i64;
    for _ in 0..PRUNE_MAX_PAGES {
        let path = format!("/runs?status=succeeded&page%5Blimit%5D=100&page%5Boffset%5D={offset}");
        let (_, body) = dispatch_api("GET", &path, None)?;
        let body = body.unwrap_or_else(|| json!({}));
        let page = body
            .get("data")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for run in &page {
            if run.pointer("/workflow/slug").and_then(Value::as_str) != Some("dispatch") {
                continue;
            }
            if run
                .pointer("/repository/name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase()
                != repo.to_lowercase()
            {
                continue;
            }
            if run
                .pointer("/lifecycle/archived")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                continue;
            }
            if let Some(id) = run.get("id") {
                run_ids.push(id.clone());
            }
        }
        let has_more = body
            .pointer("/meta/has_more")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if page.is_empty() || !has_more {
            return Ok(run_ids);
        }
        offset += page.len() as i64;
    }
    Err(format!(
        "dispatch prune: gave up listing runs after {PRUNE_MAX_PAGES} pages; raise MAX_PAGES or prune the backlog manually"
    ))
}

fn dispatch_prune() -> Result<(), String> {
    let queue = read_json(QUEUE_PATH)?;
    let repo = queue.get("repo").map(value_text).unwrap_or_default();
    let previous = previous_successful_runs(&repo)?;
    let previous_count = previous.len();
    let mut archived: Vec<Value> = Vec::new();
    let mut failed: Vec<Value> = Vec::new();
    for run_id in &previous {
        let path = format!("/runs/{}/archive", value_text(run_id));
        match dispatch_api("POST", &path, None) {
            Ok(_) => archived.push(run_id.clone()),
            Err(error) => failed.push(json!({
                "run_id": run_id,
                "error": truncate_chars(&error, 300),
            })),
        }
    }
    write_json(
        ARCHIVE_PATH,
        &json!({"repo": repo, "archived": archived, "failed": failed}),
    )?;
    for failure in &failed {
        eprintln!(
            "dispatch prune: failed to archive {}: {}",
            failure.get("run_id").map(value_text).unwrap_or_default(),
            failure.get("error").map(value_text).unwrap_or_default()
        );
    }
    eprintln!(
        "dispatch prune: repo={repo} previous={previous_count} archived={} failed={}",
        archived.len(),
        failed.len()
    );
    if !failed.is_empty() {
        let detail = failed
            .iter()
            .map(|failure| {
                format!(
                    "{}: {}",
                    failure.get("run_id").map(value_text).unwrap_or_default(),
                    failure.get("error").map(value_text).unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        let message = format!("failed to archive {} run(s): {detail}", failed.len());
        record_failure(
            "prune (archive previous successful dispatch runs)",
            &message,
        );
        print_context(context_updates(json!({
            "archive_result": "failed",
            "archived_count": archived.len().to_string(),
            "archive_failed_count": failed.len().to_string(),
        })));
        return Err(String::new());
    }
    print_context(context_updates(json!({
        "archive_result": "success",
        "archived_count": archived.len().to_string(),
    })));
    Ok(())
}

pub fn run(args: &[String]) -> Result<(), String> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err(
            "usage: fabro-workflows <dispatch-scan|dispatch-match|dispatch-disable-remediation|dispatch-normalize|dispatch-dispatch|dispatch-prune> [args]"
                .to_string(),
        );
    };
    let rest = &args[1..];
    match command {
        "dispatch-scan" => run_stage(
            "scan (scan ready issues and dependabot pull requests)",
            || dispatch_scan(rest),
        ),
        "dispatch-match" => run_stage("match (match dispatch rules)", || dispatch_match(rest)),
        "dispatch-disable-remediation" => run_stage(
            "disable_remediation (disable security remediation dispatch)",
            dispatch_disable_remediation,
        ),
        "dispatch-normalize" => run_stage(
            "normalize (mark stack reruns as label-neutral)",
            dispatch_normalize,
        ),
        "dispatch-dispatch" => {
            run_stage("dispatch (dispatch child runs)", || dispatch_dispatch(rest))
        }
        "dispatch-prune" => run_stage(
            "prune (archive previous successful dispatch runs)",
            dispatch_prune,
        ),
        other => Err(format!("unknown command '{other}'")),
    }
}
