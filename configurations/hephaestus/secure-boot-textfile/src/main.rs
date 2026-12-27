use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const DEFAULT_EFIVARS_DIR: &str = "/sys/firmware/efi/efivars";
const DEFAULT_OUTPUT: &str = "/var/lib/node-exporter/textfile/secure-boot.prom";
const EFI_GLOBAL_VARIABLE_GUID: &str = "8be4df61-93ca-11d2-aa0d-00e098032b8c";
const USAGE: &str = "usage: secure-boot-textfile [--efivars DIR] [--output FILE]";

struct Config {
    efivars: PathBuf,
    output: PathBuf,
}

fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Config, String> {
    let mut args = args.into_iter();
    let mut efivars = PathBuf::from(DEFAULT_EFIVARS_DIR);
    let mut output = PathBuf::from(DEFAULT_OUTPUT);

    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--efivars") => efivars = PathBuf::from(args.next().ok_or(USAGE)?),
            Some("--output") => output = PathBuf::from(args.next().ok_or(USAGE)?),
            Some("--help" | "-h") => return Err(USAGE.into()),
            _ => return Err(format!("unexpected argument {arg:?}\n{USAGE}")),
        }
    }

    Ok(Config { efivars, output })
}

fn read_efi_bool(dir: &Path, name: &str) -> Result<bool, String> {
    let path = dir.join(format!("{name}-{EFI_GLOBAL_VARIABLE_GUID}"));
    let data = match fs::read(&path) {
        Ok(data) => data,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(format!("read {}: {err}", path.display())),
    };
    let value = match data.as_slice() {
        [value] => *value,
        [_, _, _, _, value] => *value,
        _ => {
            return Err(format!(
                "unexpected {} size {} bytes (expected 1 or 5)",
                path.display(),
                data.len()
            ));
        }
    };
    match value {
        0 => Ok(false),
        1 => Ok(true),
        other => Err(format!("invalid {} value {other:#04x}", path.display())),
    }
}

fn render(enabled: bool, setup_mode: bool) -> String {
    format!(
        "# HELP node_secure_boot_enabled Whether UEFI Secure Boot is enabled (1) or disabled (0).\n\
         # TYPE node_secure_boot_enabled gauge\n\
         node_secure_boot_enabled {}\n\
         # HELP node_secure_boot_setup_mode Whether UEFI firmware is in Secure Boot setup mode (1) or not (0).\n\
         # TYPE node_secure_boot_setup_mode gauge\n\
         node_secure_boot_setup_mode {}\n",
        u8::from(enabled),
        u8::from(setup_mode)
    )
}

fn write_atomic(path: &Path, contents: &str) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|err| format!("mkdir {}: {err}", parent.display()))?;

    let tmp = path.with_extension("tmp");
    fs::write(&tmp, contents).map_err(|err| format!("write {}: {err}", tmp.display()))?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644))
        .map_err(|err| format!("chmod {}: {err}", tmp.display()))?;
    fs::rename(&tmp, path)
        .map_err(|err| format!("rename {} to {}: {err}", tmp.display(), path.display()))
}

fn run(config: &Config) -> Result<(), String> {
    let enabled = read_efi_bool(&config.efivars, "SecureBoot")?;
    let setup_mode = read_efi_bool(&config.efivars, "SetupMode")?;
    write_atomic(&config.output, &render(enabled, setup_mode))
}

fn main() -> ExitCode {
    let result = parse_args(env::args_os().skip(1)).and_then(|config| run(&config));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("secure-boot-textfile: {err}");
            ExitCode::FAILURE
        }
    }
}
