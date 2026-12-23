use std::collections::HashMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const NAME: &str = "fabro-darwin-machines";
const DEFAULT_LINUX_HOST_NAME: &str = "linux-builder.tuxedo-musical.ts.net";
const OPTIONS: &[&str] = &[
    "output",
    "host-name",
    "ssh-user",
    "system",
    "max-jobs",
    "speed-factor",
    "client-key",
    "host-key",
    "linux-host-name",
    "linux-system",
    "linux-max-jobs",
    "linux-client-key",
    "linux-host-key",
];

fn main() {
    std::process::exit(run(env::args_os().skip(1).collect()));
}

fn run(args: Vec<OsString>) -> i32 {
    if args
        .first()
        .is_some_and(|arg| arg == "--help" || arg == "-h")
    {
        usage();
        return 0;
    }

    let mut values: HashMap<String, OsString> = HashMap::new();
    let mut expected_linux_host_name = DEFAULT_LINUX_HOST_NAME.to_owned();
    let mut expected_host_name_was_set = false;
    let mut index = 0;
    while index < args.len() {
        let option = args[index].to_string_lossy();
        let name = option.strip_prefix("--");
        let Some(name) = name else {
            return argument_error(&format!(
                "unexpected argument: {}",
                args[index].to_string_lossy()
            ));
        };
        let internal = name == "expected-linux-host-name";
        if !internal && !OPTIONS.contains(&name) {
            return argument_error(&format!("unknown option: {option}"));
        }
        let Some(value) = args.get(index + 1) else {
            eprintln!("{NAME}: {option} requires a value");
            return 2;
        };
        if value.is_empty() || value.to_string_lossy().starts_with("--") {
            eprintln!("{NAME}: {option} requires a value");
            return 2;
        }
        if internal {
            if expected_host_name_was_set {
                return argument_error("--expected-linux-host-name may only be set once");
            }
            expected_host_name_was_set = true;
            expected_linux_host_name = value.to_string_lossy().into_owned();
        } else {
            values.insert(name.to_owned(), value.clone());
        }
        index += 2;
    }

    for option in OPTIONS {
        if !values.contains_key(*option) {
            eprintln!("{NAME}: --{option} is required");
            usage();
            return 2;
        }
    }

    let get = |option: &str| {
        values
            .get(option)
            .map(OsString::as_os_str)
            .unwrap_or(OsStr::new(""))
    };
    let linux_host_name = get("linux-host-name").to_string_lossy();
    if linux_host_name != expected_linux_host_name {
        eprintln!("{NAME}: --linux-host-name must be {expected_linux_host_name}");
        return 2;
    }
    if get("linux-system") != OsStr::new("aarch64-linux") {
        eprintln!("{NAME}: --linux-system must be aarch64-linux");
        return 2;
    }
    if get("linux-max-jobs") != OsStr::new("4") {
        eprintln!("{NAME}: --linux-max-jobs must be 4");
        return 2;
    }

    let linux_client_key = get("linux-client-key").to_string_lossy();
    if !linux_client_key.starts_with("/run/secrets/")
        || linux_client_key
            .bytes()
            .any(|byte| byte.is_ascii_whitespace())
        || linux_client_key.contains("//")
        || linux_client_key.contains("/../")
        || linux_client_key.ends_with("/..")
    {
        eprintln!(
            "{NAME}: --linux-client-key must be a normalized runtime path under /run/secrets"
        );
        return 2;
    }

    if let Err(error) = read_nonempty_file(get("client-key")) {
        return input_error(get("client-key"), error);
    }
    let host_key = match read_nonempty_file(get("host-key")) {
        Ok(contents) => contents,
        Err(error) => return input_error(get("host-key"), error),
    };
    let linux_host_key = match read_nonempty_file(get("linux-host-key")) {
        Ok(contents) => contents,
        Err(error) => return input_error(get("linux-host-key"), error),
    };
    if !valid_linux_host_key(&linux_host_key) {
        eprintln!(
            "{NAME}: invalid pinned Linux Ed25519 public host key: {}",
            get("linux-host-key").to_string_lossy()
        );
        return 1;
    }

    let darwin_host_key_b64 = match base64(&host_key) {
        Ok(value) => value,
        Err(error) => return tool_error("could not encode Darwin host key", error),
    };
    let linux_host_key_b64 = match base64(&linux_host_key) {
        Ok(value) => value,
        Err(error) => return tool_error("could not encode Linux host key", error),
    };
    let output = format!(
        "ssh-ng://{}@{} {} {} {} {} - - {}\nssh-ng://builder@{} aarch64-linux {} 4 1 - - {}\n",
        get("ssh-user").to_string_lossy(),
        get("host-name").to_string_lossy(),
        get("system").to_string_lossy(),
        get("client-key").to_string_lossy(),
        get("max-jobs").to_string_lossy(),
        get("speed-factor").to_string_lossy(),
        darwin_host_key_b64,
        linux_host_name,
        linux_client_key,
        linux_host_key_b64,
    );
    if let Err(error) = write_output(Path::new(get("output")), output.as_bytes()) {
        eprintln!("{NAME}: cannot write output: {error}");
        return 1;
    }
    0
}

fn usage() {
    eprintln!(
        "Usage: {NAME} --output PATH --host-name HOST --ssh-user USER \\
         --system SYSTEM --max-jobs N --speed-factor N --client-key PATH --host-key PATH \\
         --linux-host-name HOST --linux-system aarch64-linux --linux-max-jobs 4 \\
         --linux-client-key PATH --linux-host-key PUBLIC_KEY_PATH"
    );
}

fn argument_error(message: &str) -> i32 {
    eprintln!("{NAME}: {message}");
    usage();
    2
}

fn input_error(path: &OsStr, error: io::Error) -> i32 {
    eprintln!(
        "{NAME}: key input is missing, unreadable, or empty: {} ({error})",
        path.to_string_lossy()
    );
    1
}

fn read_nonempty_file(path: &OsStr) -> io::Result<Vec<u8>> {
    if !fs::metadata(path)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    let contents = fs::read(path)?;
    if contents.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "file is empty"));
    }
    Ok(contents)
}

fn valid_linux_host_key(contents: &[u8]) -> bool {
    if contents.iter().filter(|byte| **byte == b'\n').count() != 1 {
        return false;
    }
    let Ok(line) = std::str::from_utf8(contents) else {
        return false;
    };
    let mut fields = line.split_whitespace();
    let Some(key_type) = fields.next() else {
        return false;
    };
    let Some(key_data) = fields.next() else {
        return false;
    };
    key_type == "ssh-ed25519"
        && key_data.len() == 68
        && key_data.starts_with("AAAAC3NzaC1lZDI1NTE5AAAAI")
        && key_data
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"+/".contains(&byte))
}

fn base64(contents: &[u8]) -> io::Result<String> {
    let mut child = Command::new("base64")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let Some(mut stdin) = child.stdin.take() else {
        return Err(io::Error::other("base64 stdin was not piped"));
    };
    stdin.write_all(contents)?;
    drop(stdin);
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(io::Error::other("base64 exited unsuccessfully"));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .chars()
        .filter(|character| !character.is_ascii_whitespace())
        .collect())
}

fn write_output(output: &Path, contents: &[u8]) -> io::Result<()> {
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if !parent.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("output directory does not exist: {}", parent.display()),
        ));
    }

    for attempt in 0..10 {
        let mut temporary_name = output.as_os_str().to_os_string();
        temporary_name.push(format!(".tmp.{}.{}", std::process::id(), attempt));
        let temporary = PathBuf::from(temporary_name);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary);
        let mut file = match file {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        let result = file
            .write_all(contents)
            .and_then(|_| fs::rename(&temporary, output));
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        return result;
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not create a unique temporary output",
    ))
}

fn tool_error(action: &str, error: io::Error) -> i32 {
    eprintln!("{NAME}: {action}: {error}");
    1
}
