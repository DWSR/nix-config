use crate::common::{
    collapse_ws, context_updates, http_send, now_iso_minus_hours, print_context, sha256_hex,
    urlencode_pairs,
};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const WINDOW_PATH: &str = ".git/failure-triage-window.json";
const ANALYSIS_PATH: &str = ".git/failure-triage-analysis.json";
const LABEL: &str = "fabro-failure-triage";
const LABEL_COLOR: &str = "d93f0b";
const LABEL_DESCRIPTION: &str = "Automated Fabro failure-mode triage";
const DEFAULT_WEB_BASE: &str = "https://fabro.tuxedo-musical.ts.net";
const LOOKBACK_MARGIN_HOURS: i64 = 36;
const MAX_EVIDENCE_LINES: usize = 3;
const MAX_EVIDENCE_CHARS: usize = 600;
const MAX_REMEDIATION_CHARS: usize = 4000;
const MAX_ISSUE_PAGES: usize = 10;
const STOP_WORDS: &[&str] = &[
    "the",
    "and",
    "for",
    "with",
    "from",
    "into",
    "that",
    "this",
    "these",
    "those",
    "failed",
    "failure",
    "failures",
    "error",
    "errors",
    "run",
    "runs",
    "workflow",
    "workflows",
    "after",
    "before",
    "when",
    "while",
    "cannot",
    "could",
    "would",
    "should",
    "not",
    "are",
    "was",
    "were",
    "has",
    "have",
    "had",
    "due",
    "caused",
    "because",
    "same",
    "mode",
    "exit",
    "status",
    "rejected",
    "review",
    "stage",
    "task",
    "script",
];

fn fail(message: &str) -> String {
    format!("failure-triage: {message}")
}

fn parse_int(name: &str, value: &str, minimum: i64, maximum: i64) -> Result<i64, String> {
    let number = value
        .trim()
        .parse::<i64>()
        .map_err(|_| fail(&format!("{name} is not an integer: {value:?}")))?;
    if number < minimum || number > maximum {
        return Err(fail(&format!(
            "{name} must be between {minimum} and {maximum}, got {number}"
        )));
    }
    Ok(number)
}

fn parse_bool(value: &str) -> bool {
    matches!(
        value.trim().to_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn split_repos(value: &str) -> Result<Vec<String>, String> {
    let re = Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$").expect("repo regex");
    let mut repos = Vec::new();
    for item in value.split(',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        if !re.is_match(item) {
            return Err(fail(&format!(
                "repository {item:?} is not a canonical owner/name slug"
            )));
        }
        if !repos.iter().any(|existing| existing == item) {
            repos.push(item.to_string());
        }
    }
    if repos.is_empty() {
        return Err(fail(
            "repos is empty; pass at least one owner/name repository",
        ));
    }
    Ok(repos)
}

fn write_json(path: &str, value: &Value) -> Result<(), String> {
    let temporary = format!("{path}.tmp");
    crate::common::write_json_newline(&temporary, value)?;
    std::fs::rename(&temporary, path).map_err(|error| format!("failed to write {path}: {error}"))
}

fn read_json(path: &str) -> Result<Value, String> {
    if !std::path::Path::new(path).exists() {
        return Err(fail(&format!(
            "{path} is missing; the prepare stage must run first"
        )));
    }
    crate::common::read_json(path).map_err(|error| fail(&error))
}

fn github_base() -> String {
    std::env::var("FAILURE_TRIAGE_GITHUB_API_BASE")
        .unwrap_or_else(|_| "https://api.github.com".to_string())
        .trim_end_matches('/')
        .to_string()
}

fn github(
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
    let url = format!("{}{}", github_base(), path);
    let headers = vec![
        ("Authorization", format!("Bearer {token}")),
        ("Accept", "application/vnd.github+json".to_string()),
        ("X-GitHub-Api-Version", "2026-03-10".to_string()),
        ("User-Agent", "fabro-failure-triage-workflow".to_string()),
    ];
    let response = http_send(method, &url, &headers, body)
        .map_err(|error| format!("GitHub API {method} {path} is unreachable: {error}"))?;
    if response.status >= 400 && !expect.contains(&response.status) {
        let raw: String = response.raw.chars().take(1000).collect();
        return Err(format!(
            "GitHub API {method} {path} failed: HTTP {}: {raw}",
            response.status
        ));
    }
    if response.status >= 400 {
        return Ok((
            response.status,
            response
                .json
                .or_else(|| Some(Value::String(response.raw.clone()))),
        ));
    }
    Ok((response.status, response.json))
}

fn ensure_label(repo: &str) -> Result<(), String> {
    github(
        "POST",
        &format!("/repos/{repo}/labels"),
        Some(&json!({
            "name": LABEL,
            "color": LABEL_COLOR,
            "description": LABEL_DESCRIPTION,
        })),
        &[201, 422],
    )?;
    Ok(())
}

fn list_open_issues(repo: &str) -> Result<Vec<Value>, String> {
    let mut issues = Vec::new();
    for page in 1..=MAX_ISSUE_PAGES {
        let query = urlencode_pairs(&[
            ("state", "open"),
            ("labels", LABEL),
            ("per_page", "100"),
            ("page", &page.to_string()),
        ]);
        let (_, items) = github(
            "GET",
            &format!("/repos/{repo}/issues?{query}"),
            None,
            &[200, 201, 204],
        )?;
        let items = items
            .and_then(|value| value.as_array().cloned())
            .unwrap_or_default();
        for item in &items {
            if item.get("pull_request").is_none() {
                issues.push(item.clone());
            }
        }
        if items.len() < 100 {
            break;
        }
    }
    Ok(issues)
}

fn issue_comments(repo: &str, number: i64) -> Result<Vec<String>, String> {
    let mut comments = Vec::new();
    for page in 1..=MAX_ISSUE_PAGES {
        let query = urlencode_pairs(&[("per_page", "100"), ("page", &page.to_string())]);
        let (_, items) = github(
            "GET",
            &format!("/repos/{repo}/issues/{number}/comments?{query}"),
            None,
            &[200, 201, 204],
        )?;
        let items = items
            .and_then(|value| value.as_array().cloned())
            .unwrap_or_default();
        for item in &items {
            comments.push(
                item.get("body")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            );
        }
        if items.len() < 100 {
            break;
        }
    }
    Ok(comments)
}

fn token_set(text: &str) -> BTreeSet<String> {
    let re = Regex::new(r"[a-z0-9]+").expect("token regex");
    re.find_iter(&text.to_lowercase())
        .map(|match_| match_.as_str().to_string())
        .filter(|token| token.len() >= 3 && !STOP_WORDS.contains(&token.as_str()))
        .collect()
}

fn similar_failure_mode(left: &str, right: &str) -> bool {
    let left_tokens = token_set(left);
    let right_tokens = token_set(right);
    if left_tokens.is_empty() || right_tokens.is_empty() {
        return false;
    }
    let intersection = left_tokens.intersection(&right_tokens).count() as f64;
    let union = left_tokens.union(&right_tokens).count() as f64;
    intersection / union >= 0.55
}

fn issue_failure_mode(issue: &Value) -> String {
    let title = issue.get("title").and_then(Value::as_str).unwrap_or("");
    let re = Regex::new(r"(?i)^\s*\[fabro-failure-triage\]\s*").expect("prefix regex");
    re.replace(title, "").trim().to_string()
}

fn fingerprint_for(repo: &str, fingerprint: &str) -> String {
    sha256_hex(format!("{repo}\n{fingerprint}").as_bytes())[..32].to_string()
}

fn marker_for(fingerprint: &str) -> String {
    format!("<!-- fabro-failure-triage:{fingerprint} -->")
}

fn find_existing_issue(
    repo: &str,
    fingerprint: &str,
    failure_mode: &str,
) -> Result<(Option<Value>, Option<String>), String> {
    let issues = list_open_issues(repo)?;
    let marker = marker_for(fingerprint);
    for issue in &issues {
        if issue
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or("")
            .contains(&marker)
        {
            return Ok((Some(issue.clone()), Some("marker".to_string())));
        }
    }
    for issue in &issues {
        if similar_failure_mode(&issue_failure_mode(issue), failure_mode) {
            return Ok((Some(issue.clone()), Some("similar-title".to_string())));
        }
    }
    Ok((None, None))
}

fn run_url(window: &Value, run: &Value) -> String {
    let url = run.get("url").and_then(Value::as_str).unwrap_or("").trim();
    if !url.is_empty() {
        return url.to_string();
    }
    let base = window
        .get("fabro_web_base")
        .and_then(Value::as_str)
        .unwrap_or("");
    let run_id = run.get("run_id").and_then(Value::as_str).unwrap_or("");
    format!("{base}/runs/{run_id}")
}

fn clean_slug(value: &str) -> String {
    let re = Regex::new(r"[^a-z0-9]+").expect("slug regex");
    let slug = re
        .replace_all(&value.to_lowercase(), "-")
        .trim_matches('-')
        .to_string();
    slug.chars()
        .take(64)
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

fn evidence_lines(pattern: &Value, runs_by_id: &BTreeMap<String, Value>) -> Vec<String> {
    let evidence = pattern.get("evidence").and_then(Value::as_array);
    let mut cleaned = Vec::new();
    if let Some(evidence) = evidence {
        for item in evidence.iter().take(MAX_EVIDENCE_LINES) {
            let text = collapse_ws(&value_text(item));
            if !text.is_empty() {
                cleaned.push(text.chars().take(MAX_EVIDENCE_CHARS).collect());
            }
        }
    }
    if cleaned.is_empty() {
        let run_ids = pattern
            .get("run_ids")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for run_id in run_ids.iter().take(MAX_EVIDENCE_LINES) {
            let run_id = value_text(run_id);
            let message = runs_by_id
                .get(&run_id)
                .and_then(|run| run.get("failure_message"))
                .and_then(Value::as_str)
                .map(collapse_ws)
                .unwrap_or_default();
            if !message.is_empty() {
                cleaned.push(format!(
                    "{run_id}: {}",
                    message.chars().take(MAX_EVIDENCE_CHARS).collect::<String>()
                ));
            }
        }
    }
    cleaned
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn table_rows(
    pattern: &Value,
    runs_by_id: &BTreeMap<String, Value>,
    window: &Value,
) -> Vec<String> {
    let mut rows = Vec::new();
    if let Some(run_ids) = pattern.get("run_ids").and_then(Value::as_array) {
        for run_id_value in run_ids {
            let run_id = value_text(run_id_value);
            let run = runs_by_id.get(&run_id).cloned().unwrap_or(Value::Null);
            let workflow = run.get("workflow").and_then(Value::as_str).unwrap_or("?");
            let completed = run
                .get("completed_at")
                .and_then(Value::as_str)
                .unwrap_or("?");
            rows.push(format!(
                "| [`{run_id}`]({}) | `{workflow}` | {completed} |",
                run_url(window, &run)
            ));
        }
    }
    rows
}

fn build_issue_body(
    pattern: &Value,
    runs_by_id: &BTreeMap<String, Value>,
    window: &Value,
) -> String {
    let fingerprint = pattern
        .get("_fingerprint")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut workflows = BTreeSet::new();
    let mut failed_at = Vec::new();
    if let Some(run_ids) = pattern.get("run_ids").and_then(Value::as_array) {
        for run_id in run_ids {
            let run_id = value_text(run_id);
            let run = runs_by_id.get(&run_id).cloned().unwrap_or(Value::Null);
            workflows.insert(
                run.get("workflow")
                    .and_then(Value::as_str)
                    .unwrap_or("?")
                    .to_string(),
            );
            failed_at.push(
                run.get("completed_at")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            );
        }
    }
    let first_seen = failed_at
        .iter()
        .find(|value| !value.is_empty())
        .cloned()
        .unwrap_or_else(|| "?".to_string());
    let last_seen = failed_at
        .iter()
        .rev()
        .find(|value| !value.is_empty())
        .cloned()
        .unwrap_or_else(|| "?".to_string());
    let failure_mode = pattern
        .get("failure_mode")
        .and_then(Value::as_str)
        .unwrap_or("");
    let repository = pattern
        .get("repository")
        .and_then(Value::as_str)
        .unwrap_or("");
    let window_start = window
        .get("window_start")
        .and_then(Value::as_str)
        .unwrap_or("");
    let window_end = window
        .get("window_end")
        .and_then(Value::as_str)
        .unwrap_or("");
    let window_hours = window
        .get("window_hours")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let run_count = pattern
        .get("run_ids")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    let mut lines = vec![
        marker_for(fingerprint),
        String::new(),
        format!("## {failure_mode}"),
        String::new(),
        format!("**Repository:** `{repository}`"),
        format!("**Window:** {window_start} to {window_end} ({window_hours} hours)"),
        format!("**Failed runs in this window:** {run_count}"),
        format!(
            "**Affected workflows:** {}",
            workflows
                .iter()
                .map(|workflow| format!("`{workflow}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        format!("**First failure:** {first_seen}"),
        format!("**Latest failure:** {last_seen}"),
        String::new(),
        "### Affected runs".to_string(),
        String::new(),
        "| Run | Workflow | Failed at |".to_string(),
        "| --- | --- | --- |".to_string(),
    ];
    lines.extend(table_rows(pattern, runs_by_id, window));
    lines.extend([
        String::new(),
        "### Observed failure".to_string(),
        String::new(),
    ]);
    for evidence in evidence_lines(pattern, runs_by_id) {
        for part in evidence.lines().take(8) {
            lines.push(format!("> {}", part.replace('`', "'")));
        }
        lines.push(">".to_string());
    }
    if lines.last().map(String::as_str) == Some(">") {
        lines.pop();
    }
    let remediation = pattern
        .get("remediation")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .chars()
        .take(MAX_REMEDIATION_CHARS)
        .collect::<String>();
    let remediation = if remediation.is_empty() {
        "Inspect the affected runs and the failing stage; no specific remediation was generated."
            .to_string()
    } else {
        remediation
    };
    let min_occurrences = window
        .get("min_occurrences")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    lines.extend([
        String::new(),
        "### Suggested remediation".to_string(),
        String::new(),
        remediation,
        String::new(),
        "---".to_string(),
        format!(
            "Opened by the `failure-triage` Fabro workflow because at least {min_occurrences} failed runs in this \
             repository shared this failure mode. New occurrences are added as comments instead of \
             filing duplicate issues."
        ),
    ]);
    format!("{}\n", lines.join("\n"))
}

fn build_comment(
    pattern: &Value,
    new_run_ids: &[String],
    runs_by_id: &BTreeMap<String, Value>,
    window: &Value,
) -> String {
    let window_end = window
        .get("window_end")
        .and_then(Value::as_str)
        .unwrap_or("");
    let window_start = window
        .get("window_start")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut lines = vec![
        format!("<!-- fabro-failure-triage-update:{window_end} -->"),
        format!(
            "Recurred in the {window_start} to {window_end} window with {} new failed run(s).",
            new_run_ids.len()
        ),
        String::new(),
        "| Run | Workflow | Failed at |".to_string(),
        "| --- | --- | --- |".to_string(),
    ];
    for run_id in new_run_ids {
        let run = runs_by_id.get(run_id).cloned().unwrap_or(Value::Null);
        let workflow = run.get("workflow").and_then(Value::as_str).unwrap_or("?");
        let completed = run
            .get("completed_at")
            .and_then(Value::as_str)
            .unwrap_or("?");
        lines.push(format!(
            "| [`{run_id}`]({}) | `{workflow}` | {completed} |",
            run_url(window, &run)
        ));
    }
    let evidence = evidence_lines(pattern, runs_by_id);
    if !evidence.is_empty() {
        lines.extend([String::new(), "Latest evidence:".to_string(), String::new()]);
        for item in evidence {
            lines.push(format!("> {}", collapse_ws(&item).replace('`', "'")));
        }
    }
    format!("{}\n", lines.join("\n"))
}

fn validate_runs(analysis: &Value) -> Result<BTreeMap<String, Value>, String> {
    let runs = analysis.get("runs").cloned().unwrap_or_else(|| json!([]));
    let runs = runs
        .as_array()
        .ok_or_else(|| fail("analysis.runs must be a list"))?
        .clone();
    let id_re = Regex::new(r"^[0-9A-Z]{8,32}$").expect("run id regex");
    let repo_re = Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$").expect("repo regex");
    let mut runs_by_id = BTreeMap::new();
    for raw in runs {
        if !raw.is_object() {
            return Err(fail("analysis.runs entries must be objects"));
        }
        let mut run = raw;
        let run_id = run
            .get("run_id")
            .map(value_text)
            .unwrap_or_default()
            .trim()
            .to_string();
        let repository = run
            .get("repository")
            .map(value_text)
            .unwrap_or_default()
            .trim()
            .to_string();
        if !id_re.is_match(&run_id) {
            return Err(fail(&format!(
                "analysis run id {run_id:?} is not a Fabro run id"
            )));
        }
        if !repo_re.is_match(&repository) {
            return Err(fail(&format!(
                "analysis run {run_id} has an invalid repository {repository:?}"
            )));
        }
        run["run_id"] = Value::String(run_id.clone());
        run["repository"] = Value::String(repository);
        runs_by_id.insert(run_id, run);
    }
    Ok(runs_by_id)
}

fn validate_pattern(
    raw: &Value,
    runs_by_id: &BTreeMap<String, Value>,
    repos: &[String],
    min_occurrences: i64,
    index: usize,
) -> Result<Value, String> {
    if !raw.is_object() {
        return Err(format!("pattern {index} is not an object"));
    }
    let repo = raw
        .get("repository")
        .map(value_text)
        .unwrap_or_default()
        .trim()
        .to_string();
    if !repos.iter().any(|candidate| candidate == &repo) {
        return Err(format!(
            "pattern {index} repository '{repo}' is not in the configured repo set"
        ));
    }
    let failure_mode = collapse_ws(
        raw.get("failure_mode")
            .and_then(Value::as_str)
            .unwrap_or(""),
    );
    if failure_mode.is_empty() {
        return Err(format!("pattern {index} has no failure_mode"));
    }
    let remediation = raw
        .get("remediation")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if remediation.is_empty() {
        return Err(format!("pattern {index} has no remediation"));
    }
    let run_ids = raw
        .get("run_ids")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("pattern {index} has no run_ids"))?;
    if run_ids.is_empty() {
        return Err(format!("pattern {index} has no run_ids"));
    }
    let mut deduplicated: Vec<String> = Vec::new();
    for value in run_ids {
        let run_id = value_text(value).trim().to_string();
        let Some(run) = runs_by_id.get(&run_id) else {
            return Err(format!("pattern {index} references unknown run {run_id}"));
        };
        if run.get("repository").and_then(Value::as_str).unwrap_or("") != repo {
            return Err(format!(
                "pattern {index} mixes repositories ({run_id} is not {repo})"
            ));
        }
        if !deduplicated.iter().any(|existing| existing == &run_id) {
            deduplicated.push(run_id);
        }
    }
    if (deduplicated.len() as i64) < min_occurrences {
        return Err(format!(
            "pattern {index} has {} run(s) after deduplication, below the threshold {min_occurrences}",
            deduplicated.len()
        ));
    }
    let raw_fingerprint = raw
        .get("fingerprint")
        .map(value_text)
        .unwrap_or_else(|| failure_mode.clone());
    let mut fingerprint = clean_slug(&raw_fingerprint);
    if fingerprint.is_empty() {
        fingerprint = sha256_hex(failure_mode.as_bytes())[..12].to_string();
    }
    let fingerprint = if raw_fingerprint.is_empty() {
        sha256_hex(failure_mode.as_bytes())[..12].to_string()
    } else {
        fingerprint
    };
    let failure_mode = failure_mode.chars().take(200).collect::<String>();
    let remediation = remediation
        .chars()
        .take(MAX_REMEDIATION_CHARS)
        .collect::<String>();
    let evidence = raw
        .get("evidence")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let pattern_fingerprint = fingerprint_for(&repo, &fingerprint);
    Ok(json!({
        "repository": repo,
        "fingerprint": fingerprint,
        "failure_mode": failure_mode,
        "remediation": remediation,
        "run_ids": deduplicated,
        "evidence": evidence,
        "_fingerprint": pattern_fingerprint,
    }))
}

fn prepare(argv: &[String]) -> Result<(), String> {
    if argv.len() != 6 {
        return Err(fail(
            "usage: tools.py prepare <window_hours> <min_occurrences> <repos> <max_runs> <fabro_web_base> <dry_run>",
        ));
    }
    let window_hours = parse_int("window_hours", &argv[0], 1, 168)?;
    let min_occurrences = parse_int("min_occurrences", &argv[1], 1, 100)?;
    let repos = split_repos(&argv[2])?;
    let max_runs = parse_int("max_runs", &argv[3], 1, 200)?;
    let web_base = argv[4].trim().trim_end_matches('/').to_string();
    let url_re = Regex::new(r"^https?://[^/\s]+.*$").expect("url regex");
    if !url_re.is_match(&web_base) {
        return Err(fail(&format!(
            "fabro_web_base must be an http(s) URL, got {:?}",
            argv[4]
        )));
    }
    let dry_run = parse_bool(&argv[5]);
    let end = crate::common::format_rfc3339(crate::common::now_epoch_secs());
    let start = now_iso_minus_hours(window_hours);
    // Keep timestamps from the same second so window arithmetic is exact.
    let end_secs = crate::common::now_epoch_secs();
    let end_iso = crate::common::format_rfc3339(end_secs);
    let start_iso = crate::common::format_rfc3339(end_secs - window_hours * 3600);
    let lookback_iso = crate::common::format_rfc3339(
        end_secs - window_hours * 3600 - LOOKBACK_MARGIN_HOURS * 3600,
    );
    let window = json!({
        "generated_at": end_iso,
        "window_hours": window_hours,
        "window_start": start_iso,
        "window_end": end_iso,
        "lookback_start": lookback_iso,
        "min_occurrences": min_occurrences,
        "max_runs": max_runs,
        "repos": repos,
        "fabro_web_base": web_base,
        "dry_run": dry_run,
    });
    write_json(WINDOW_PATH, &window)?;
    eprintln!(
        "failure-triage prepare: window={}..{} lookback={} repos={} max_runs={max_runs} min_occurrences={min_occurrences} dry_run={}",
        window["window_start"].as_str().unwrap_or(""),
        window["window_end"].as_str().unwrap_or(""),
        window["lookback_start"].as_str().unwrap_or(""),
        repos.join(","),
        if dry_run { "true" } else { "false" }
    );
    print_context(context_updates(json!({
        "window_start": window["window_start"],
        "window_end": window["window_end"],
        "window_hours": window_hours.to_string(),
        "min_occurrences": min_occurrences.to_string(),
        "max_runs": max_runs.to_string(),
        "repo_count": repos.len().to_string(),
        "dry_run": if dry_run { "true" } else { "false" },
    })));
    let _ = (end, start);
    Ok(())
}

fn report(argv: &[String]) -> Result<(), String> {
    if !argv.is_empty() {
        return Err(fail("usage: tools.py report"));
    }
    let mut window = read_json(WINDOW_PATH)?;
    let analysis = read_json(ANALYSIS_PATH)?;
    if !analysis.is_object() {
        return Err(fail(&format!("{ANALYSIS_PATH} must contain a JSON object")));
    }
    let repos: Vec<String> = window
        .get("repos")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(value_text).collect())
        .unwrap_or_default();
    let min_occurrences = window
        .get("min_occurrences")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if repos.is_empty() || min_occurrences < 1 {
        return Err(fail(
            "window file is missing repos or min_occurrences; re-run prepare",
        ));
    }
    if window
        .get("window_start")
        .map(Value::is_null)
        .unwrap_or(true)
        || window.get("window_end").map(Value::is_null).unwrap_or(true)
    {
        return Err(fail("window file is missing window_start/window_end"));
    }
    if window
        .get("fabro_web_base")
        .and_then(Value::as_str)
        .map(str::is_empty)
        .unwrap_or(true)
    {
        window["fabro_web_base"] = Value::String(DEFAULT_WEB_BASE.to_string());
    }

    let runs_by_id = validate_runs(&analysis)?;
    let raw_patterns_value: Value = analysis
        .get("patterns")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let raw_patterns = raw_patterns_value
        .as_array()
        .ok_or_else(|| fail("analysis.patterns must be a list"))?
        .clone();

    let mut valid_patterns = Vec::new();
    let mut assigned_run_ids = BTreeSet::new();
    for (index, raw) in raw_patterns.iter().enumerate() {
        let mut pattern = match validate_pattern(raw, &runs_by_id, &repos, min_occurrences, index) {
            Ok(pattern) => pattern,
            Err(error) => {
                eprintln!("failure-triage report: skipping {error}");
                continue;
            }
        };
        let run_ids = pattern["run_ids"].as_array().cloned().unwrap_or_default();
        let total = run_ids.len();
        let fresh: Vec<Value> = run_ids
            .into_iter()
            .filter(|run_id| !assigned_run_ids.contains(&value_text(run_id)))
            .collect();
        if fresh.len() < total {
            eprintln!(
                "failure-triage report: pattern {index} repeats {} run(s) already assigned to an earlier pattern",
                total - fresh.len()
            );
            pattern["run_ids"] = Value::Array(fresh);
        }
        let remaining = pattern["run_ids"].as_array().map(Vec::len).unwrap_or(0);
        if (remaining as i64) < min_occurrences {
            eprintln!(
                "failure-triage report: skipping pattern {index} because fewer than {min_occurrences} unique run(s) remain after de-duplication"
            );
            continue;
        }
        for run_id in pattern["run_ids"].as_array().cloned().unwrap_or_default() {
            assigned_run_ids.insert(value_text(&run_id));
        }
        valid_patterns.push(pattern);
    }

    let dry_run = window
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if dry_run {
        for pattern in &valid_patterns {
            eprintln!(
                "failure-triage report: would file [{}] {} ({} run(s), fingerprint {})",
                pattern["repository"].as_str().unwrap_or(""),
                pattern["failure_mode"].as_str().unwrap_or(""),
                pattern["run_ids"].as_array().map(Vec::len).unwrap_or(0),
                pattern["_fingerprint"].as_str().unwrap_or("")
            );
        }
        print_context(context_updates(json!({
            "patterns_detected": raw_patterns.len().to_string(),
            "patterns_valid": valid_patterns.len().to_string(),
            "issues_created": "0",
            "issues_updated": "0",
            "dry_run": "true",
        })));
        return Ok(());
    }

    if std::env::var("GITHUB_TOKEN")
        .unwrap_or_default()
        .trim()
        .is_empty()
    {
        return Err(fail(
            "GITHUB_TOKEN is not set; declare [run.integrations.github.permissions] on this workflow",
        ));
    }

    let mut created = 0;
    let mut updated = 0;
    let mut skipped = 0;
    let mut errors = Vec::new();
    for pattern in &valid_patterns {
        let repo = pattern["repository"].as_str().unwrap_or("").to_string();
        let result = (|| -> Result<(), String> {
            let fingerprint = pattern["_fingerprint"].as_str().unwrap_or("");
            let failure_mode = pattern["failure_mode"].as_str().unwrap_or("");
            let (existing, matched_by) = find_existing_issue(&repo, fingerprint, failure_mode)?;
            let Some(existing) = existing else {
                ensure_label(&repo)?;
                let title = format!(
                    "[fabro-failure-triage] {}",
                    failure_mode.chars().take(180).collect::<String>()
                );
                let body = build_issue_body(pattern, &runs_by_id, &window);
                let (_, issue) = github(
                    "POST",
                    &format!("/repos/{repo}/issues"),
                    Some(&json!({"title": title, "body": body, "labels": [LABEL]})),
                    &[201],
                )?;
                created += 1;
                let number = issue
                    .as_ref()
                    .and_then(|value| value.get("number"))
                    .map(value_text)
                    .unwrap_or_else(|| "?".to_string());
                eprintln!("failure-triage report: created {repo}#{number} for {failure_mode}");
                return Ok(());
            };
            let number = existing.get("number").and_then(Value::as_i64).unwrap_or(0);
            let body_text = existing
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let comments = issue_comments(&repo, number)?;
            let text = format!("{body_text}\n{}", comments.join("\n"));
            let run_ids = pattern["run_ids"].as_array().cloned().unwrap_or_default();
            let new_run_ids: Vec<String> = run_ids
                .iter()
                .map(value_text)
                .filter(|run_id| !text.contains(run_id))
                .collect();
            if new_run_ids.is_empty() {
                skipped += 1;
                eprintln!(
                    "failure-triage report: {repo}#{number} already covers all {} run(s)",
                    run_ids.len()
                );
                return Ok(());
            }
            let comment = build_comment(pattern, &new_run_ids, &runs_by_id, &window);
            github(
                "POST",
                &format!("/repos/{repo}/issues/{number}/comments"),
                Some(&json!({"body": comment})),
                &[201],
            )?;
            github(
                "POST",
                &format!("/repos/{repo}/issues/{number}/labels"),
                Some(&json!({"labels": [LABEL]})),
                &[200, 201],
            )?;
            updated += 1;
            eprintln!(
                "failure-triage report: commented on {repo}#{number} with {} new run(s) (matched by {})",
                new_run_ids.len(),
                matched_by.unwrap_or_default()
            );
            Ok(())
        })();
        if let Err(error) = result {
            errors.push(format!("{repo}: {error}"));
            eprintln!("failure-triage report: {repo} failed: {error}");
        }
    }
    eprintln!(
        "failure-triage report: detected={} valid={} created={created} updated={updated} skipped={skipped} errors={}",
        raw_patterns.len(),
        valid_patterns.len(),
        errors.len()
    );
    print_context(context_updates(json!({
        "patterns_detected": raw_patterns.len().to_string(),
        "patterns_valid": valid_patterns.len().to_string(),
        "issues_created": created.to_string(),
        "issues_updated": updated.to_string(),
        "issues_skipped": skipped.to_string(),
        "report_errors": errors.len().to_string(),
        "dry_run": "false",
    })));
    if !errors.is_empty() {
        return Err(String::new());
    }
    Ok(())
}

pub fn run(args: &[String]) -> Result<(), String> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err(fail("usage: tools.py <prepare|report> [args]"));
    };
    match command {
        "prepare" => prepare(&args[1..]),
        "report" => report(&args[1..]),
        other => Err(fail(&format!("unknown command '{other}'"))),
    }
}
