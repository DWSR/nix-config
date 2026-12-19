pub mod common;
pub mod dependabot;
pub mod failure_triage;
pub mod kiro_task;

pub fn run(args: &[String]) -> Result<(), String> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err("usage: fabro-workflows <command> [args]".to_string());
    };
    let rest = &args[1..];
    match command {
        "dependabot" => dependabot::run(rest),
        "failure-triage" => failure_triage::run(rest),
        "kiro-task" => kiro_task::run(rest),
        other => Err(format!("unknown command '{other}'")),
    }
}
