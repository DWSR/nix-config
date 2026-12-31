use crate::common::{
    collapse_ws, commit_ident_args, context_updates, detect_trunk, gh, now_epoch_secs, now_iso,
    optional_pr_ref, origin_repo, parse_pr_ref, print_context, remote_head, run as run_cmd,
    run_allow, run_output, stdout_trim, urlencode_component,
};
use serde_json::{json, Value};

const RUNNING_LABEL: &str = "fabro-running";
const READY_LABEL: &str = "fabro-ready";
const FAILED_LABEL: &str = "fabro-failed";
const STATE_PATH: &str = ".git/dependabot-state.json";
const PR_PATH: &str = ".git/dependabot-pr.md";
const USER_AGENT: &str = "fabro-dependabot-workflow";

fn api_base() -> String {
    std::env::var("DEPENDABOT_API_BASE")
        .unwrap_or_else(|_| "https://api.github.com".to_string())
        .trim_end_matches('/')
        .to_string()
}

fn gh_call(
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

fn nix_cache_changes() -> Vec<String> {
    let out = run_allow(&["git", "status", "--porcelain", "--", ".cache/nix"]);
    out.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.to_string())
        .collect()
}

pub fn failure_message(stage: &str, detail: &str) -> String {
    let stage = collapse_ws(stage);
    let detail = collapse_ws(detail);
    if !stage.is_empty() && !detail.is_empty() {
        return format!("{stage} failed: {detail}");
    }
    if !stage.is_empty() {
        return format!(
            "{stage} failed; inspect the failing stage output in the run events and {STATE_PATH}"
        );
    }
    if !detail.is_empty() {
        return detail;
    }
    format!(
        "the failing dependabot stage did not report itself (for example sandbox setup); \
         inspect the failing stage output in the run events and {STATE_PATH}"
    )
}

fn write_pr_file(pr: &Value, owner: &str, repo: &str, labels: &[String]) -> Result<(), String> {
    let number = pr.get("number").and_then(Value::as_i64).unwrap_or(0);
    let title = pr.get("title").and_then(Value::as_str).unwrap_or("").trim();
    let mut sorted_labels = labels.to_vec();
    sorted_labels.sort();
    let label_text = if sorted_labels.is_empty() {
        "(none)".to_string()
    } else {
        sorted_labels.join(", ")
    };
    let text = format!(
        "# GitHub pull request #{number}: {title}\n\n\
         - URL: {}\n\
         - Author: {}\n\
         - State: {}\n\
         - Base: {}\n\
         - Head: {}\n\
         - Labels: {label_text}\n\
         - Repository: {owner}/{repo}\n\n\
         ## Body\n\n{}\n",
        pr.get("html_url").and_then(Value::as_str).unwrap_or(""),
        pr.pointer("/user/login")
            .and_then(Value::as_str)
            .unwrap_or(""),
        pr.get("state").and_then(Value::as_str).unwrap_or(""),
        pr.pointer("/base/ref")
            .and_then(Value::as_str)
            .unwrap_or(""),
        pr.pointer("/head/ref")
            .and_then(Value::as_str)
            .unwrap_or(""),
        pr.get("body").and_then(Value::as_str).unwrap_or("(empty)")
    );
    std::fs::write(PR_PATH, text).map_err(|error| format!("failed to write {PR_PATH}: {error}"))
}

fn label_swap(owner: &str, repo: &str, number: i64, labels: &[String]) -> Result<(), String> {
    gh_call(
        "POST",
        &format!("/repos/{owner}/{repo}/issues/{number}/labels"),
        Some(&json!({"labels": [RUNNING_LABEL]})),
        &[200, 201],
    )?;
    if labels.iter().any(|label| label == READY_LABEL) {
        gh_call(
            "DELETE",
            &format!(
                "/repos/{owner}/{repo}/issues/{number}/labels/{}",
                urlencode_component(READY_LABEL)
            ),
            None,
            &[200, 201, 204],
        )?;
    }
    Ok(())
}

fn squash_to_single(parent: &str, ident: &[String]) -> Result<String, String> {
    let original = run_cmd(&["git", "rev-parse", "HEAD"])?;
    let mut reset = vec!["git".to_string()];
    reset.extend_from_slice(ident);
    reset.extend([
        "reset".to_string(),
        "--soft".to_string(),
        parent.to_string(),
    ]);
    run_cmd(&reset)?;
    let mut commit = vec!["git".to_string()];
    commit.extend_from_slice(ident);
    commit.extend([
        "commit".to_string(),
        "-q".to_string(),
        "--no-gpg-sign".to_string(),
        "--no-verify".to_string(),
        "-C".to_string(),
        original.clone(),
    ]);
    run_cmd(&commit)?;
    Ok(original)
}

fn prepare(args: &[String]) -> Result<(), String> {
    let number = parse_pr_ref(args.first().map(String::as_str).unwrap_or(""))?;
    let (owner, repo) = origin_repo()?;
    let slug = format!("{owner}/{repo}");
    run_cmd(&["git", "fetch", "--prune", "--quiet", "origin"])?;
    let (_, pr) = gh_call(
        "GET",
        &format!("/repos/{owner}/{repo}/pulls/{number}"),
        None,
        &[200, 201],
    )?;
    let pr = pr.ok_or_else(|| format!("pull request #{number} response was empty"))?;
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
    let author = pr
        .pointer("/user/login")
        .and_then(Value::as_str)
        .unwrap_or("");
    if author != "dependabot[bot]" {
        return Err(format!(
            "pull request #{number} is authored by '{author}', not dependabot[bot]; this workflow only handles dependabot pull requests"
        ));
    }
    let head = pr.get("head").cloned().unwrap_or(Value::Null);
    let base = pr.get("base").cloned().unwrap_or(Value::Null);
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
    let trunk = base
        .get("ref")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(|value| value.to_string())
        .unwrap_or_else(detect_trunk);
    let labels: Vec<String> = pr
        .get("labels")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("name").and_then(Value::as_str))
                .map(|value| value.to_string())
                .collect()
        })
        .unwrap_or_default();

    label_swap(&owner, &repo, number, &labels)?;
    write_pr_file(&pr, &owner, &repo, &labels)?;

    let remote_ref = format!("refs/heads/{branch}");
    let refspec = format!("{remote_ref}:refs/remotes/origin/{branch}");
    run_cmd(&["git", "fetch", "--quiet", "origin", refspec.as_str()])?;
    let origin_branch = format!("origin/{branch}");
    run_cmd(&[
        "git",
        "checkout",
        "-q",
        "-B",
        branch.as_str(),
        origin_branch.as_str(),
    ])?;

    let remote_sha = run_cmd(&["git", "rev-parse", "HEAD"])?;
    let title = pr
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let mut state = json!({
        "pr": number,
        "repo": slug,
        "title": title,
        "url": pr.get("html_url").and_then(Value::as_str).unwrap_or(""),
        "branch": branch,
        "trunk": trunk,
        "remote_sha": remote_sha,
        "original_sha": remote_sha,
        "squashed": false,
        "rebase_conflict": false,
        "created_at": now_iso(),
    });
    save_state(&state)?;

    let ident = commit_ident_args();
    let range = format!("origin/{trunk}..HEAD");
    let count = run_cmd(&["git", "rev-list", "--count", range.as_str()])?
        .parse::<i64>()
        .unwrap_or(0);
    if count > 1 {
        state["original_sha"] =
            Value::String(squash_to_single(&format!("origin/{trunk}"), &ident)?);
        state["squashed"] = Value::Bool(true);
        save_state(&state)?;
    }

    let rebase_base = format!("origin/{trunk}");
    let rebase = run_output(&["git", "rebase", rebase_base.as_str()])?;
    if !rebase.status.success() {
        let rebase_dir = std::path::Path::new(".git/rebase-merge").is_dir()
            || std::path::Path::new(".git/rebase-apply").is_dir();
        if rebase_dir {
            state["rebase_conflict"] = Value::Bool(true);
            save_state(&state)?;
            eprintln!(
                "dependabot prepare: rebase of {branch} onto {trunk} hit conflicts; routing to the fix stage"
            );
        } else {
            let detail = if !crate::common::stderr_trim(&rebase).is_empty() {
                crate::common::stderr_trim(&rebase)
            } else {
                stdout_trim(&rebase)
            };
            return Err(format!(
                "git rebase origin/{trunk} failed: {}",
                crate::common::truncate_chars(&detail, 1000)
            ));
        }
    }

    let conflict = state["rebase_conflict"].as_bool().unwrap_or(false);
    eprintln!("dependabot prepare: pr=#{number} branch={branch} trunk={trunk} conflict={conflict}");
    print_context(context_updates(json!({
        "pr_number": number.to_string(),
        "pr_branch": branch,
        "pr_title": title,
        "trunk": trunk,
        "rebase_conflict": if conflict { "true" } else { "false" },
    })));
    Ok(())
}

fn amend() -> Result<(), String> {
    let state = load_state()?;
    let trunk = state
        .get("trunk")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let branch = state
        .get("branch")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if trunk.is_empty() || branch.is_empty() {
        return Err(format!(
            "state file {STATE_PATH} is missing trunk/branch; start a fresh run"
        ));
    }
    if std::path::Path::new(".git/rebase-merge").is_dir()
        || std::path::Path::new(".git/rebase-apply").is_dir()
    {
        return Err("a git rebase is still in progress; the fix stage must complete it before the amend stage can push".to_string());
    }
    let range = format!("origin/{trunk}..HEAD");
    let count = run_cmd(&["git", "rev-list", "--count", range.as_str()])?
        .parse::<i64>()
        .unwrap_or(0);
    if count != 1 {
        return Err(format!(
            "branch {branch} carries {count} commits over origin/{trunk}; refusing to push because the pull request must keep exactly one commit"
        ));
    }
    let pollution = nix_cache_changes();
    if !pollution.is_empty() {
        return Err(format!(
            "refusing to amend: Nix cache files under .cache/nix are modified or untracked; run Nix with HOME and XDG_CACHE_HOME outside the repository, restore tracked files with 'git checkout -- .cache/nix', and delete untracked files:\n{}",
            pollution.iter().take(20).cloned().collect::<Vec<_>>().join("\n")
        ));
    }
    let ident = commit_ident_args();
    run_cmd(&["git", "add", "-A"])?;
    let staged = run_output(&["git", "diff", "--cached", "--quiet"])?
        .status
        .code()
        .unwrap_or(0)
        == 1;
    if staged {
        let mut cmd = vec!["git".to_string()];
        cmd.extend(ident.clone());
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
                    "push_stale: remote branch {branch} moved from {} to {} while this run was working; refusing to overwrite it. Start a fresh run to rebase the new head.",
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
        let mut push = run_output(&cmd)?;
        if !push.status.success() {
            let combined = format!(
                "{}{}",
                String::from_utf8_lossy(&push.stderr),
                String::from_utf8_lossy(&push.stdout)
            );
            if combined.contains("stale info") {
                let latest = remote_head(&branch);
                if latest == remote {
                    push = run_output(&cmd)?;
                } else {
                    let expected_text = remote
                        .as_deref()
                        .map(|value| &value[..value.len().min(12)])
                        .unwrap_or("?");
                    let latest_text = latest
                        .as_deref()
                        .map(|value| &value[..value.len().min(12)])
                        .unwrap_or("?");
                    return Err(format!(
                        "push_stale: remote branch {branch} moved from {expected_text} to {latest_text} while this run was working; refusing to overwrite it. Start a fresh run to rebase the new head."
                    ));
                }
            }
        }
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
    eprintln!(
        "dependabot amend: head={} amended={staged} pushed={pushed}",
        &head[..head.len().min(12)]
    );
    print_context(context_updates(json!({
        "head_sha": head,
        "amended": if staged { "true" } else { "false" },
        "pushed": if pushed { "true" } else { "false" },
    })));
    Ok(())
}

fn refresh_hashes() -> Result<(), String> {
    let state = load_state()?;
    let trunk = state
        .get("trunk")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if trunk.is_empty() {
        return Err(format!(
            "state file {STATE_PATH} is missing trunk; start a fresh run"
        ));
    }
    let base = format!("origin/{trunk}");
    let run_id = format!("dependabot-{}-{}", now_epoch_secs(), std::process::id());
    let output = run_output(&[
        ".git/dependabot-scripts/nix-config",
        "ci-plan",
        "update-lockfile-hashes",
        "--root",
        ".",
        "--base",
        base.as_str(),
        "--head",
        "HEAD",
        "--run-id",
        run_id.as_str(),
        "--system",
        "aarch64-linux",
    ])?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !stdout.is_empty() {
        print!("{stdout}");
    }
    if !stderr.is_empty() {
        eprint!("{stderr}");
    }
    if !output.status.success() {
        return Err(format!(
            "lockfile hash refresh failed for {base}..HEAD; inspect the update output above"
        ));
    }
    eprintln!("dependabot refresh-hashes: refreshed lockfile hashes for {base}..HEAD");
    print_context(context_updates(json!({"hashes_refreshed": "true"})));
    Ok(())
}

fn resolve_label_target(
    state: &Value,
    args: &[String],
    command: &str,
    require_number: bool,
) -> Result<Option<(i64, String, String)>, String> {
    let mut number = optional_pr_ref(state.get("pr"));
    if number.is_none() {
        for value in args {
            number = optional_pr_ref(Some(&Value::String(value.clone())));
            if number.is_some() {
                break;
            }
        }
    }
    let number = match number {
        Some(number) => number,
        None if !require_number => {
            eprintln!(
                "dependabot release: no pull request number in {STATE_PATH} or arguments; skipping label cleanup"
            );
            return Ok(None);
        }
        None => {
            return Err(format!(
                "dependabot success: no pull request number in {STATE_PATH} or arguments"
            ))
        }
    };
    let slug = state.get("repo").and_then(Value::as_str).unwrap_or("");
    let (owner, repo) = if let Some((owner, repo)) = slug.split_once('/') {
        if !owner.is_empty() && !repo.is_empty() {
            (owner.to_string(), repo.to_string())
        } else {
            origin_repo()?
        }
    } else {
        origin_repo()?
    };
    let _ = command;
    Ok(Some((number, owner, repo)))
}

fn load_state_for_cleanup(command: &str) -> Value {
    if !std::path::Path::new(STATE_PATH).exists() {
        return json!({});
    }
    match crate::common::read_json(STATE_PATH) {
        Ok(value) if value.is_object() => value,
        Ok(_) => Value::Object(Default::default()),
        Err(error) => {
            eprintln!("dependabot {command}: cannot read {STATE_PATH}: {error}");
            Value::Object(Default::default())
        }
    }
}

fn success(args: &[String]) -> Result<(), String> {
    let state = load_state_for_cleanup("success");
    let (number, owner, repo) = match resolve_label_target(&state, args, "success", true) {
        Ok(Some(target)) => target,
        Ok(None) => return Ok(()),
        Err(error) => {
            if error.starts_with("dependabot success: cannot resolve")
                || error.starts_with("dependabot success: no pull")
            {
                return Err(error);
            }
            return Err(format!(
                "dependabot success: cannot resolve repository ({error})"
            ));
        }
    };
    let steps = [
        (
            format!("remove {RUNNING_LABEL}"),
            format!(
                "/repos/{owner}/{repo}/issues/{number}/labels/{}",
                urlencode_component(RUNNING_LABEL)
            ),
        ),
        (
            format!("remove {FAILED_LABEL}"),
            format!(
                "/repos/{owner}/{repo}/issues/{number}/labels/{}",
                urlencode_component(FAILED_LABEL)
            ),
        ),
    ];
    let mut failed = Vec::new();
    for (description, path) in steps {
        if let Err(error) = gh_call("DELETE", &path, None, &[200, 204, 404]) {
            failed.push(description.clone());
            eprintln!("dependabot success: {description} failed ({error})");
        }
    }
    if !failed.is_empty() {
        return Err(format!(
            "dependabot success: label cleanup failed for pr=#{number}: {}",
            failed.join(", ")
        ));
    }
    eprintln!("dependabot success: pr=#{number} removed {RUNNING_LABEL} and {FAILED_LABEL}");
    print_context(context_updates(json!({"labels_cleared": "true"})));
    Ok(())
}

fn release(args: &[String]) -> Result<(), String> {
    let state = load_state_for_cleanup("release");
    let (number, owner, repo) = match resolve_label_target(&state, args, "release", false) {
        Ok(Some(target)) => target,
        Ok(None) => return Ok(()),
        Err(error) => {
            eprintln!(
                "dependabot release: cannot resolve repository ({error}); skipping label cleanup"
            );
            return Ok(());
        }
    };
    let mut failed = false;
    let remove = gh_call(
        "DELETE",
        &format!(
            "/repos/{owner}/{repo}/issues/{number}/labels/{}",
            urlencode_component(RUNNING_LABEL)
        ),
        None,
        &[200, 204, 404],
    );
    if let Err(error) = remove {
        failed = true;
        eprintln!("dependabot release: remove {RUNNING_LABEL} failed ({error}); continuing");
    }
    let create = gh_call(
        "POST",
        &format!("/repos/{owner}/{repo}/labels"),
        Some(&json!({
            "name": FAILED_LABEL,
            "color": "d73a4a",
            "description": "Fabro dependabot run failed; remove this label to retry",
        })),
        &[201, 422],
    );
    if let Err(error) = create {
        failed = true;
        eprintln!("dependabot release: create {FAILED_LABEL} label failed ({error}); continuing");
    }
    let add = gh_call(
        "POST",
        &format!("/repos/{owner}/{repo}/issues/{number}/labels"),
        Some(&json!({"labels": [FAILED_LABEL]})),
        &[200, 201],
    );
    if let Err(error) = add {
        failed = true;
        eprintln!("dependabot release: add {FAILED_LABEL} failed ({error}); continuing");
    }
    if failed {
        eprintln!("dependabot release: pr=#{number} label cleanup completed with errors");
    } else {
        eprintln!(
            "dependabot release: pr=#{number} removed {RUNNING_LABEL} and added {FAILED_LABEL}"
        );
    }
    Ok(())
}

fn fail(args: &[String]) -> Result<(), String> {
    use std::io::Read;
    let stage = args.first().map(String::as_str).unwrap_or("");
    let mut detail = String::new();
    let _ = std::io::stdin().read_to_string(&mut detail);
    Err(format!("dependabot: {}", failure_message(stage, &detail)))
}

pub fn run(args: &[String]) -> Result<(), String> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err("usage: fabro-workflows dependabot <prepare|refresh-hashes|amend|success|release|fail> [args]".to_string());
    };
    let rest = &args[1..];
    match command {
        "prepare" => prepare(rest),
        "refresh-hashes" => refresh_hashes(),
        "amend" => amend(),
        "success" => success(rest),
        "release" => release(rest),
        "fail" => fail(rest),
        other => Err(format!("unknown command '{other}'")),
    }
}
