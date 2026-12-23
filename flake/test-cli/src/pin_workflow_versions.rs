use serde_json::Value;
use std::process::{Command, Stdio};

const WORKFLOWS: &[(&str, &str)] = &[
    (".fabro/workflows/kiro-spec", "kiro_spec_workflow_version"),
    (".fabro/workflows/kiro-impl", "kiro_impl_workflow_version"),
    (".fabro/workflows/kiro-task", "kiro_task_workflow_version"),
    (
        ".fabro/workflows/kiro-feedback",
        "kiro_feedback_workflow_version",
    ),
    (".fabro/workflows/oneshot", "oneshot_workflow_version"),
    (".fabro/workflows/dependabot", "dependabot_workflow_version"),
    (
        ".fabro/workflows/security-remediation",
        "security_remediation_workflow_version",
    ),
];

const USAGE: &str = "usage: nix-config pin-workflow-versions";

pub fn main(args: &[String]) -> i32 {
    if matches!(args, [flag] if flag == "--help" || flag == "-h") {
        eprintln!("{USAGE}");
        return 0;
    }
    if !args.is_empty() {
        eprintln!("{USAGE}");
        eprintln!("error: unexpected argument: {}", args[0]);
        return 2;
    }

    for &(package, variable) in WORKFLOWS {
        match pin(package, variable) {
            Ok(version) => println!("pinned {variable} = {version}"),
            Err(error) => {
                eprintln!("pin-workflow-versions: {error}");
                return 1;
            }
        }
    }
    0
}

fn pin(package: &str, variable: &str) -> Result<String, String> {
    let created = Command::new("fabro")
        .args(["create", package, "--json"])
        .stderr(Stdio::null())
        .output()
        .map_err(|error| format!("fabro not on PATH: {error}"))?;
    if !created.status.success() {
        return Err(format!("failed to create registration run for {package}"));
    }
    let run = serde_json::from_slice::<Value>(&created.stdout)
        .ok()
        .and_then(|value| value.get("run_id").and_then(Value::as_str).map(str::to_owned))
        .filter(|run| !run.is_empty())
        .ok_or_else(|| format!("failed to create registration run for {package}"))?;

    let inspected = Command::new("fabro")
        .args(["inspect", run.as_str(), "--json"])
        .output()
        .map_err(|error| format!("failed to inspect registration run for {package}: {error}"))?;
    if !inspected.status.success() {
        let detail = String::from_utf8_lossy(&inspected.stderr).trim().to_owned();
        return Err(if detail.is_empty() {
            format!("failed to inspect registration run for {package}")
        } else {
            detail
        });
    }
    let version = serde_json::from_slice::<Value>(&inspected.stdout)
        .ok()
        .and_then(|value| {
            value
                .as_array()?
                .first()?
                .get("run_spec")?
                .get("workflow_version_id")?
                .as_str()
                .map(str::to_owned)
        })
        .filter(|version| !version.is_empty() && version != "null")
        .ok_or_else(|| format!("failed to read workflow_version_id for {package}"))?;

    let description = format!(
        "Pinned workflow-version id for {package} (refresh: nix-config pin-workflow-versions)"
    );
    let status = Command::new("fabro")
        .args([
            "variable",
            "set",
            variable,
            version.as_str(),
            "--description",
            description.as_str(),
        ])
        .status()
        .map_err(|error| format!("failed to set {variable}: {error}"))?;
    if !status.success() {
        return Err(format!("failed to set {variable}"));
    }

    let _ = Command::new("fabro")
        .args(["rm", "--force", run.as_str()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    Ok(version)
}
