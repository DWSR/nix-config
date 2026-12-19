pub mod harness;
pub mod observe;
pub mod root_probe;

pub fn run(args: Vec<String>) -> i32 {
    match args.get(1).map(String::as_str) {
        Some("observe") => observe::main(&args[2..]),
        Some("root-probe") => root_probe::main(&args[2..]),
        Some(other) => {
            eprintln!("nixtest-companion: unknown command '{other}'");
            2
        }
        None => {
            eprintln!("usage: nixtest-companion <observe|root-probe> [options]");
            2
        }
    }
}
