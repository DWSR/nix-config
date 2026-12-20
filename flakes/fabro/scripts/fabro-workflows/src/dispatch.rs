use crate::common::{collapse_ws, http_send, print_context, urlencode_pairs};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

pub(crate) const QUEUE_PATH: &str = ".git/dispatch-queue.json";
pub(crate) const STAGE_PATH: &str = ".git/dispatch-failed-stage";
pub(crate) const FAILURE_PATH: &str = ".git/dispatch-failure.json";
const ARTIFACTS: &str = ".git/dispatch-queue.json, .git/dispatch-plan.json, .git/dispatch-result.json, .git/dispatch-archive.json";
pub(crate) const USER_AGENT: &str = "fabro-dispatch-workflow";
pub(crate) const PAGE_SIZE: i64 = 100;
const MAX_PAGES: i64 = 10;
const STACK_BRANCH: &str =
    r"^stack/([a-z0-9][a-z0-9-]*)/([1-4])-(brief|requirements|design|tasks)$";

fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

pub(crate) fn api_base() -> String {
    std::env::var("DISPATCH_API_BASE")
        .unwrap_or_else(|_| "http://host.docker.internal:32276/api/v1".to_string())
        .trim_end_matches('/')
        .to_string()
}

pub(crate) fn github_base() -> String {
    std::env::var("DISPATCH_GITHUB_API_BASE")
        .unwrap_or_else(|_| "https://api.github.com".to_string())
        .trim_end_matches('/')
        .to_string()
}

fn github_headers(token: Option<&str>) -> Vec<(&'static str, String)> {
    let mut headers = vec![
        ("Accept", "application/vnd.github+json".to_string()),
        ("User-Agent", USER_AGENT.to_string()),
    ];
    if let Some(token) = token {
        headers.push(("Authorization", format!("Bearer {token}")));
        headers.push(("X-GitHub-Api-Version", "2026-03-10".to_string()));
    }
    headers
}

fn request_json(
    base: &str,
    method: &str,
    path: &str,
    token: Option<&str>,
) -> Result<Value, String> {
    let response = http_send(
        method,
        &format!("{base}{path}"),
        &github_headers(token),
        None,
    )
    .map_err(|error| format!("dispatch stack scan: {method} {path} failed: {error}"))?;
    if response.status >= 400 {
        let raw: String = response.raw.chars().take(1000).collect();
        return Err(format!(
            "dispatch stack scan: {method} {path} failed: HTTP {}\n{raw}",
            response.status
        ));
    }
    Ok(response.json.unwrap_or(Value::Null))
}

fn graphql_stack(token: &str, query: &str, variables: Value) -> Result<Value, String> {
    let body = json!({"query": query, "variables": variables});
    let mut headers = github_headers(Some(token));
    headers.retain(|(key, _)| *key != "Accept");
    headers.push(("Accept", "application/vnd.github+json".to_string()));
    headers.push(("Content-Type", "application/json".to_string()));
    let response = http_send(
        "POST",
        &format!("{}/graphql", github_base()),
        &headers,
        Some(&body),
    )
    .map_err(|error| format!("dispatch stack scan: GraphQL failed: {error}"))?;
    if response.status >= 400 {
        let raw: String = response.raw.chars().take(1000).collect();
        return Err(format!(
            "dispatch stack scan: GraphQL failed: HTTP {}\n{raw}",
            response.status
        ));
    }
    let result = response.json.unwrap_or_else(|| json!({}));
    if let Some(errors) = result.get("errors") {
        let errors = errors.to_string();
        return Err(format!(
            "dispatch stack scan: GraphQL errors: {}",
            errors.chars().take(1000).collect::<String>()
        ));
    }
    Ok(result.get("data").cloned().unwrap_or_else(|| json!({})))
}

fn unresolved_threads(token: &str, owner: &str, repo: &str, number: i64) -> Result<bool, String> {
    let query = r#"
    query($owner:String!,$repo:String!,$number:Int!,$cursor:String){
      repository(owner:$owner,name:$repo){pullRequest(number:$number){
        reviewThreads(first:100,after:$cursor){
          nodes{isResolved comments(first:100){nodes{body}}}
          pageInfo{hasNextPage endCursor}
        }
      }}
    }
    "#;
    let mut cursor = Value::Null;
    loop {
        let data = graphql_stack(
            token,
            query,
            json!({"owner": owner, "repo": repo, "number": number, "cursor": cursor}),
        )?;
        let page = data
            .pointer("/repository/pullRequest/reviewThreads")
            .cloned()
            .unwrap_or_else(|| json!({}));
        for thread in page
            .get("nodes")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
        {
            if thread
                .get("isResolved")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                continue;
            }
            let has_body = thread
                .pointer("/comments/nodes")
                .and_then(Value::as_array)
                .map(|comments| {
                    comments.iter().any(|comment| {
                        !comment
                            .get("body")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim()
                            .is_empty()
                    })
                })
                .unwrap_or(false);
            if has_body {
                return Ok(true);
            }
        }
        let info = page.get("pageInfo").cloned().unwrap_or_else(|| json!({}));
        if !info
            .get("hasNextPage")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return Ok(false);
        }
        cursor = info.get("endCursor").cloned().unwrap_or(Value::Null);
    }
}

fn stack_source_issue(pr: &Value, stacked: &BTreeSet<i64>) -> Option<i64> {
    let number = pr.get("number").and_then(Value::as_i64)?;
    if !stacked.contains(&number) {
        return None;
    }
    let head = pr
        .pointer("/head/ref")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !Regex::new(STACK_BRANCH).ok()?.is_match(head) {
        return None;
    }
    let issue_re = Regex::new(r"(?i)\bfor issue\s+#(\d+)\b").ok()?;
    issue_re
        .captures(pr.get("body").and_then(Value::as_str).unwrap_or(""))
        .and_then(|captures| captures[1].parse::<i64>().ok())
}

fn active_kiro_issues(repo: &str) -> Result<BTreeSet<i64>, String> {
    let mut pairs = Vec::new();
    for status in ["pending", "runnable", "initializing", "running", "blocked"] {
        pairs.push(("status", status));
    }
    pairs.push(("page[limit]", "100"));
    let query = urlencode_pairs(&pairs);
    let response = http_send(
        "GET",
        &format!("{}/runs?{query}", api_base()),
        &[("Accept", "application/json".to_string())],
        None,
    )
    .map_err(|error| format!("dispatch stack scan: could not list active Fabro runs: {error}"))?;
    if response.status >= 400 {
        let raw: String = response.raw.chars().take(1000).collect();
        return Err(format!(
            "dispatch stack scan: could not list active Fabro runs: HTTP {}\n{raw}",
            response.status
        ));
    }
    let body = response.json.unwrap_or_else(|| json!({}));
    let mut active = BTreeSet::new();
    for run in body
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
    {
        if run.pointer("/workflow/slug").and_then(Value::as_str) != Some("kiro-spec") {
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
        let labels = run.get("labels").cloned().unwrap_or_else(|| json!({}));
        if labels.is_object() {
            if let Some(value) = labels.get("issue").map(value_text) {
                if let Some(digits) = Regex::new(r"\d+").ok().and_then(|re| re.find(&value)) {
                    if let Ok(number) = digits.as_str().parse::<i64>() {
                        active.insert(number);
                    }
                }
            }
        }
    }
    Ok(active)
}

fn queue_has_items(queue: &Value) -> bool {
    ["issues", "pull_requests", "findings"].iter().any(|key| {
        queue
            .get(*key)
            .and_then(Value::as_array)
            .map(|items| !items.is_empty())
            .unwrap_or(false)
    })
}

fn stack_scan() -> Result<(), String> {
    let token = std::env::var("GITHUB_TOKEN").unwrap_or_default();
    if token.is_empty() {
        return Err("GITHUB_TOKEN is not set; declare [run.integrations.github.permissions] on this workflow".to_string());
    }
    let mut queue = crate::common::read_json(QUEUE_PATH)?;
    let slug = queue
        .get("repo")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let (owner, repo) = slug
        .split_once('/')
        .ok_or_else(|| format!("dispatch stack scan: invalid repo {slug:?}"))?;
    let stacks = request_json(
        &github_base(),
        "GET",
        &format!("/repos/{slug}/stacks?per_page=100"),
        Some(&token),
    )?;
    let mut stacked = BTreeSet::new();
    for stack in stacks.as_array().cloned().unwrap_or_default() {
        for pr in stack
            .get("pull_requests")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
        {
            if let Some(number) = pr.get("number").and_then(Value::as_i64) {
                stacked.insert(number);
            }
        }
    }
    if stacked.is_empty() {
        queue["kiro_spec_issues"] = json!([]);
        crate::common::write_json(QUEUE_PATH, &queue)?;
        print_context(json!({"context_updates": {
            "has_queue": if queue_has_items(&queue) { "true" } else { "false" }
        }}));
        return Ok(());
    }
    let mut candidates: BTreeMap<i64, Vec<Value>> = BTreeMap::new();
    let mut page = 1;
    while page <= 10 {
        let query = urlencode_pairs(&[
            ("state", "open"),
            ("per_page", "100"),
            ("page", &page.to_string()),
        ]);
        let batch = request_json(
            &github_base(),
            "GET",
            &format!("/repos/{slug}/pulls?{query}"),
            Some(&token),
        )?
        .as_array()
        .cloned()
        .unwrap_or_default();
        for pr in &batch {
            let Some(issue_number) = stack_source_issue(pr, &stacked) else {
                if let Some(number) = pr.get("number").and_then(Value::as_i64) {
                    if stacked.contains(&number)
                        && Regex::new(STACK_BRANCH)
                            .map(|re| {
                                re.is_match(
                                    pr.pointer("/head/ref")
                                        .and_then(Value::as_str)
                                        .unwrap_or(""),
                                )
                            })
                            .unwrap_or(false)
                        && !Regex::new(r"(?i)\bfor issue\s+#\d+\b")
                            .map(|re| {
                                re.is_match(pr.get("body").and_then(Value::as_str).unwrap_or(""))
                            })
                            .unwrap_or(false)
                    {
                        eprintln!(
                            "dispatch stack scan: skipping PR #{number}; no source issue reference"
                        );
                    }
                }
                continue;
            };
            candidates.entry(issue_number).or_default().push(pr.clone());
        }
        if batch.len() < PAGE_SIZE as usize {
            break;
        }
        page += 1;
    }
    let active = active_kiro_issues(&slug)?;
    let mut dispatched = Vec::new();
    for (issue_number, prs) in candidates {
        if active.contains(&issue_number) {
            continue;
        }
        let mut feedback_prs = Vec::new();
        for pr in &prs {
            let number = pr.get("number").and_then(Value::as_i64).unwrap_or(0);
            if unresolved_threads(&token, owner, repo, number)? {
                feedback_prs.push(pr.clone());
            }
        }
        if feedback_prs.is_empty() {
            continue;
        }
        let issue = request_json(
            &github_base(),
            "GET",
            &format!("/repos/{slug}/issues/{issue_number}"),
            Some(&token),
        )?;
        if issue.get("state").and_then(Value::as_str) != Some("open")
            || issue.get("pull_request").is_some()
        {
            continue;
        }
        let stack_prs: Vec<Value> = feedback_prs
            .iter()
            .filter_map(|pr| pr.get("number").cloned())
            .collect();
        let mut sorted_prs: Vec<i64> = stack_prs.iter().filter_map(Value::as_i64).collect();
        sorted_prs.sort();
        let issues = queue
            .get_mut("issues")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| "dispatch stack scan: queue has no issues list".to_string())?;
        if let Some(existing) = issues
            .iter_mut()
            .find(|item| item.get("number").and_then(Value::as_i64) == Some(issue_number))
        {
            let labels = existing
                .as_object_mut()
                .expect("issue object")
                .entry("labels")
                .or_insert_with(|| json!([]));
            if let Some(labels) = labels.as_array_mut() {
                if !labels
                    .iter()
                    .any(|label| label.as_str() == Some("type/kiro-spec"))
                {
                    labels.push(json!("type/kiro-spec"));
                }
            }
        } else {
            issues.push(json!({
                "number": issue_number,
                "title": issue.get("title").and_then(Value::as_str).unwrap_or("").trim(),
                "url": issue.get("html_url").and_then(Value::as_str).unwrap_or(""),
                "labels": ["type/kiro-spec"],
                "source": "open_kiro_spec_stack",
                "stack_prs": sorted_prs,
            }));
        }
        let mut prs_sorted: Vec<i64> = feedback_prs
            .iter()
            .filter_map(|pr| pr.get("number").and_then(Value::as_i64))
            .collect();
        prs_sorted.sort();
        dispatched.push(json!({"issue": issue_number, "prs": prs_sorted}));
    }
    queue["kiro_spec_issues"] = Value::Array(dispatched.clone());
    if let Some(issues) = queue.get_mut("issues").and_then(Value::as_array_mut) {
        issues.sort_by_key(|issue| issue.get("number").and_then(Value::as_i64).unwrap_or(0));
    }
    crate::common::write_json(QUEUE_PATH, &queue)?;
    eprintln!(
        "dispatch stack scan: open stacks with unresolved KiroSpec feedback={} active_kiro_spec_runs={}",
        dispatched.len(),
        active.len()
    );
    print_context(json!({"context_updates": {
        "has_queue": if queue_has_items(&queue) { "true" } else { "false" },
        "has_issues": if queue.get("issues").and_then(Value::as_array).map(|v| !v.is_empty()).unwrap_or(false) { "true" } else { "false" },
        "has_pull_requests": if queue.get("pull_requests").and_then(Value::as_array).map(|v| !v.is_empty()).unwrap_or(false) { "true" } else { "false" },
        "issue_count": queue.get("issues").and_then(Value::as_array).map(|v| v.len()).unwrap_or(0).to_string(),
        "pull_request_count": queue.get("pull_requests").and_then(Value::as_array).map(|v| v.len()).unwrap_or(0).to_string(),
    }}));
    Ok(())
}

const SOURCES: &[&str] = &["dependabot", "code-scanning"];

fn alert_url(slug: &str, source: &str, number: i64) -> String {
    format!("https://github.com/{slug}/security/{source}/{number}")
}

fn alert_fields(slug: &str, source: &str, payload: &Value) -> Value {
    let number = payload.get("number").and_then(Value::as_i64).unwrap_or(0);
    let url = payload
        .get("html_url")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| alert_url(slug, source, number));
    if source == "dependabot" {
        let advisory = payload
            .get("security_advisory")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let dependency = payload
            .get("dependency")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let package = dependency
            .pointer("/package/name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let title = advisory
            .get("summary")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .or_else(|| {
                if package.is_empty() {
                    None
                } else {
                    Some(&package)
                }
            })
            .map(str::to_string)
            .unwrap_or_else(|| format!("Dependabot alert #{number}"));
        let mut finding = json!({
            "source": source,
            "number": number,
            "title": title.trim(),
            "url": url,
        });
        if !package.is_empty() {
            finding["package"] = json!(package);
        }
        finding
    } else {
        let rule = payload.get("rule").cloned().unwrap_or_else(|| json!({}));
        let instance = payload
            .get("most_recent_instance")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let message = instance
            .pointer("/message/text")
            .and_then(Value::as_str)
            .unwrap_or("");
        let title = rule
            .get("description")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .or_else(|| {
                rule.get("id")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
            })
            .or_else(|| {
                if message.is_empty() {
                    None
                } else {
                    Some(message)
                }
            })
            .map(str::to_string)
            .unwrap_or_else(|| format!("Code scanning alert #{number}"));
        json!({"source": source, "number": number, "title": title.trim(), "url": url})
    }
}

fn remediation_branch(source: &str, number: i64) -> String {
    format!("security/{source}-{number}")
}

fn branch_finding(reference: &str) -> Option<(String, i64)> {
    let re = Regex::new(r"^security/([a-z-]+)-(\d+)$").ok()?;
    let captures = re.captures(reference)?;
    let source = captures[1].to_string();
    if !SOURCES.contains(&source.as_str()) {
        return None;
    }
    Some((source, captures[2].parse::<i64>().ok()?))
}

fn finding_id(source: &str, number: i64) -> String {
    format!("{source}:{number}")
}

fn package_mentioned(package: &str, text: &str) -> bool {
    if package.is_empty() || text.is_empty() {
        return false;
    }
    let allowed_boundary = |ch: Option<char>| -> bool {
        !matches!(ch, Some(c) if c.is_ascii_alphanumeric() || "._@/-".contains(c))
    };
    let bytes = text.as_bytes();
    for (index, _) in text.match_indices(package) {
        let before = if index == 0 {
            None
        } else {
            text[..index].chars().next_back()
        };
        let end = index + package.len();
        let after = text[end..].chars().next();
        if allowed_boundary(before) && allowed_boundary(after) {
            return true;
        }
        let _ = bytes;
    }
    false
}

fn next_page_path(link: Option<&str>) -> Option<String> {
    let link = link?;
    for part in link.split(',') {
        if !part.contains("rel=\"next\"") {
            continue;
        }
        let re = Regex::new(r"<([^>]+)>").ok()?;
        let url = re.captures(part)?.get(1)?.as_str();
        if let Some(scheme) = url.find("://") {
            let after_host = url[scheme + 3..].find('/').map(|index| scheme + 3 + index);
            if let Some(start) = after_host {
                return Some(url[start..].to_string());
            }
        }
        return Some(url.to_string());
    }
    None
}

fn security_request(
    path: &str,
    token: &str,
    with_headers: bool,
) -> Result<(Value, Option<String>), String> {
    let response = http_send(
        "GET",
        &format!("{}{path}", github_base()),
        &[
            ("Authorization", format!("Bearer {token}")),
            ("Accept", "application/vnd.github+json".to_string()),
            ("X-GitHub-Api-Version", "2026-03-10".to_string()),
            ("User-Agent", USER_AGENT.to_string()),
        ],
        None,
    )
    .map_err(|error| format!("HTTP error: {error}"))?;
    if response.status >= 400 {
        let raw: String = response.raw.chars().take(1000).collect();
        let _ = with_headers;
        return Err(format!(
            "GitHub API GET {path} failed: HTTP {}\n{raw}",
            response.status
        ));
    }
    Ok((response.json.unwrap_or(Value::Null), response.link))
}

fn list_alerts(slug: &str, source: &str, token: &str) -> Result<Vec<Value>, String> {
    if source != "dependabot" && source != "code-scanning" {
        return Err(format!(
            "dispatch scan: {source} alerts could not be read: unsupported alert source"
        ));
    }
    let alert_path = if source == "dependabot" {
        format!("/repos/{slug}/dependabot/alerts")
    } else {
        format!("/repos/{slug}/code-scanning/alerts")
    };
    let mut findings = Vec::new();
    let mut path: Option<String> = None;
    for page in 1..=MAX_PAGES {
        let current = if let Some(path) = path.clone() {
            path
        } else {
            let mut pairs = vec![("state", "open"), ("per_page", "100")];
            let page_text = page.to_string();
            if source != "dependabot" {
                pairs.push(("page", &page_text));
            }
            format!("{alert_path}?{}", urlencode_pairs(&pairs))
        };
        let result = security_request(&current, token, true);
        let (batch, link) = match result {
            Ok(result) => result,
            Err(error) => {
                return Err(format!(
                    "dispatch scan: {source} alerts could not be read: {error}"
                ))
            }
        };
        let batch = batch.as_array().cloned().unwrap_or_default();
        for alert in &batch {
            findings.push(alert_fields(slug, source, alert));
        }
        if source == "dependabot" {
            path = next_page_path(link.as_deref());
            if path.is_none() {
                return Ok(findings);
            }
        } else if batch.len() < PAGE_SIZE as usize {
            return Ok(findings);
        } else {
            path = None;
        }
    }
    Err(format!(
        "dispatch scan: {source} alerts could not be read: more than {} open alerts over {MAX_PAGES} pages; refusing to truncate",
        PAGE_SIZE * MAX_PAGES
    ))
}

fn open_pull_requests(slug: &str, token: &str) -> Result<Vec<Value>, String> {
    let mut pulls = Vec::new();
    for page in 1..=MAX_PAGES {
        let query = urlencode_pairs(&[
            ("state", "open"),
            ("per_page", "100"),
            ("page", &page.to_string()),
        ]);
        let path = format!("/repos/{slug}/pulls?{query}");
        let result = security_request(&path, token, false);
        let batch = match result {
            Ok((value, _)) => value.as_array().cloned().unwrap_or_default(),
            Err(error) => {
                return Err(format!(
                    "dispatch scan: open pull requests could not be read: {error}"
                ))
            }
        };
        for payload in &batch {
            pulls.push(json!({
                "number": payload.get("number").and_then(Value::as_i64).unwrap_or(0),
                "head_ref": payload.pointer("/head/ref").and_then(Value::as_str).unwrap_or(""),
                "author": payload.pointer("/user/login").and_then(Value::as_str).unwrap_or(""),
                "title": payload.get("title").and_then(Value::as_str).unwrap_or(""),
                "body": payload.get("body").and_then(Value::as_str).unwrap_or(""),
            }));
        }
        if batch.len() < PAGE_SIZE as usize {
            return Ok(pulls);
        }
    }
    Err(format!(
        "dispatch scan: open pull requests could not be read: more than {} open pull requests over {MAX_PAGES} pages; refusing to truncate",
        PAGE_SIZE * MAX_PAGES
    ))
}

fn exclusions(findings: &[Value], pulls: &[Value]) -> (Vec<Value>, Vec<Value>) {
    let mut remediation_heads = BTreeSet::new();
    for pull in pulls {
        if let Some(parsed) =
            branch_finding(pull.get("head_ref").and_then(Value::as_str).unwrap_or(""))
        {
            remediation_heads.insert(parsed);
        }
    }
    let dependabot_prs: Vec<&Value> = pulls
        .iter()
        .filter(|pull| {
            pull.get("author")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase()
                == "dependabot[bot]"
        })
        .collect();
    let mut eligible = Vec::new();
    let mut excluded = Vec::new();
    for finding in findings {
        let source = finding.get("source").and_then(Value::as_str).unwrap_or("");
        let number = finding.get("number").and_then(Value::as_i64).unwrap_or(0);
        let mut reason: Option<&str> = None;
        if remediation_heads.contains(&(source.to_string(), number)) {
            reason = Some("remediation_pr_open");
        } else if source == "dependabot" {
            if let Some(package) = finding.get("package").and_then(Value::as_str) {
                for pull in &dependabot_prs {
                    let text = format!(
                        "{}\n{}",
                        pull.get("title").and_then(Value::as_str).unwrap_or(""),
                        pull.get("body").and_then(Value::as_str).unwrap_or("")
                    );
                    if package_mentioned(package, &text) {
                        reason = Some("dependabot_pr_open");
                        break;
                    }
                }
            }
        }
        if let Some(reason) = reason {
            excluded.push(json!({"source": source, "number": number, "reason": reason}));
        } else {
            eligible.push(finding.clone());
        }
    }
    (eligible, excluded)
}

fn finding_sort_key(finding: &Value) -> (usize, i64) {
    let source = finding.get("source").and_then(Value::as_str).unwrap_or("");
    let order = match source {
        "dependabot" => 0,
        "code-scanning" => 1,
        _ => 2,
    };
    (
        order,
        finding.get("number").and_then(Value::as_i64).unwrap_or(0),
    )
}

fn active_remediation_run(runs: &[Value], slug: &str) -> Option<Value> {
    for run in runs {
        if run.pointer("/workflow/slug").and_then(Value::as_str) != Some("security-remediation") {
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
        return run.get("id").cloned();
    }
    None
}

pub(crate) fn scan_security(slug: &str, runs: &[Value]) -> Result<Value, String> {
    let token = std::env::var("GITHUB_TOKEN").unwrap_or_default();
    if token.is_empty() {
        return Err("GITHUB_TOKEN is not set; declare [run.integrations.github.permissions] on this workflow".to_string());
    }
    let mut findings = Vec::new();
    for source in SOURCES {
        findings.extend(list_alerts(slug, source, &token)?);
    }
    findings.sort_by_key(finding_sort_key);
    let pulls = open_pull_requests(slug, &token)?;
    let (eligible, excluded) = exclusions(&findings, &pulls);
    let selected = eligible
        .iter()
        .min_by_key(|finding| finding_sort_key(finding))
        .cloned()
        .unwrap_or(Value::Null);
    Ok(json!({
        "findings": findings,
        "remediation": {
            "active_run": active_remediation_run(runs, slug),
            "excluded": excluded,
            "eligible": eligible.iter().map(|finding| finding_id(
                finding.get("source").and_then(Value::as_str).unwrap_or(""),
                finding.get("number").and_then(Value::as_i64).unwrap_or(0),
            )).collect::<Vec<_>>(),
            "selected": selected,
        }
    }))
}

pub fn failure_message(stage: &str, detail: &str) -> String {
    let stage = collapse_ws(stage);
    let detail = collapse_ws(detail);
    if !stage.is_empty() && !detail.is_empty() {
        return format!("{stage} failed: {detail}");
    }
    if !stage.is_empty() {
        return format!(
            "{stage} failed; inspect the failing stage output in the run events and {ARTIFACTS}"
        );
    }
    if !detail.is_empty() {
        return format!(
            "the failing dispatch stage did not report itself (for example sandbox setup): {detail}"
        );
    }
    format!(
        "the failing dispatch stage did not report itself (for example sandbox setup); inspect the failing stage output in the run events and {ARTIFACTS}"
    )
}

fn read_stage() -> String {
    std::fs::read_to_string(STAGE_PATH)
        .map(|text| collapse_ws(&text))
        .unwrap_or_default()
}

fn read_recorded() -> (String, String) {
    let payload = match crate::common::read_json(FAILURE_PATH) {
        Ok(value) => value,
        Err(_) => return (String::new(), String::new()),
    };
    if !payload.is_object() {
        return (String::new(), String::new());
    }
    (
        collapse_ws(payload.get("stage").and_then(Value::as_str).unwrap_or("")),
        collapse_ws(payload.get("error").and_then(Value::as_str).unwrap_or("")),
    )
}

fn stage_fail(args: &[String]) -> Result<(), String> {
    let (recorded_stage, recorded_error) = read_recorded();
    let arg_stage = collapse_ws(&args.join(" "));
    let stage = if !arg_stage.is_empty() {
        arg_stage
    } else {
        let read = read_stage();
        if !read.is_empty() {
            read
        } else {
            recorded_stage.clone()
        }
    };
    let recorded = if stage == recorded_stage {
        recorded_error
    } else {
        String::new()
    };
    let mut detail = String::new();
    let _ = std::io::stdin().read_to_string(&mut detail);
    let detail = detail.trim().to_string();
    let detail = if detail.is_empty() { recorded } else { detail };
    Err(format!("dispatch: {}", failure_message(&stage, &detail)))
}

pub fn run(args: &[String]) -> Result<(), String> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err("usage: fabro-workflows <dispatch-stage|dispatch-security-scan|dispatch-stack-scan> [args]".to_string());
    };
    match command {
        "dispatch-stage" => {
            if args.get(1).map(String::as_str) != Some("fail") {
                return Err("usage: dispatch-stage fail [stage]".to_string());
            }
            stage_fail(&args[2..])
        }
        "dispatch-stack-scan" => crate::dispatch_stages::run_stage(
            "stack_scan (scan open Kiro spec stacks for review feedback)",
            stack_scan,
        ),
        "dispatch-scan"
        | "dispatch-match"
        | "dispatch-disable-remediation"
        | "dispatch-normalize"
        | "dispatch-dispatch"
        | "dispatch-prune" => crate::dispatch_stages::run(args),
        "dispatch-security-scan" => {
            let slug = args
                .get(1)
                .cloned()
                .or_else(|| {
                    std::fs::read_to_string(".git/dispatch-scan-repo")
                        .ok()
                        .map(|value| value.trim().to_string())
                })
                .unwrap_or_default();
            let mut raw = String::new();
            let _ = std::io::stdin().read_to_string(&mut raw);
            let runs: Vec<Value> = if raw.trim().is_empty() {
                Vec::new()
            } else {
                serde_json::from_str::<Value>(&raw)
                    .ok()
                    .and_then(|value| value.as_array().cloned())
                    .unwrap_or_default()
            };
            let result = scan_security(&slug, &runs)?;
            println!(
                "{}",
                serde_json::to_string(&result).expect("JSON serialization")
            );
            Ok(())
        }
        other => Err(format!("unknown command '{other}'")),
    }
}
