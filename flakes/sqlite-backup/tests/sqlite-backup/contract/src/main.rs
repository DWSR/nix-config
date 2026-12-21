use serde_json::Value;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

mod persistent_halts;
mod pressure_guard;

fn main() {
    if persistent_halts::fake_tool() {
        return;
    }
    let command = env::args().nth(1);
    let persistent = command.as_deref() == Some("persistent-halts");
    let pressure = command.as_deref() == Some("pressure-guard");
    let result = if persistent {
        persistent_halts::run()
    } else if pressure {
        pressure_guard::run()
    } else {
        run()
    };
    if let Err(error) = result {
        let test = if persistent {
            "persistent emergency halt"
        } else if pressure {
            "disk-pressure guard"
        } else {
            "local Google Drive destination"
        };
        eprintln!("sqlite-backup {test} test failed: {error}");
        std::process::exit(1);
    }
    if persistent {
        println!("sqlite-backup persistent emergency halt tests passed");
    } else if pressure {
        println!("sqlite-backup disk-pressure guard tests passed");
    } else {
        println!("sqlite-backup local Google Drive destination test passed");
    }
}

fn run() -> Result<(), String> {
    let render_path = env::var("SQLITE_BACKUP_LOCAL_RENDER")
        .map_err(|_| "SQLITE_BACKUP_LOCAL_RENDER is required".to_owned())?;
    let cli = env::var("SQLITE_BACKUP_LOCAL_CLI")
        .map_err(|_| "SQLITE_BACKUP_LOCAL_CLI is required".to_owned())?;
    let render: Value = read_json(&render_path)?;
    let manifest_path = string_at(&render, &["manifestPath"])?;
    let local_root = string_at(&render, &["localGoogleDriveRoot"])?;
    let manifest: Value = read_json(manifest_path)?;

    let agent_names = render["agentNames"]
        .as_array()
        .ok_or("agentNames must be an array")?;
    if agent_names.len() != 4
        || !agent_names
            .iter()
            .any(|name| name == "sqlite-backup-guard-fixture")
    {
        return Err("rendered agent inventory is missing the fixture pressure guard".to_owned());
    }
    let database = manifest["databases"]
        .as_array()
        .and_then(|databases| (databases.len() == 1).then(|| &databases[0]))
        .ok_or("local manifest must declare exactly one database")?;
    if manifest["rcloneConfigDestinations"] != serde_json::json!({})
        || manifest["rcloneDestinations"][":local"]["type"] != "local"
        || database["name"] != "fixture"
        || database["remote"] != ":local"
        || database["remotePath"] != local_root
        || !database["pressureGuard"]["managedPaths"]
            .as_array()
            .is_some_and(|paths| {
                paths
                    .iter()
                    .any(|path| path == &format!("{local_root}/fixture"))
            })
    {
        return Err(
            "local destination manifest does not match the rendered declaration".to_owned(),
        );
    }

    let target = command(&cli, &["__destination-target", "fixture"])?;
    let target = String::from_utf8_lossy(&target.stdout).trim().to_owned();
    let expected = format!(":local:{local_root}/fixture");
    if target != expected {
        return Err(format!("local destination target mismatch: {target}"));
    }

    let temp = env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join(format!("sqlite-backup-local-{}", std::process::id()));
    if temp.exists() {
        fs::remove_dir_all(&temp)
            .map_err(|error| format!("cleaning {}: {error}", temp.display()))?;
    }
    let cache = temp.join("cache");
    let home = temp.join("home");
    let source = temp.join("source-data");
    let drive_root = temp.join("Google Drive/My Drive/sqlite-backup");
    let source_repo = temp.join("source-repo");
    fs::create_dir_all(&source).map_err(|error| error.to_string())?;
    fs::create_dir_all(&cache).map_err(|error| error.to_string())?;
    fs::create_dir_all(&home).map_err(|error| error.to_string())?;
    fs::write(source.join("payload"), b"fixture").map_err(|error| error.to_string())?;
    fs::write(temp.join("rclone.conf"), b"").map_err(|error| error.to_string())?;

    let remote = format!("rclone::local:{}/fixture", drive_root.display());
    let source_repo_str = source_repo.to_string_lossy().into_owned();
    env::set_var("HOME", home);
    env::set_var("XDG_CACHE_HOME", cache);
    env::set_var("RCLONE_CONFIG", temp.join("rclone.conf"));
    command("restic", &["-r", &source_repo_str, "init"])?;
    command(
        "restic",
        &["-r", &source_repo_str, "backup", &source.to_string_lossy()],
    )?;
    command(
        "restic",
        &[
            "init",
            "--copy-chunker-params",
            "--from-repo",
            &source_repo_str,
            "--repo",
            &remote,
        ],
    )?;
    command(
        "restic",
        &["copy", "--from-repo", &source_repo_str, "--repo", &remote],
    )?;
    let snapshots = command("restic", &["-r", &remote, "snapshots", "--json"])?;
    let snapshots: Value = serde_json::from_slice(&snapshots.stdout)
        .map_err(|error| format!("invalid snapshots response: {error}"))?;
    if snapshots.as_array().map_or(0, Vec::len) != 1 {
        return Err("destination repository should contain exactly one snapshot".to_owned());
    }
    if !drive_root.join("fixture").is_dir() {
        return Err(
            "synthetic local backend did not create the Drive-folder repository".to_owned(),
        );
    }
    fs::remove_dir_all(&temp).map_err(|error| format!("removing {}: {error}", temp.display()))?;
    Ok(())
}

fn read_json(path: &str) -> Result<Value, String> {
    let contents = fs::read(path).map_err(|error| format!("reading {path}: {error}"))?;
    serde_json::from_slice(&contents).map_err(|error| format!("parsing {path}: {error}"))
}

fn string_at<'a>(value: &'a Value, path: &[&str]) -> Result<&'a str, String> {
    path.iter()
        .try_fold(value, |current, key| {
            current
                .get(*key)
                .ok_or_else(|| format!("missing field {}", path.join(".")))
        })?
        .as_str()
        .ok_or_else(|| format!("field {} must be a string", path.join(".")))
}

fn command(program: &str, args: &[&str]) -> Result<Output, String> {
    let output = Command::new(program)
        .args(args)
        .env("RESTIC_PASSWORD", "fixture-password")
        .env("RESTIC_FROM_PASSWORD", "fixture-password")
        .env(
            "RCLONE_CONFIG",
            env::var("RCLONE_CONFIG").unwrap_or_default(),
        )
        .output()
        .map_err(|error| format!("running {program}: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "{program} {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(output)
}
