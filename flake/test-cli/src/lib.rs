pub mod ci_plan;
pub mod deskflow_cert;
pub mod flake_scope;
pub mod nixtest_stage_inputs;
pub mod pin_workflow_versions;
pub mod util;

pub fn run(args: Vec<String>) -> i32 {
    match args.get(1).map(String::as_str) {
        Some("flake-scope") => flake_scope::main(&args[2..]),
        Some("ci-plan") => ci_plan::main(&args[2..]),
        Some("nixtest-stage-inputs") => nixtest_stage_inputs::main(&args[2..]),
        Some("deskflow-generate-cert") => deskflow_cert::main(&args[2..]),
        Some("pin-workflow-versions") => pin_workflow_versions::main(&args[2..]),
        Some("--version") | Some("-V") => {
            println!("nix-config {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Some(other) => {
            eprintln!("nix-config: unknown command '{other}'");
            2
        }
        None => {
            eprintln!("usage: nix-config <command> [options]");
            2
        }
    }
}
