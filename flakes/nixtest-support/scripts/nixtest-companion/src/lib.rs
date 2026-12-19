pub mod area_common;
pub mod area_fabro_service;
pub mod area_hammerspoon;
pub mod area_sandbox_pin;
pub mod area_tailscale;
pub mod harness;
pub mod observe;
pub mod root_git_mcp_signing;
pub mod root_litellm_catalog;
pub mod root_litellm_service;
pub mod root_probe;

pub fn run(args: Vec<String>) -> i32 {
    match args.get(1).map(String::as_str) {
        Some("observe") => observe::main(&args[2..]),
        Some("root-probe") => root_probe::main(&args[2..]),
        Some("root-git-mcp-signing") => root_git_mcp_signing::main(&args[2..]),
        Some("root-litellm-catalog") => root_litellm_catalog::main(&args[2..]),
        Some("root-litellm-service") => root_litellm_service::main(&args[2..]),
        Some("eval-tailscale-serve") => area_tailscale::main(&args[2..]),
        Some("eval-fabro-service") => area_fabro_service::main(&args[2..]),
        Some("eval-sandbox-pin") => area_sandbox_pin::main(&args[2..]),
        Some("eval-hammerspoon-keybindings") => area_hammerspoon::main(&args[2..]),
        Some(other) => {
            eprintln!("nixtest-companion: unknown command '{other}'");
            2
        }
        None => {
            eprintln!("usage: nixtest-companion <observe|root-probe|root-git-mcp-signing|root-litellm-catalog|root-litellm-service|eval-tailscale-serve|eval-fabro-service|eval-sandbox-pin|eval-hammerspoon-keybindings> [options]");
            2
        }
    }
}
