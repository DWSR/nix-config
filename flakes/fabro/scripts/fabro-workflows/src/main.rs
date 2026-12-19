fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(error) = fabro_workflows::run(&args) {
        if !error.is_empty() {
            eprintln!("{error}");
        }
        std::process::exit(1);
    }
}
