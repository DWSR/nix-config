use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const HELP: &str = "\
cc-sdd-init: materialise .kiro/settings/ for spec-driven development.

The kiro-* OpenCode skills are installed globally on this host and
always available. This helper only materialises the project-local
templates that those skills reference when generating spec
artifacts (requirements.md, design.md, tasks.md, etc).

Run once per project, then commit .kiro/ (or .gitignore it for solo
work). Steering documents are NOT bootstrapped here; they are
created on demand by /kiro-steering.

Usage:
  cc-sdd-init [--force]

Options:
  --force, -f    Overwrite an existing .kiro/settings/ tree
  --help, -h     Show this message
";

#[derive(Debug)]
struct Failure {
    stderr: String,
    code: i32,
}

impl Failure {
    fn new(stderr: impl Into<String>, code: i32) -> Self {
        Self {
            stderr: stderr.into(),
            code,
        }
    }
}

pub fn run(args: impl IntoIterator<Item = OsString>) -> i32 {
    let mut force = false;
    let mut help = false;
    for arg in args.into_iter().skip(2) {
        match arg.to_string_lossy().as_ref() {
            "--force" | "-f" => force = true,
            "--help" | "-h" => help = true,
            other => {
                eprint!("cc-sdd-init: unknown option: {other}\nrun cc-sdd-init --help for usage\n");
                return 2;
            }
        }
    }
    if help {
        print!("{HELP}");
        return 0;
    }
    match materialise(force) {
        Ok(()) => 0,
        Err(failure) => {
            eprint!("{}", failure.stderr);
            failure.code
        }
    }
}

fn materialise(force: bool) -> Result<(), Failure> {
    let cwd = std::env::current_dir().map_err(|error| {
        Failure::new(
            format!("cc-sdd-init: error: cannot determine cwd: {error}\n"),
            1,
        )
    })?;
    if !cwd.join(".git").exists()
        && !cwd.join("flake.nix").exists()
        && !cwd.join("package.json").exists()
    {
        eprint!(
            "cc-sdd-init: warning: cwd does not look like a project root\n  (no .git, flake.nix, or package.json found)\n"
        );
    }

    let dest = Path::new(".kiro/settings");
    if dest.exists() && !force {
        return Err(Failure::new(
            "cc-sdd-init: error: .kiro/settings already exists\n  pass --force to overwrite, or remove the directory first\n",
            1,
        ));
    }

    let skills = std::env::var_os("CC_SDD_SKILLS")
        .ok_or_else(|| Failure::new("cc-sdd-init: error: CC_SDD_SKILLS is not configured\n", 1))?;
    let version = std::env::var("CC_SDD_VERSION").unwrap_or_else(|_| "unknown".to_owned());
    let source = Path::new(&skills).join("kiro-settings");

    fs::create_dir_all(".kiro").map_err(|error| io_failure("create .kiro", error))?;
    if dest.exists() {
        fs::remove_dir_all(dest)
            .map_err(|error| io_failure("remove existing .kiro/settings", error))?;
    }
    copy_tree(&source, dest).map_err(|error| io_failure("copy templates", error))?;
    make_writable(dest).map_err(|error| io_failure("make templates writable", error))?;

    println!("cc-sdd-init: materialised .kiro/settings from cc-sdd v{version}");
    println!();
    println!("Next steps:");
    println!("  1. Restart any running OpenCode session (skills are cached)");
    println!("  2. Run /kiro-discovery <idea> to scope the work, or");
    println!("     /kiro-spec-init <feature> to start a single spec");
    println!("  3. Run /kiro-steering when you are ready to capture");
    println!("     project-wide steering documents");
    Ok(())
}

fn io_failure(action: &str, error: io::Error) -> Failure {
    Failure::new(
        format!("cc-sdd-init: error: could not {action}: {error}\n"),
        1,
    )
}

fn copy_tree(source: &Path, destination: &Path) -> io::Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let source_path = entry.path();
        let destination_path = destination.join(entry.file_name());
        let metadata = fs::metadata(&source_path)?;
        if metadata.is_dir() {
            copy_tree(&source_path, &destination_path)?;
        } else {
            fs::copy(&source_path, &destination_path)?;
        }
    }
    Ok(())
}

fn make_writable(path: &Path) -> io::Result<()> {
    let metadata = fs::metadata(path)?;
    if metadata.is_dir() {
        for entry in fs::read_dir(path)? {
            make_writable(&entry?.path())?;
        }
    }
    let mut permissions = metadata.permissions();
    permissions.set_mode(permissions.mode() | 0o200);
    fs::set_permissions(path, permissions)
}
