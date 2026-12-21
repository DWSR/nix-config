pub mod common;
pub mod dependabot;
pub mod dispatch;
pub mod dispatch_stages;
pub mod failure_triage;
pub mod kiro_feedback;
pub mod kiro_impl;
pub mod kiro_spec;
pub mod kiro_task;
pub mod oneshot;
pub mod security_remediation;
pub mod tailscale_reconcile;

pub fn run(args: &[String]) -> Result<(), String> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err("usage: fabro-workflows <command> [args]".to_string());
    };
    let rest = &args[1..];
    match command {
        "dependabot" => dependabot::run(rest),
        "dispatch-dispatch"
        | "dispatch-disable-remediation"
        | "dispatch-match"
        | "dispatch-normalize"
        | "dispatch-prune"
        | "dispatch-scan"
        | "dispatch-security-scan"
        | "dispatch-stage"
        | "dispatch-stack-scan" => dispatch::run(args),
        "failure-triage" => failure_triage::run(rest),
        "kiro-feedback" => kiro_feedback::run(rest),
        "kiro-impl" => kiro_impl::run(rest),
        "kiro-spec" => kiro_spec::run(rest),
        "kiro-task" => kiro_task::run(rest),
        "oneshot" => oneshot::run(rest),
        "security-remediation" => security_remediation::run(rest),
        "tailscale-reconcile" => tailscale_reconcile::run(rest),
        other => Err(format!("unknown command '{other}'")),
    }
}
