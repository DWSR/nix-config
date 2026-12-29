mod hephaestus;
mod installer;

use host_image_common::Result;
use std::env;

pub const VERSION: &str = "0.1.0";

fn main() {
    if let Err(err) = run() {
        eprintln!("build-image: error: {err}");
        std::process::exit(1);
    }
}

fn usage() -> String {
    format!(
        "build-image {VERSION}\n\
Build and sign a host or installer image in the configured nix-darwin VZ Linux builder.\n\
\n\
Usage:\n\
  build-image <target> [options]\n\
  build-image <target> --help\n\
  build-image --help\n\
  build-image --version\n\
\n\
Targets:\n\
  hephaestus   signed hephaestus host image and sysupdate artifacts\n\
  talos        signed Talos host image and sysupdate artifacts\n\
  installer    signed live NixOS installer/flasher image\n\
\n\
Run `build-image <target> --help` for target options.\n"
    )
}

fn run() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("guest") {
        return guest_main(&args[1..]);
    }
    let Some(target) = args.first() else {
        print!("{}", usage());
        return Ok(());
    };
    match target.as_str() {
        "-h" | "--help" => {
            print!("{}", usage());
            Ok(())
        }
        "-V" | "--version" => {
            println!("build-image {VERSION}");
            Ok(())
        }
        "hephaestus" => hephaestus::host_main("hephaestus", &args[1..]),
        "talos" => hephaestus::host_main("talos", &args[1..]),
        "installer" => installer::host_main(&args[1..]),
        other => Err(format!(
            "unknown target `{other}` (expected hephaestus, talos, or installer; try --help)"
        )),
    }
}

fn guest_main(args: &[String]) -> Result<()> {
    let Some(target) = args.first() else {
        return Err("missing guest target".into());
    };
    match target.as_str() {
        "hephaestus" | "talos" => hephaestus::guest_main(target, &args[1..]),
        "installer" => installer::guest_main(&args[1..]),
        other => Err(format!("unknown guest target `{other}`")),
    }
}
