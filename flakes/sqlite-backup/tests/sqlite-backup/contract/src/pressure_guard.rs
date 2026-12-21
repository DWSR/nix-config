use serde_json::Value;
use std::env;
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;
use std::process::{Command, Output};

pub fn run() -> Result<(), String> {
    let cli = required("SQLITE_BACKUP_CLI")?;
    let render: Value = read_json(&required("SQLITE_BACKUP_RENDER")?)?;
    let manifest: Value = read_json(string_at(&render, &["manifestPath"])?)?;
    validate_render(&render, &manifest)?;

    let root = env::temp_dir().join(format!("sqlite-pressure-{}", std::process::id()));
    if root.exists() {
        fs::remove_dir_all(&root).map_err(|error| error.to_string())?;
    }
    let bin = root.join("bin");
    let home = root.join("home");
    let temp = root.join("tmp");
    let state = root.join("state/sqlite-backup");
    fs::create_dir_all(&bin).map_err(|error| error.to_string())?;
    fs::create_dir_all(home.join("Library/LaunchAgents")).map_err(|error| error.to_string())?;
    fs::create_dir_all(&temp).map_err(|error| error.to_string())?;
    fs::create_dir_all(&state).map_err(|error| error.to_string())?;
    let executable = env::current_exe().map_err(|error| error.to_string())?;
    for tool in [
        "launchctl",
        "df",
        "du",
        "date",
        "mv",
        "marker-jq",
        "publish-marker-hook",
        "fail-marker-hook",
        "repair-marker-hook",
    ] {
        symlink(&executable, bin.join(tool)).map_err(|error| error.to_string())?;
    }
    let launch_log = root.join("launchctl.log");
    let launch_state = root.join("launchctl-loaded");
    let du_log = root.join("du.log");
    fs::write(&launch_log, b"").map_err(|error| error.to_string())?;
    fs::write(&du_log, b"").map_err(|error| error.to_string())?;
    fs::write(&launch_state, b"").map_err(|error| error.to_string())?;
    let marker = state.join("pressure-fixture.json");
    let failed = state.join("pressure-fixture.failed");
    let pressure_lock = state.join("pressure-fixture.lock");
    let marker_path = marker.display().to_string();
    let failed_path = failed.display().to_string();
    let pressure_lock_path = pressure_lock.display().to_string();
    let fail_hook_path = bin.join("fail-marker-hook").display().to_string();
    let repair_hook_path = bin.join("repair-marker-hook").display().to_string();
    let publish_hook_path = bin.join("publish-marker-hook").display().to_string();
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
        ("DU_LOG", du_log.display().to_string()),
        ("TEST_MANAGED_KIB", "1".to_owned()),
        (
            "SQLITE_BACKUP_REAL_DU_BIN",
            required("SQLITE_BACKUP_REAL_DU_BIN")?,
        ),
        (
            "SQLITE_BACKUP_LAUNCHCTL_BIN",
            bin.join("launchctl").display().to_string(),
        ),
        ("SQLITE_BACKUP_DF_BIN", bin.join("df").display().to_string()),
        ("SQLITE_BACKUP_DU_BIN", bin.join("du").display().to_string()),
        (
            "SQLITE_BACKUP_DATE_BIN",
            bin.join("date").display().to_string(),
        ),
        (
            "SQLITE_BACKUP_MARKER_MV_BIN",
            bin.join("mv").display().to_string(),
        ),
        (
            "SQLITE_BACKUP_MARKER_JQ_BIN",
            bin.join("marker-jq").display().to_string(),
        ),
        (
            "SQLITE_BACKUP_REAL_MV_BIN",
            required("SQLITE_BACKUP_REAL_MV_BIN")?,
        ),
        (
            "SQLITE_BACKUP_REAL_JQ_BIN",
            required("SQLITE_BACKUP_REAL_JQ_BIN")?,
        ),
    ];

    let output = invoke(&cli, &["__pressure-guard", "fixture"], &common, &[])?;
    success(&output, "healthy pressure guard")?;
    if marker.exists() || !launch_state.exists() {
        return Err("healthy pressure guard changed marker or launchctl state".to_owned());
    }
    if fs::read_to_string(&du_log)
        .map_err(|error| error.to_string())?
        .lines()
        .count()
        != 3
    {
        return Err("guard did not measure exactly three managed paths".to_owned());
    }
    contains(&output, "filesystem-available=102400 minimum=102400")?;
    contains(&output, "managed-local=3072 maximum=3072")?;

    reset(&marker, &launch_log, &du_log, &launch_state)?;
    let backup_lock = temp.join("sqlite-backup-fixture.lock");
    fs::create_dir(&backup_lock).map_err(|error| error.to_string())?;
    let mut guard = Command::new(&cli)
        .args(["__pressure-guard", "fixture"])
        .envs(common.iter().cloned())
        .spawn()
        .map_err(|error| format!("starting concurrent guard: {error}"))?;
    let mut appeared = false;
    for _ in 0..200 {
        if pressure_lock.is_dir() {
            appeared = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    if !appeared {
        let _ = fs::remove_dir_all(&backup_lock);
        let _ = guard.kill();
        return Err(
            "guard did not hold the pressure gate while waiting for backup lock".to_owned(),
        );
    }
    let status = invoke(&cli, &["status", "fixture"], &common, &[])?;
    contains(&status, "replication-state: running")?;
    contains(&status, "pressure-state: transition-active")?;
    let blocked_start = invoke(&cli, &["start", "fixture"], &common, &[])?;
    failure_contains(&blocked_start, "pressure transition active")?;
    let blocked_tier = invoke(
        &cli,
        &["__archive-trigger", "fixture"],
        &common,
        &[("SQLITE_BACKUP_LOCK_RETRY_ATTEMPTS", "1")],
    )?;
    if blocked_tier.status.success() {
        return Err("tier succeeded while pressure guard was waiting".to_owned());
    }
    fs::remove_dir_all(&backup_lock).map_err(|error| error.to_string())?;
    let output = guard
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    success(&output, "concurrent guard")?;
    if pressure_lock.exists() || backup_lock.exists() {
        return Err("guard completion leaked a pressure or backup lock".to_owned());
    }

    reset(&marker, &launch_log, &du_log, &launch_state)?;
    let healthy_tier_failure = invoke(&cli, &["__archive-trigger", "fixture"], &common, &[])?;
    if healthy_tier_failure.status.success()
        || pressure_lock.exists()
        || temp.join("sqlite-backup-fixture.lock").exists()
    {
        return Err("healthy tier failure leaked a pressure or backup lock".to_owned());
    }

    let bad_log_parent = root.join("not-a-directory");
    fs::write(&bad_log_parent, b"").map_err(|error| error.to_string())?;
    fs::write(&marker, b"{}").map_err(|error| error.to_string())?;
    let bad_log_path = bad_log_parent.join("Logs").to_string_lossy().into_owned();
    let start_log_failure = invoke(
        &cli,
        &["start", "fixture"],
        &common,
        &[("SQLITE_BACKUP_LOG_DIR", &bad_log_path)],
    )?;
    failure_contains(&start_log_failure, "sqlite-backup clear-pressure fixture")?;
    reset(&marker, &launch_log, &du_log, &launch_state)?;
    let log_failure = invoke(
        &cli,
        &["__archive-trigger", "fixture"],
        &common,
        &[
            ("TEST_AVAILABLE_KIB", "99"),
            ("SQLITE_BACKUP_LOG_DIR", &bad_log_path),
        ],
    )?;
    if !marker.exists() || launch_state.exists() || temp.join("sqlite-backup-fixture.lock").exists()
    {
        return Err("unusable log path bypassed pressure enforcement".to_owned());
    }
    contains(&log_failure, "minimum-filesystem-available-bytes")?;
    reset(&marker, &launch_log, &du_log, &launch_state)?;
    let scheduled = invoke(
        &cli,
        &["__archive-trigger", "fixture"],
        &common,
        &[("TEST_AVAILABLE_KIB", "99")],
    )?;
    success(&scheduled, "scheduled pressure preflight")?;
    if !marker.exists() || launch_state.exists() || temp.join("sqlite-backup-fixture.lock").exists()
    {
        return Err("scheduled work passed pressure preflight before halting".to_owned());
    }

    let marker_cases = [
        (
            "99",
            "1",
            "minimum-filesystem-available-bytes",
            101376,
            3072,
        ),
        ("101", "2", "maximum-managed-local-bytes", 103424, 6144),
    ];
    let other_marker = state.join("pressure-other.json");
    fs::write(&other_marker, b"unrelated").map_err(|error| error.to_string())?;
    for (available, managed, trigger, observed_available, observed_managed) in marker_cases {
        reset(&marker, &launch_log, &du_log, &launch_state)?;
        let output = invoke(
            &cli,
            &["__pressure-guard", "fixture"],
            &common,
            &[
                ("TEST_AVAILABLE_KIB", available),
                ("TEST_MANAGED_KIB", managed),
            ],
        )?;
        success(&output, "threshold guard")?;
        let json: Value = read_json(&marker)?;
        if json["trigger"] != trigger
            || json["observedBytes"]["filesystemAvailable"] != observed_available
            || json["observedBytes"]["managedLocal"] != observed_managed
        {
            return Err(format!(
                "threshold marker has incorrect observations: {json}"
            ));
        }
        if launch_state.exists() {
            return Err("threshold violation did not unload Litestream".to_owned());
        }
        if trigger == "minimum-filesystem-available-bytes" {
            let mode = fs::metadata(&marker)
                .map_err(|error| error.to_string())?
                .permissions()
                .mode()
                & 0o777;
            let other = fs::read_to_string(&other_marker).map_err(|error| error.to_string())?;
            if json["schemaVersion"] != 1
                || json["database"] != "fixture"
                || json["haltReason"] != "disk-pressure"
                || json["timestamp"] != "2026-08-29T12:34:56Z"
                || json["measurement"]["filesystemPath"] != "/"
                || json["measurement"]["managedPaths"]
                    .as_array()
                    .map_or(0, Vec::len)
                    != 4
                || mode != 0o600
                || other != "unrelated"
            {
                return Err(format!(
                    "pressure marker metadata differs (mode={mode:o} other={other:?} json={json})"
                ));
            }
            let unloads = fs::read_to_string(&launch_log)
                .map_err(|error| error.to_string())?
                .lines()
                .filter(|line| line.starts_with("bootout "))
                .count();
            if unloads != 1 {
                return Err("guard did not unload exactly one Litestream label".to_owned());
            }
        }
    }

    reset(&marker, &launch_log, &du_log, &launch_state)?;
    let plus_one = invoke(
        &cli,
        &["__pressure-guard", "fixture"],
        &common,
        &[("TEST_AVAILABLE_KIB", "101")],
    )?;
    success(&plus_one, "one KiB above free-space floor")?;
    if marker.exists() || !launch_state.exists() {
        return Err("one KiB above the free-space floor was treated as pressure".to_owned());
    }

    for (cli_key, trigger, minimum, maximum) in [
        (
            "SQLITE_BACKUP_CLI_BELOW_BOUNDARY",
            "minimum-filesystem-available-bytes",
            102401,
            3073,
        ),
        (
            "SQLITE_BACKUP_CLI_ABOVE_BOUNDARY",
            "maximum-managed-local-bytes",
            102399,
            3071,
        ),
    ] {
        reset(&marker, &launch_log, &du_log, &launch_state)?;
        let boundary_cli = required(cli_key)?;
        let output = invoke(
            &boundary_cli,
            &["__pressure-guard", "fixture"],
            &common,
            &[],
        )?;
        success(&output, "one-byte boundary guard")?;
        let json: Value = read_json(&marker)?;
        if json["trigger"] != trigger
            || json["observedBytes"]["filesystemAvailable"] != 102400
            || json["observedBytes"]["managedLocal"] != 3072
            || json["configuredLimits"]["minimumFilesystemAvailableBytes"] != minimum
            || json["configuredLimits"]["maximumManagedLocalBytes"] != maximum
        {
            return Err(format!("one-byte boundary marker mismatch: {json}"));
        }
    }

    for (override_name, output_text, expected) in [
        ("TEST_DF_FAIL", "1", "filesystem measurement failed"),
        ("TEST_DU_FAIL", "1", "managed-byte measurement failed"),
    ] {
        reset(&marker, &launch_log, &du_log, &launch_state)?;
        let result = invoke(
            &cli,
            &["__pressure-guard", "fixture"],
            &common,
            &[("TEST_AVAILABLE_KIB", "99"), (override_name, output_text)],
        )?;
        failure_contains(&result, expected)?;
        let json: Value = read_json(&marker)?;
        if json["trigger"] != "measurement-error" || launch_state.exists() {
            return Err("measurement error did not persist and unload".to_owned());
        }
    }

    for (override_name, expected) in [
        ("TEST_DF_MULTILINE", "filesystem measurement failed"),
        ("TEST_DU_MULTILINE", "managed-byte measurement failed"),
    ] {
        reset(&marker, &launch_log, &du_log, &launch_state)?;
        let result = invoke(
            &cli,
            &["__pressure-guard", "fixture"],
            &common,
            &[("TEST_AVAILABLE_KIB", "99"), (override_name, "1")],
        )?;
        failure_contains(&result, expected)?;
        let json: Value = read_json(&marker)?;
        if json["trigger"] != "measurement-error" {
            return Err("malformed measurement did not persist a marker".to_owned());
        }
    }

    reset(&marker, &launch_log, &du_log, &launch_state)?;
    let write_failure = invoke(
        &cli,
        &["__pressure-guard", "fixture"],
        &common,
        &[("TEST_AVAILABLE_KIB", "99"), ("TEST_MV_FAIL", "1")],
    )?;
    failure_contains(&write_failure, "could not persist marker")?;
    if marker.exists() || !failed.is_dir() {
        return Err("failed atomic marker write did not preserve a blocking sentinel".to_owned());
    }
    let blocked_start = invoke(&cli, &["start", "fixture"], &common, &[])?;
    failure_contains(&blocked_start, "sqlite-backup clear-pressure fixture")?;
    let unhealthy_repair = invoke(
        &cli,
        &["clear-pressure", "fixture"],
        &common,
        &[("TEST_AVAILABLE_KIB", "99")],
    )?;
    if unhealthy_repair.status.success() || !marker.is_file() || failed.exists() {
        return Err("unhealthy repair did not preserve a durable pressure marker".to_owned());
    }
    let healthy_repair = invoke(
        &cli,
        &["clear-pressure", "fixture"],
        &common,
        &[("TEST_AVAILABLE_KIB", "100")],
    )?;
    success(&healthy_repair, "healthy pressure repair")?;
    if marker.exists() {
        return Err("healthy repair did not clear the pressure marker".to_owned());
    }

    for override_name in [
        "TEST_DATE_EMPTY",
        "TEST_DATE_FAIL",
        "TEST_MARKER_CONFIG_JQ_FAIL",
    ] {
        reset(&marker, &launch_log, &du_log, &launch_state)?;
        let output = invoke(
            &cli,
            &["__pressure-guard", "fixture"],
            &common,
            &[("TEST_AVAILABLE_KIB", "99"), (override_name, "1")],
        )?;
        if output.status.success() || !failed.is_dir() || marker.exists() {
            return Err(format!(
                "{override_name} did not leave a fail-closed sentinel"
            ));
        }
        fs::write(&launch_log, b"").map_err(|error| error.to_string())?;
        let blocked_start = invoke(&cli, &["start", "fixture"], &common, &[])?;
        failure_contains(&blocked_start, "sqlite-backup clear-pressure fixture")?;
        if fs::metadata(&launch_log)
            .map_err(|error| error.to_string())?
            .len()
            != 0
        {
            return Err(format!("{override_name} allowed start to invoke launchctl"));
        }
    }

    let race_marker = root.join("race-marker.json");
    let race_marker_path = race_marker.display().to_string();
    fs::write(
        &race_marker,
        serde_json::to_vec(&serde_json::json!({
            "schemaVersion": 1, "database": "fixture", "haltReason": "disk-pressure",
            "trigger": "minimum-filesystem-available-bytes",
            "observedBytes": {"filesystemAvailable": 101376, "managedLocal": 3072},
            "configuredLimits": {"minimumFilesystemAvailableBytes": 102400, "maximumManagedLocalBytes": 3072},
            "measurement": {"filesystemPath": "/", "managedPaths": ["/"]}, "timestamp": "now"
        })).map_err(|error| error.to_string())?,
    ).map_err(|error| error.to_string())?;
    reset(&marker, &launch_log, &du_log, &launch_state)?;
    let unload_failure = invoke(
        &cli,
        &["__pressure-guard", "fixture"],
        &common,
        &[
            ("TEST_AVAILABLE_KIB", "99"),
            ("TEST_LAUNCHCTL_BOOTOUT_FAIL", "1"),
        ],
    )?;
    failure_contains(&unload_failure, "could not unload Litestream")?;
    if !marker.exists() || !launch_state.exists() {
        return Err("launchctl failure did not keep the marker and loaded state".to_owned());
    }
    reset(&marker, &launch_log, &du_log, &launch_state)?;
    let launchctl_all_fail = invoke(
        &cli,
        &["__pressure-guard", "fixture"],
        &common,
        &[
            ("TEST_AVAILABLE_KIB", "99"),
            ("TEST_LAUNCHCTL_BOOTOUT_FAIL", "1"),
            ("TEST_LAUNCHCTL_LIST_FAIL", "1"),
        ],
    )?;
    failure_contains(&launchctl_all_fail, "could not unload Litestream")?;
    if !marker.exists() || !launch_state.exists() {
        return Err("launchctl list and bootout failure lost durable halt".to_owned());
    }
    reset(&marker, &launch_log, &du_log, &launch_state)?;
    let inaccessible = invoke(
        &cli,
        &["__pressure-guard", "fixture"],
        &common,
        &[("TEST_DU_FAIL_PATH", "/var")],
    )?;
    failure_contains(&inaccessible, "managed path /var")?;
    failure_contains(&inaccessible, "Permission denied")?;
    if !marker.exists() || launch_state.exists() {
        return Err("inaccessible managed path did not persist a halt and unload".to_owned());
    }

    reset(&marker, &launch_log, &du_log, &launch_state)?;
    for tier in ["__archive-trigger", "__replicate-trigger", "backup"] {
        reset(&marker, &launch_log, &du_log, &launch_state)?;
        let output = invoke(
            &cli,
            &[tier, "fixture"],
            &common,
            &[
                ("TEST_PRESSURE_LOCK", &pressure_lock_path),
                ("TEST_PRESSURE_FAILED", &failed_path),
                ("SQLITE_BACKUP_TIER_PRESSURE_PROBE_HOOK", &fail_hook_path),
            ],
        )?;
        contains(&output, "disk-pressure halt")?;
        if !failed.is_dir() || temp.join("sqlite-backup-fixture.lock").exists() {
            return Err(format!("{tier} did not fail closed after sentinel race"));
        }
    }

    reset(&marker, &launch_log, &du_log, &launch_state)?;
    fs::create_dir(&pressure_lock).map_err(|error| error.to_string())?;
    let status_race = invoke(
        &cli,
        &["status", "fixture"],
        &common,
        &[
            ("TEST_PRESSURE_LOCK", &pressure_lock_path),
            ("TEST_PRESSURE_FAILED", &failed_path),
            ("TEST_LAUNCHCTL_MOVE_LOCK_TO_FAILURE", "1"),
        ],
    )?;
    contains(&status_race, "pressure-state: transition-active")?;
    let status_after_race = invoke(&cli, &["status", "fixture"], &common, &[])?;
    contains(
        &status_after_race,
        "replication-state: halted-disk-pressure",
    )?;
    contains(&status_after_race, "pressure-state: halted")?;

    reset(&marker, &launch_log, &du_log, &launch_state)?;
    fs::create_dir_all(&pressure_lock).map_err(|error| error.to_string())?;
    fs::create_dir_all(&failed).map_err(|error| error.to_string())?;
    let repaired_status = invoke(
        &cli,
        &["status", "fixture"],
        &common,
        &[
            ("TEST_PRESSURE_MARKER", &marker_path),
            ("TEST_PRESSURE_FAILED", &failed_path),
            (
                "SQLITE_BACKUP_DURABLE_PRESSURE_PROBE_HOOK",
                &repair_hook_path,
            ),
        ],
    )?;
    contains(&repaired_status, "replication-state: halted-disk-pressure")?;
    contains(&repaired_status, "pressure-state: halted")?;

    reset(&marker, &launch_log, &du_log, &launch_state)?;
    fs::create_dir(&pressure_lock).map_err(|error| error.to_string())?;
    let published_status = invoke(
        &cli,
        &["status", "fixture"],
        &common,
        &[
            ("TEST_PRESSURE_MARKER", &marker_path),
            ("TEST_PRESSURE_LOCK", &pressure_lock_path),
            (
                "SQLITE_BACKUP_PRESSURE_STATE_PROBE_HOOK",
                &publish_hook_path,
            ),
        ],
    )?;
    contains(&published_status, "replication-state: halted-disk-pressure")?;
    contains(&published_status, "pressure-state: halted")?;

    let archive_race = invoke(
        &cli,
        &["__archive-trigger", "fixture"],
        &common,
        &[
            ("TEST_DATE_WRITE_MARKER", "1"),
            ("TEST_RACE_MARKER", &race_marker_path),
            ("TEST_PRESSURE_MARKER", &marker_path),
        ],
    )?;
    success(&archive_race, "archive marker race")?;
    if !marker.exists() || temp.join("sqlite-backup-fixture.lock").exists() {
        return Err("archive entered backup work after concurrent marker publication".to_owned());
    }

    reset(&marker, &launch_log, &du_log, &launch_state)?;
    fs::remove_file(&launch_state).map_err(|error| error.to_string())?;
    fs::write(
        home.join("Library/LaunchAgents/dev.dwsr.sqlite-backup.litestream.fixture.plist"),
        b"",
    )
    .map_err(|error| error.to_string())?;
    let start_race = invoke(
        &cli,
        &["start", "fixture"],
        &common,
        &[
            ("TEST_LAUNCHCTL_WRITE_MARKER", "1"),
            ("TEST_RACE_MARKER", &race_marker_path),
            ("TEST_PRESSURE_MARKER", &marker_path),
        ],
    )?;
    failure_contains(&start_race, "sqlite-backup clear-pressure fixture")?;
    if launch_state.exists()
        || fs::read_to_string(&launch_log)
            .map_err(|error| error.to_string())?
            .contains("bootstrap ")
    {
        return Err("start bootstrapped Litestream after concurrent marker publication".to_owned());
    }
    reset(&marker, &launch_log, &du_log, &launch_state)?;
    fs::copy(&race_marker, &marker).map_err(|error| error.to_string())?;
    let litestream_blocked = invoke(&cli, &["__litestream-trigger", "fixture"], &common, &[])?;
    if litestream_blocked.status.success() {
        return Err("Litestream wrapper succeeded while marker was active".to_owned());
    }
    if launch_state.exists() {
        return Err("Litestream wrapper ran while marker was active".to_owned());
    }

    let symlink_target = env::var("SQLITE_BACKUP_MANAGED_SYMLINK")
        .map_err(|_| "SQLITE_BACKUP_MANAGED_SYMLINK is required".to_owned())?;
    if !Path::new(&symlink_target).is_symlink() {
        return Err("managed-path symlink fixture is not a symlink".to_owned());
    }
    let symlink_cli = required("SQLITE_BACKUP_CLI_MANAGED_SYMLINK")?;
    reset(&marker, &launch_log, &du_log, &launch_state)?;
    let output = invoke(
        &symlink_cli,
        &["__pressure-guard", "fixture"],
        &common,
        &[("TEST_DU_REAL", "1")],
    )?;
    success(&output, "managed symlink guard")?;
    let json: Value = read_json(&marker)?;
    if json["trigger"] != "maximum-managed-local-bytes"
        || json["observedBytes"]["managedLocal"] == 0
    {
        return Err("managed symlink target allocation was not counted".to_owned());
    }

    fs::remove_dir_all(&root).map_err(|error| error.to_string())?;
    Ok(())
}

fn validate_render(render: &Value, manifest: &Value) -> Result<(), String> {
    if render["agentNames"].as_array().map_or(0, Vec::len) != 4
        || render["guard"]["Label"] != "dev.dwsr.sqlite-backup.guard.fixture"
        || render["guard"]["StartInterval"] != 60
        || render["guard"]["RunAtLoad"] != true
        || render["guard"]["ProgramArguments"][1] != "__pressure-guard"
        || render["litestream"]["ProgramArguments"][1] != "__litestream-trigger"
    {
        return Err("rendered pressure-guard agents are incorrect".to_owned());
    }
    let db = manifest["databases"]
        .as_array()
        .and_then(|rows| rows.first())
        .ok_or("manifest has no databases")?;
    if db["pressureGuard"]["minimumFilesystemAvailableBytes"] != 102400
        || db["pressureGuard"]["maximumManagedLocalBytes"] != 3072
        || db["pressureGuard"]["checkIntervalSeconds"] != 60
        || db["pressureGuard"]["managedPaths"]
            .as_array()
            .map_or(0, Vec::len)
            != 3
    {
        return Err("manifest pressure-guard policy is incorrect".to_owned());
    }
    let expected_paths =
        serde_json::json!([db["stagingDir"], db["repoDir"], db["litestreamMetadataDir"]]);
    if db["pressureGuard"]["filesystemPath"] != "/"
        || db["pressureGuard"]["managedPaths"] != expected_paths
        || db["litestreamMetadataDir"]
            .as_str()
            .unwrap_or_default()
            .is_empty()
    {
        return Err("manifest does not account for all managed directories".to_owned());
    }
    let config_path = string_at(db, &["litestreamConfigPath"])?;
    let metadata_dir = string_at(db, &["litestreamMetadataDir"])?;
    let config = fs::read_to_string(config_path).map_err(|error| error.to_string())?;
    if !config.contains("meta-path") || !config.contains(metadata_dir) {
        return Err("Litestream config omits its explicit metadata path".to_owned());
    }
    let real_litestream = required("SQLITE_BACKUP_REAL_LITESTREAM")?;
    if !real_litestream.is_empty() {
        let output = Command::new(real_litestream)
            .args(["databases", "-config", config_path])
            .output()
            .map_err(|error| format!("running real Litestream: {error}"))?;
        success(&output, "real Litestream config validation")?;
        if !String::from_utf8_lossy(&output.stdout).contains("sqlite-backup-test.db") {
            return Err("real Litestream did not load the fixture database".to_owned());
        }
    }
    Ok(())
}

fn reset(
    marker: &Path,
    launch_log: &Path,
    du_log: &Path,
    launch_state: &Path,
) -> Result<(), String> {
    let stem = marker
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("pressure-fixture");
    let _ = fs::remove_file(marker);
    let _ = fs::remove_dir_all(marker.with_file_name(format!("{stem}.lock")));
    let _ = fs::remove_dir_all(marker.with_file_name(format!("{stem}.failed")));
    fs::write(launch_log, b"").map_err(|error| error.to_string())?;
    fs::write(du_log, b"").map_err(|error| error.to_string())?;
    fs::write(launch_state, b"").map_err(|error| error.to_string())?;
    Ok(())
}

fn required(key: &str) -> Result<String, String> {
    env::var(key).map_err(|_| format!("{key} is required"))
}

fn read_json(path: impl AsRef<Path>) -> Result<Value, String> {
    let path = path.as_ref();
    let text =
        fs::read_to_string(path).map_err(|error| format!("reading {}: {error}", path.display()))?;
    serde_json::from_str(&text).map_err(|error| format!("parsing {}: {error}", path.display()))
}

fn string_at<'a>(value: &'a Value, path: &[&str]) -> Result<&'a str, String> {
    path.iter()
        .try_fold(value, |node, key| {
            node.get(*key)
                .ok_or_else(|| format!("missing {}", path.join(".")))
        })?
        .as_str()
        .ok_or_else(|| format!("{} must be a string", path.join(".")))
}

fn invoke(
    cli: &str,
    args: &[&str],
    common: &[(&str, String)],
    overrides: &[(&str, &str)],
) -> Result<Output, String> {
    Command::new(cli)
        .args(args)
        .envs(common.iter().cloned())
        .envs(overrides.iter().copied())
        .output()
        .map_err(|error| format!("running {}: {error}", args.join(" ")))
}

fn success(output: &Output, label: &str) -> Result<(), String> {
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{label}: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

fn failure_contains(output: &Output, expected: &str) -> Result<(), String> {
    if output.status.success() {
        return Err(format!("expected command failure containing {expected}"));
    }
    contains(output, expected)
}

fn contains(output: &Output, expected: &str) -> Result<(), String> {
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if text.contains(expected) {
        Ok(())
    } else {
        Err(format!("expected '{expected}' in output: {text}"))
    }
}
