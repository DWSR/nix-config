use std::env;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

pub fn run() -> Result<(), String> {
    let cli =
        env::var("SQLITE_BACKUP_CLI").map_err(|_| "SQLITE_BACKUP_CLI is required".to_owned())?;
    let clear_cli = env::var("SQLITE_BACKUP_CLI_MARKER_POLICY")
        .map_err(|_| "SQLITE_BACKUP_CLI_MARKER_POLICY is required".to_owned())?;
    let recovery_cli = env::var("SQLITE_BACKUP_CLI_RECOVERY_POLICY")
        .map_err(|_| "SQLITE_BACKUP_CLI_RECOVERY_POLICY is required".to_owned())?;
    let lower_cli = env::var("SQLITE_BACKUP_CLI_LOWER_POLICY")
        .map_err(|_| "SQLITE_BACKUP_CLI_LOWER_POLICY is required".to_owned())?;
    let invalid_cli = env::var("SQLITE_BACKUP_CLI_INVALID_POLICY")
        .map_err(|_| "SQLITE_BACKUP_CLI_INVALID_POLICY is required".to_owned())?;
    let root = env::temp_dir().join(format!("sqlite-backup-halts-{}", std::process::id()));
    if root.exists() {
        fs::remove_dir_all(&root).map_err(|error| error.to_string())?;
    }
    let bin = root.join("bin");
    let home = root.join("home");
    let state = root.join("state/sqlite-backup");
    let temp = root.join("tmp");
    fs::create_dir_all(&bin).map_err(|error| error.to_string())?;
    fs::create_dir_all(home.join("Library/LaunchAgents")).map_err(|error| error.to_string())?;
    fs::create_dir_all(&state).map_err(|error| error.to_string())?;
    fs::create_dir_all(&temp).map_err(|error| error.to_string())?;
    let executable = env::current_exe().map_err(|error| error.to_string())?;
    for tool in ["launchctl", "df", "du"] {
        symlink(&executable, bin.join(tool)).map_err(|error| error.to_string())?;
    }

    let launch_log = root.join("launchctl.log");
    let df_log = root.join("df.log");
    let du_log = root.join("du.log");
    let launch_state = root.join("launchctl-loaded");
    fs::write(&launch_state, b"").map_err(|error| error.to_string())?;
    fs::write(
        home.join("Library/LaunchAgents/dev.dwsr.sqlite-backup.litestream.fixture.plist"),
        b"",
    )
    .map_err(|error| error.to_string())?;
    let marker = state.join("pressure-fixture.json");

    let common = [
        (
            "PATH",
            format!("{}:{}", bin.display(), env::var("PATH").unwrap_or_default()),
        ),
        ("HOME", home.display().to_string()),
        ("XDG_STATE_HOME", root.join("state").display().to_string()),
        ("TMPDIR", temp.display().to_string()),
        ("LAUNCHCTL_LOG", launch_log.display().to_string()),
        ("LAUNCHCTL_STATE", launch_state.display().to_string()),
        ("DF_LOG", df_log.display().to_string()),
        ("DU_LOG", du_log.display().to_string()),
        (
            "SQLITE_BACKUP_LAUNCHCTL_BIN",
            bin.join("launchctl").display().to_string(),
        ),
        ("SQLITE_BACKUP_DF_BIN", bin.join("df").display().to_string()),
        ("SQLITE_BACKUP_DU_BIN", bin.join("du").display().to_string()),
    ];

    let output = invoke(
        &cli,
        &["stop", "fixture", "--include-archive"],
        &common,
        &[],
    )?;
    success(&output, "manual stop");
    if fs::read_to_string(state.join("halt-fixture.flag")).map_err(|error| error.to_string())?
        != "whole-pipeline"
    {
        return Err("manual stop did not persist its halt flag".to_owned());
    }
    success(
        &invoke(&cli, &["start", "fixture"], &common, &[])?,
        "manual start",
    );
    if state.join("halt-fixture.flag").exists() || !launch_state.exists() {
        return Err("manual start did not clear its halt and load the agent".to_owned());
    }
    let bootstrap_count = fs::read_to_string(&launch_log)
        .map_err(|error| error.to_string())?
        .lines()
        .filter(|line| line.starts_with("bootstrap "))
        .count();
    let idempotent_start = invoke(&cli, &["start", "fixture"], &common, &[])?;
    success(&idempotent_start, "idempotent manual start");
    contains(&idempotent_start, "already running")?;
    let after_start_count = fs::read_to_string(&launch_log)
        .map_err(|error| error.to_string())?
        .lines()
        .filter(|line| line.starts_with("bootstrap "))
        .count();
    if after_start_count != bootstrap_count {
        return Err("idempotent start bootstrapped the agent again".to_owned());
    }

    write_marker(&marker, root.join("managed").display().to_string())?;
    let pressure_before_activation = fs::read(&marker).map_err(|error| error.to_string())?;
    fs::write(state.join("halt-fixture.flag"), b"whole-pipeline")
        .map_err(|error| error.to_string())?;
    let activation_path = env::var("SQLITE_BACKUP_ACTIVATION")
        .map_err(|_| "SQLITE_BACKUP_ACTIVATION is required".to_owned())?;
    let activation = fs::read_to_string(&activation_path)
        .map_err(|error| format!("reading generated activation {activation_path}: {error}"))?;
    let old_state_home = env::var("SQLITE_BACKUP_ACTIVATION_STATE_HOME")
        .map_err(|_| "SQLITE_BACKUP_ACTIVATION_STATE_HOME is required".to_owned())?;
    let activation = activation.replace(&old_state_home, &root.join("state").display().to_string());
    let script = format!("verboseEcho() {{ :; }}\nrun() {{ \"$@\"; }}\n{activation}");
    let activation_result = Command::new("bash")
        .args(["-e", "-c", &script])
        .envs(common.iter().cloned())
        .output()
        .map_err(|error| format!("running generated activation: {error}"))?;
    success(&activation_result, "activation halt cleanup");
    if state.join("halt-fixture.flag").exists()
        || fs::read(&marker).map_err(|error| error.to_string())? != pressure_before_activation
    {
        return Err("activation cleared or modified the persistent pressure marker".to_owned());
    }
    fs::remove_file(&launch_state).map_err(|error| error.to_string())?;
    fs::write(&launch_log, b"").map_err(|error| error.to_string())?;
    let blocked = invoke(&cli, &["start", "fixture"], &common, &[])?;
    failure_contains(&blocked, "sqlite-backup clear-pressure fixture")?;
    let status = invoke(&cli, &["status", "fixture"], &common, &[])?;
    contains(&status, "replication-state: halted-disk-pressure")?;
    contains(&status, "pressure-state: halted")?;
    for trigger in ["__replicate-trigger", "__archive-trigger", "backup"] {
        let output = invoke(&cli, &[trigger, "fixture"], &common, &[])?;
        contains(&output, "disk-pressure halt")?;
        if temp.join("sqlite-backup-fixture.lock").exists() {
            return Err(format!(
                "{trigger} acquired the backup lock while pressure-halted"
            ));
        }
    }
    if fs::read_to_string(&launch_log)
        .map_err(|error| error.to_string())?
        .contains("bootstrap")
    {
        return Err("pressure-blocked start invoked launchctl".to_owned());
    }

    fs::write(&marker, br#"{"schemaVersion":1}"#).map_err(|error| error.to_string())?;
    let malformed = invoke(&clear_cli, &["clear-pressure", "fixture"], &common, &[])?;
    failure_contains(&malformed, "pressure marker is invalid")?;
    if fs::read(&marker).map_err(|error| error.to_string())? != br#"{"schemaVersion":1}"# {
        return Err("invalid-marker refusal modified the marker".to_owned());
    }
    write_marker(&marker, root.join("managed").display().to_string())?;

    let low_space = invoke(
        &clear_cli,
        &["clear-pressure", "fixture"],
        &common,
        &[("TEST_AVAILABLE_KIB", "99"), ("TEST_MANAGED_KIB", "100")],
    )?;
    failure_contains(
        &low_space,
        "filesystem available bytes 101376 below minimum 102400",
    )?;
    if !marker.is_file() {
        return Err("low-space refusal removed the marker".to_owned());
    }
    let over_budget = invoke(
        &clear_cli,
        &["clear-pressure", "fixture"],
        &common,
        &[("TEST_AVAILABLE_KIB", "100"), ("TEST_MANAGED_KIB", "101")],
    )?;
    failure_contains(
        &over_budget,
        "managed local bytes 103424 above maximum 102400",
    )?;
    if !marker.is_file() {
        return Err("over-budget refusal removed the marker".to_owned());
    }
    fs::write(&launch_log, b"").map_err(|error| error.to_string())?;
    let valid_marker = fs::read(&marker).map_err(|error| error.to_string())?;
    let invalid_markers = [
        ("missing observed bytes", br#"{"schemaVersion":1}"#.to_vec()),
        ("missing limit", serde_json::to_vec(&serde_json::json!({
            "schemaVersion": 1, "database": "fixture", "haltReason": "disk-pressure",
            "trigger": "maximum-managed-local-bytes",
            "observedBytes": {"filesystemAvailable": 101376, "managedLocal": 103424},
            "configuredLimits": {"minimumFilesystemAvailableBytes": 102400},
            "measurement": {"filesystemPath": "/", "managedPaths": ["/"]}, "timestamp": "now"
        })).unwrap()),
        ("oversized limit", serde_json::to_vec(&serde_json::json!({
            "schemaVersion": 1, "database": "fixture", "haltReason": "disk-pressure",
            "trigger": "maximum-managed-local-bytes",
            "observedBytes": {"filesystemAvailable": 101376, "managedLocal": 103424},
            "configuredLimits": {"minimumFilesystemAvailableBytes": 102400, "maximumManagedLocalBytes": 9223372036854775808u64},
            "measurement": {"filesystemPath": "/", "managedPaths": ["/"]}, "timestamp": "now"
        })).unwrap()),
    ];
    for (_label, invalid) in invalid_markers {
        fs::write(&marker, invalid).map_err(|error| error.to_string())?;
        let output = invoke(&clear_cli, &["clear-pressure", "fixture"], &common, &[])?;
        failure_contains(&output, "pressure marker is invalid")?;
        fs::write(&marker, &valid_marker).map_err(|error| error.to_string())?;
    }
    let marker_copy = root.join("valid-pressure.json");
    fs::write(&marker_copy, &valid_marker).map_err(|error| error.to_string())?;
    fs::remove_file(&marker).map_err(|error| error.to_string())?;
    symlink(&marker_copy, &marker).map_err(|error| error.to_string())?;
    let symlink_marker = invoke(&clear_cli, &["clear-pressure", "fixture"], &common, &[])?;
    failure_contains(&symlink_marker, "pressure marker is invalid")?;
    if !marker
        .symlink_metadata()
        .map_err(|error| error.to_string())?
        .file_type()
        .is_symlink()
    {
        return Err("clear-pressure removed a symlink marker".to_owned());
    }
    fs::remove_file(&marker).map_err(|error| error.to_string())?;
    fs::write(&marker, &valid_marker).map_err(|error| error.to_string())?;
    let replacement = root.join("replacement-pressure.json");
    let mut replacement_json: serde_json::Value =
        serde_json::from_slice(&valid_marker).map_err(|error| error.to_string())?;
    replacement_json["timestamp"] = serde_json::json!("2026-08-29T12:01:00Z");
    fs::write(
        &replacement,
        serde_json::to_vec(&replacement_json).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    let replacement_result = invoke(
        &clear_cli,
        &["clear-pressure", "fixture"],
        &common,
        &[
            ("TEST_DU_REPLACE_MARKER", "1"),
            ("TEST_DU_REPLACEMENT", replacement.to_str().unwrap()),
            ("TEST_PRESSURE_MARKER", marker.to_str().unwrap()),
        ],
    )?;
    if replacement_result.status.success() {
        return Err("clear-pressure removed a concurrent marker replacement".to_owned());
    }
    if fs::read(&marker).map_err(|error| error.to_string())?
        != fs::read(&replacement).map_err(|error| error.to_string())?
    {
        return Err("concurrent marker replacement was lost".to_owned());
    }
    fs::write(&marker, &valid_marker).map_err(|error| error.to_string())?;
    let inaccessible = invoke(
        &clear_cli,
        &["clear-pressure", "fixture"],
        &common,
        &[("TEST_DF_FAIL", "1")],
    )?;
    failure_contains(
        &inaccessible,
        "could not measure filesystem available bytes",
    )?;
    if fs::read(&marker).map_err(|error| error.to_string())? != valid_marker {
        return Err("measurement failure modified the marker".to_owned());
    }
    let inaccessible = invoke(
        &clear_cli,
        &["clear-pressure", "fixture"],
        &common,
        &[("TEST_DU_FAIL", "1")],
    )?;
    failure_contains(&inaccessible, "could not measure managed local bytes")?;
    let current_path_failure = invoke(
        &clear_cli,
        &["clear-pressure", "fixture"],
        &common,
        &[("TEST_DU_FAIL_PATH", "/")],
    )?;
    failure_contains(
        &current_path_failure,
        "could not measure managed local bytes",
    )?;
    let oversized_df = invoke(
        &clear_cli,
        &["clear-pressure", "fixture"],
        &common,
        &[("TEST_AVAILABLE_KIB", "999999999999999999999999")],
    )?;
    failure_contains(
        &oversized_df,
        "could not measure filesystem available bytes",
    )?;
    let oversized_du = invoke(
        &clear_cli,
        &["clear-pressure", "fixture"],
        &common,
        &[
            ("TEST_AVAILABLE_KIB", "100"),
            ("TEST_MANAGED_KIB", "999999999999999999999999"),
        ],
    )?;
    failure_contains(&oversized_du, "could not measure managed local bytes")?;
    let lower = invoke(
        &lower_cli,
        &["clear-pressure", "fixture"],
        &common,
        &[("TEST_AVAILABLE_KIB", "100"), ("TEST_MANAGED_KIB", "75")],
    )?;
    failure_contains(&lower, "managed local bytes 76800 above maximum 51200")?;
    let invalid_policy = invoke(&invalid_cli, &["clear-pressure", "fixture"], &common, &[])?;
    failure_contains(
        &invalid_policy,
        "current pressure guard configuration is missing or invalid",
    )?;
    fs::write(&df_log, b"").map_err(|error| error.to_string())?;
    fs::write(&du_log, b"").map_err(|error| error.to_string())?;
    let raised = invoke(
        &recovery_cli,
        &["clear-pressure", "fixture"],
        &common,
        &[("TEST_AVAILABLE_KIB", "100"), ("TEST_MANAGED_KIB", "150")],
    )?;
    success(&raised, "raised recovery policy");
    contains(&raised, "managed-local=153600 maximum=204800")?;
    if marker.exists()
        || fs::read_to_string(&df_log)
            .map_err(|error| error.to_string())?
            .trim()
            != "/"
        || fs::read_to_string(&du_log)
            .map_err(|error| error.to_string())?
            .lines()
            .any(|path| path != "/")
    {
        return Err(
            "clear-pressure used historical measurements or kept a healthy marker".to_owned(),
        );
    }
    write_marker(&marker, root.join("managed").display().to_string())?;
    fs::write(&launch_log, b"").map_err(|error| error.to_string())?;
    success(
        &invoke(
            &clear_cli,
            &["clear-pressure", "fixture"],
            &common,
            &[("TEST_AVAILABLE_KIB", "100"), ("TEST_MANAGED_KIB", "100")],
        )?,
        "healthy clear-pressure",
    );
    if marker.exists()
        || fs::metadata(&launch_log)
            .map_err(|error| error.to_string())?
            .len()
            != 0
    {
        return Err(
            "healthy clear did not preserve launchctl state or remove the marker".to_owned(),
        );
    }
    let status = invoke(&cli, &["status", "fixture"], &common, &[])?;
    contains(&status, "replication-state: not-running")?;
    contains(&status, "pressure-state: clear")?;
    success(
        &invoke(&cli, &["start", "fixture"], &common, &[])?,
        "post-clear start",
    );

    fs::remove_dir_all(root).map_err(|error| error.to_string())?;
    Ok(())
}

pub fn fake_tool() -> bool {
    let Some(program) = env::args_os()
        .next()
        .and_then(|path| PathBuf::from(path).file_name().map(|name| name.to_owned()))
    else {
        return false;
    };
    match program.to_string_lossy().as_ref() {
        "launchctl" => fake_launchctl(),
        "df" => fake_df(),
        "du" => fake_du(),
        "date" => fake_date(),
        "mv" => fake_mv(),
        "marker-jq" => fake_marker_jq(),
        "publish-marker-hook" => fake_hook("publish"),
        "fail-marker-hook" => fake_hook("fail"),
        "repair-marker-hook" => fake_hook("repair"),
        _ => false,
    }
}

fn fake_launchctl() -> bool {
    let args: Vec<_> = env::args().skip(1).collect();
    let log = env::var("LAUNCHCTL_LOG").unwrap_or_default();
    let _ = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .and_then(|mut file| {
            use std::io::Write;
            writeln!(file, "{}", args.join(" "))
        });
    let state = env::var("LAUNCHCTL_STATE").unwrap_or_default();
    let code = match args.first().map(String::as_str) {
        Some("list") if env::var("TEST_LAUNCHCTL_LIST_FAIL").as_deref() == Ok("1") => 1,
        Some("list") => {
            if env::var("TEST_LAUNCHCTL_WRITE_MARKER").as_deref() == Ok("1") {
                if let (Ok(from), Ok(to)) = (
                    env::var("TEST_RACE_MARKER"),
                    env::var("TEST_PRESSURE_MARKER"),
                ) {
                    let _ = fs::copy(from, to);
                }
            }
            if env::var("TEST_LAUNCHCTL_MOVE_LOCK_TO_FAILURE").as_deref() == Ok("1") {
                if let (Ok(from), Ok(to)) = (
                    env::var("TEST_PRESSURE_LOCK"),
                    env::var("TEST_PRESSURE_FAILED"),
                ) {
                    let _ = fs::rename(from, to);
                }
            }
            if Path::new(&state).exists() {
                0
            } else {
                113
            }
        }
        Some("bootout") if env::var("TEST_LAUNCHCTL_BOOTOUT_FAIL").as_deref() == Ok("1") => 1,
        Some("bootout") => {
            let _ = fs::remove_file(state);
            0
        }
        Some("bootstrap" | "kickstart") => {
            let _ = fs::write(state, b"");
            0
        }
        _ => 0,
    };
    std::process::exit(code);
}

fn fake_df() -> bool {
    if env::var("TEST_DF_FAIL").as_deref() == Ok("1") {
        std::process::exit(1);
    }
    let available = env::var("TEST_AVAILABLE_KIB").unwrap_or_else(|_| "100".to_owned());
    if let Ok(path) = env::var("DF_LOG") {
        let _ = fs::write(
            path,
            format!("{}\n", env::args().last().unwrap_or_default()),
        );
    }
    println!("Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/fixture 100000 1 {available} 1% /");
    if env::var("TEST_DF_MULTILINE").as_deref() == Ok("1") {
        println!("/dev/extra 100000 1 1 1% /extra");
    }
    std::process::exit(0);
}

fn fake_du() -> bool {
    if env::var("TEST_DU_REAL").as_deref() == Ok("1") {
        let real =
            env::var("SQLITE_BACKUP_REAL_DU_BIN").unwrap_or_else(|_| "/usr/bin/du".to_owned());
        let status = std::process::Command::new(real)
            .args(env::args_os().skip(1))
            .status();
        std::process::exit(status.map(|s| s.code().unwrap_or(1)).unwrap_or(1));
    }
    if env::var("TEST_DU_FAIL").as_deref() == Ok("1") {
        std::process::exit(1);
    }
    let path = env::args().last().unwrap_or_default();
    if env::var("TEST_DU_FAIL_PATH").as_deref() == Ok(path.as_str()) {
        eprintln!("du: {path}: Permission denied");
        std::process::exit(1);
    }
    if let (Ok(started), Ok(release)) = (
        env::var("TEST_DU_BLOCK_STARTED"),
        env::var("TEST_DU_BLOCK_RELEASE"),
    ) {
        let _ = fs::write(started, b"");
        while !Path::new(&release).exists() {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    if env::var("TEST_DU_REPLACE_MARKER").as_deref() == Ok("1") {
        if let (Ok(replacement), Ok(marker)) = (
            env::var("TEST_DU_REPLACEMENT"),
            env::var("TEST_PRESSURE_MARKER"),
        ) {
            let _ = fs::copy(replacement, marker);
        }
    }
    let bytes = env::var("TEST_MANAGED_KIB").unwrap_or_else(|_| "100".to_owned());
    if let Ok(log) = env::var("DU_LOG") {
        use std::io::Write;
        if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(log) {
            let _ = writeln!(file, "{path}");
        }
    }
    println!("{bytes}\t{path}");
    if env::var("TEST_DU_MULTILINE").as_deref() == Ok("1") {
        println!("1\tunexpected-extra-line");
    }
    std::process::exit(0);
}

fn fake_date() -> bool {
    if env::var("TEST_DATE_FAIL").as_deref() == Ok("1") {
        std::process::exit(1);
    }
    if env::var("TEST_DATE_EMPTY").as_deref() != Ok("1") {
        if env::var("TEST_DATE_WRITE_MARKER").as_deref() == Ok("1") {
            if let (Ok(from), Ok(to)) = (
                env::var("TEST_RACE_MARKER"),
                env::var("TEST_PRESSURE_MARKER"),
            ) {
                let _ = fs::copy(from, to);
            }
        }
        println!("2026-08-29T12:34:56Z");
    }
    std::process::exit(0);
}

fn fake_mv() -> bool {
    if env::var("TEST_MV_FAIL").as_deref() == Ok("1") {
        std::process::exit(1);
    }
    let real = env::var("SQLITE_BACKUP_REAL_MV_BIN").unwrap_or_else(|_| "/bin/mv".to_owned());
    let status = std::process::Command::new(real)
        .args(env::args_os().skip(1))
        .status();
    std::process::exit(status.map(|s| s.code().unwrap_or(1)).unwrap_or(1));
}

fn fake_marker_jq() -> bool {
    if env::var("TEST_MARKER_CONFIG_JQ_FAIL").as_deref() == Ok("1") {
        std::process::exit(1);
    }
    let real = env::var("SQLITE_BACKUP_REAL_JQ_BIN").unwrap_or_else(|_| "/usr/bin/jq".to_owned());
    let status = std::process::Command::new(real)
        .args(env::args_os().skip(1))
        .status();
    std::process::exit(status.map(|s| s.code().unwrap_or(1)).unwrap_or(1));
}

fn fake_hook(mode: &str) -> bool {
    let marker = env::var("TEST_PRESSURE_MARKER").unwrap_or_default();
    let lock = env::var("TEST_PRESSURE_LOCK").unwrap_or_default();
    let failed = env::var("TEST_PRESSURE_FAILED").unwrap_or_default();
    match mode {
        "publish" => {
            let _ = fs::write(marker, b"{}");
            let _ = fs::remove_dir(lock);
        }
        "fail" => {
            let _ = fs::create_dir_all(&lock);
            let _ = fs::rename(lock, failed);
        }
        "repair" => {
            let _ = fs::write(marker, b"{}");
            let _ = fs::remove_dir(failed);
        }
        _ => {}
    }
    std::process::exit(0);
}

fn invoke(
    cli: &str,
    args: &[&str],
    common: &[(&str, String)],
    overrides: &[(&str, &str)],
) -> Result<Output, String> {
    let mut command = Command::new(cli);
    command
        .args(args)
        .envs(common.iter().cloned())
        .envs(overrides.iter().copied());
    command
        .output()
        .map_err(|error| format!("running {cli} {}: {error}", args.join(" ")))
}

fn success(output: &Output, label: &str) {
    assert!(
        output.status.success(),
        "{label}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn failure_contains(output: &Output, expected: &str) -> Result<(), String> {
    if output.status.success() {
        return Err(format!("expected failure containing {expected}"));
    }
    contains(output, expected)
}

fn contains(output: &Output, expected: &str) -> Result<(), String> {
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if !text.contains(expected) {
        return Err(format!("expected '{expected}' in output: {text}"));
    }
    Ok(())
}

fn write_marker(path: &Path, managed_path: String) -> Result<(), String> {
    let marker = serde_json::json!({
        "schemaVersion": 1, "database": "fixture", "haltReason": "disk-pressure",
        "trigger": "maximum-managed-local-bytes",
        "observedBytes": {"filesystemAvailable": 101376, "managedLocal": 103424},
        "configuredLimits": {"minimumFilesystemAvailableBytes": 102400, "maximumManagedLocalBytes": 102400},
        "measurement": {"filesystemPath": "/", "managedPaths": [managed_path]},
        "timestamp": "2026-08-29T12:00:00Z"
    });
    fs::write(
        path,
        serde_json::to_vec_pretty(&marker).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())
}
