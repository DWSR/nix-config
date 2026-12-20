use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

const PG_SUPERUSER: &str = "postgres";
const EXPECTED_TABLES: usize = 101;
const EXPECTED_VIEWS: [&str; 8] = [
    "LiteLLM_VerificationTokenView",
    "MonthlyGlobalSpend",
    "Last30dKeysBySpend",
    "Last30dModelsBySpend",
    "MonthlyGlobalSpendPerKey",
    "MonthlyGlobalSpendPerUserPerKey",
    "Last30dTopEndUsersSpend",
    "DailyTagSpend",
];
const LITELLM_DATABASE: &str = "litellm";
const MIGRATION_ROLE: &str = "litellm_migrator";
const APP_ROLE: &str = "litellm_app";
const FIXTURE_DATABASE: &str = "litellm_db_init_fixture";
const FIXTURE_TABLE: &str = "litellm_fixture_should_not_drop";
const UNIQUE_TABLE: &str = "LiteLLM_JWTKeyMapping";
const UNIQUE_FIXTURE_DATABASE: &str = "litellm_db_init_unique_fixture";

struct Ctx {
    mode: String,
    pg_bindir: PathBuf,
    scratch_root: PathBuf,
    pg_port: String,
    pgdata: PathBuf,
    socket_dir: PathBuf,
    log: PathBuf,
    socket: PathBuf,
}

fn mode_prefix(mode: &str) -> &'static str {
    match mode {
        "postgres-scratch" => "postgres-scratch",
        _ => "litellm-db-init",
    }
}

fn step(ctx: &Ctx, message: &str) {
    println!("{}: {message}", mode_prefix(&ctx.mode));
}

fn fail(ctx: &Ctx, message: &str) -> String {
    eprintln!("{}: FAILED: {message}", mode_prefix(&ctx.mode));
    String::new()
}

fn env_required(name: &str) -> String {
    env::var(name).unwrap_or_default()
}

fn require_variable(name: &str) -> Result<String, String> {
    let value = env_required(name);
    if value.is_empty() {
        return Err(format!(
            "{name} is required; the check derivation must set it"
        ));
    }
    Ok(value)
}

fn temp_root(mode: &str) -> PathBuf {
    let base = env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    base.join(format!("{mode}.{}.{nanos}", std::process::id()))
}

fn context(mode: &str) -> Result<Ctx, String> {
    let pg_bindir = require_variable("PG_BINDIR")?;
    let scratch_root = env::var("SCRATCH_ROOT")
        .ok()
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| temp_root(mode));
    fs::create_dir_all(&scratch_root).map_err(|error| {
        format!(
            "cannot create SCRATCH_ROOT {}: {error}",
            scratch_root.display()
        )
    })?;
    let pg_port = env::var("PG_PORT").unwrap_or_else(|_| "55432".to_string());
    let pgdata = scratch_root.join("data");
    let socket_dir = scratch_root.join("run");
    let log = scratch_root.join("postgres.log");
    let socket = socket_dir.join(format!(".s.PGSQL.{pg_port}"));
    Ok(Ctx {
        mode: mode.to_string(),
        pg_bindir: PathBuf::from(pg_bindir),
        scratch_root,
        pg_port,
        pgdata,
        socket_dir,
        log,
        socket,
    })
}

fn pg_program(ctx: &Ctx, name: &str) -> PathBuf {
    ctx.pg_bindir.join(name)
}

fn command_output(
    program: &Path,
    args: &[String],
    envs: &[(&str, String)],
) -> Result<Output, String> {
    let mut command = Command::new(program);
    command.args(args);
    for (key, value) in envs {
        command.env(key, value);
    }
    command
        .output()
        .map_err(|error| format!("failed to run {}: {error}", program.display()))
}

fn start_cluster(ctx: &Ctx) -> Result<(), String> {
    fs::create_dir_all(&ctx.socket_dir)
        .map_err(|error| format!("cannot create socket directory: {error}"))?;
    let initdb = command_output(
        &pg_program(ctx, "initdb"),
        &[
            "--pgdata".to_string(),
            ctx.pgdata.to_string_lossy().to_string(),
            "--username".to_string(),
            PG_SUPERUSER.to_string(),
            "--auth=trust".to_string(),
            "--locale=C".to_string(),
            "--encoding=UTF8".to_string(),
        ],
        &[],
    )?;
    if !initdb.status.success() {
        return Err(format!(
            "initdb failed: {}",
            String::from_utf8_lossy(&initdb.stderr).trim()
        ));
    }
    let config = format!(
        "listen_addresses = ''\nunix_socket_directories = '{}'\nport = {}\nshared_preload_libraries = 'pg_textsearch'\n",
        ctx.socket_dir.display(),
        ctx.pg_port
    );
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(ctx.pgdata.join("postgresql.conf"))
        .map_err(|error| format!("cannot append postgresql.conf: {error}"))?;
    file.write_all(config.as_bytes())
        .map_err(|error| format!("cannot append postgresql.conf: {error}"))?;
    let started = command_output(
        &pg_program(ctx, "pg_ctl"),
        &[
            "--pgdata".to_string(),
            ctx.pgdata.to_string_lossy().to_string(),
            "--log".to_string(),
            ctx.log.to_string_lossy().to_string(),
            "--wait".to_string(),
            "start".to_string(),
        ],
        &[],
    )?;
    if !started.status.success() {
        return Err(
            "the cluster did not start; the guest preloads pg_textsearch (Requirement 3.6)"
                .to_string(),
        );
    }
    Ok(())
}

fn stop_cluster(ctx: &Ctx) {
    let pid = ctx.pgdata.join("postmaster.pid");
    if fs::metadata(&pid)
        .map(|metadata| metadata.len() > 0)
        .unwrap_or(false)
    {
        let _ = Command::new(pg_program(ctx, "pg_ctl"))
            .args([
                "--pgdata",
                &ctx.pgdata.to_string_lossy(),
                "--mode=immediate",
                "--wait",
                "stop",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn print_server_log(ctx: &Ctx) {
    if let Ok(text) = fs::read_to_string(&ctx.log) {
        let lines: Vec<&str> = text.lines().collect();
        let start = lines.len().saturating_sub(100);
        eprintln!(
            "{}: server log follows (exit status 1)",
            mode_prefix(&ctx.mode)
        );
        for line in &lines[start..] {
            eprintln!("{line}");
        }
    }
}

fn psql_args(ctx: &Ctx, role: &str, database: &str, extra: &[String]) -> Vec<String> {
    let mut args = vec![
        "--no-psqlrc".to_string(),
        "--host".to_string(),
        ctx.socket_dir.to_string_lossy().to_string(),
        "--port".to_string(),
        ctx.pg_port.clone(),
        "--username".to_string(),
        role.to_string(),
        "--dbname".to_string(),
        database.to_string(),
        "--set".to_string(),
        "ON_ERROR_STOP=1".to_string(),
    ];
    args.extend(extra.iter().cloned());
    args
}

fn psql_output(ctx: &Ctx, role: &str, database: &str, extra: &[String]) -> Result<Output, String> {
    let envs = vec![("LC_ALL", "C".to_string())];
    command_output(
        &pg_program(ctx, "psql"),
        &psql_args(ctx, role, database, extra),
        &envs,
    )
}

fn pg_psql(ctx: &Ctx, database: &str, extra: &[String]) -> Result<Output, String> {
    psql_output(ctx, PG_SUPERUSER, database, extra)
}

fn pg_scalar(ctx: &Ctx, database: &str, sql: &str) -> Result<String, String> {
    let output = pg_psql(
        ctx,
        database,
        &[
            "--no-align".to_string(),
            "--tuples-only".to_string(),
            "--command".to_string(),
            sql.to_string(),
        ],
    )?;
    if !output.status.success() {
        return Err(format!(
            "psql scalar failed in {database}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn apply_sql(
    ctx: &Ctx,
    label: &str,
    file: &str,
    log_path: Option<&Path>,
    print_success: bool,
) -> Result<(), String> {
    step(ctx, &format!("applying {label}"));
    let output = pg_psql(
        ctx,
        "postgres",
        &[
            "--echo-errors".to_string(),
            "--file".to_string(),
            file.to_string(),
        ],
    )?;
    let mut combined = output.stdout.clone();
    combined.extend_from_slice(&output.stderr);
    if let Some(log_path) = log_path {
        let _ = fs::write(log_path, &combined);
    }
    if !output.status.success() {
        if let Some(log_path) = log_path {
            if let Ok(text) = fs::read_to_string(log_path) {
                eprint!("{text}");
            }
        } else {
            let _ = io::stderr().write_all(&combined);
        }
        return Err(format!(
            "{label} failed; the fabro.postgres marker above names the failing declaration"
        ));
    }
    if print_success {
        let _ = io::stdout().write_all(&combined);
    }
    Ok(())
}

fn strip_dump_guards(raw: &str) -> String {
    let mut out = String::new();
    for line in raw.split_inclusive('\n') {
        let content = line
            .strip_suffix('\n')
            .unwrap_or(line)
            .strip_suffix('\r')
            .unwrap_or(line.strip_suffix('\n').unwrap_or(line));
        if content == "\\restrict"
            || content.starts_with("\\restrict ")
            || content == "\\unrestrict"
            || content.starts_with("\\unrestrict ")
        {
            continue;
        }
        out.push_str(line);
    }
    out
}

fn dump_schema(ctx: &Ctx, database: &str, destination: &Path) -> Result<(), String> {
    let envs = vec![("LC_ALL", "C".to_string())];
    let output = command_output(
        &pg_program(ctx, "pg_dump"),
        &[
            "--schema-only".to_string(),
            "--host".to_string(),
            ctx.socket_dir.to_string_lossy().to_string(),
            "--port".to_string(),
            ctx.pg_port.clone(),
            "--username".to_string(),
            PG_SUPERUSER.to_string(),
            "--dbname".to_string(),
            database.to_string(),
        ],
        &envs,
    )?;
    if !output.status.success() {
        return Err(format!(
            "pg_dump of database '{database}' failed; the provisioned catalog cannot be compared"
        ));
    }
    let raw = String::from_utf8_lossy(&output.stdout).to_string();
    let raw_path = PathBuf::from(format!("{}.raw", destination.display()));
    fs::write(&raw_path, raw.as_bytes())
        .map_err(|error| format!("cannot write {}: {error}", raw_path.display()))?;
    let filtered = strip_dump_guards(&raw);
    fs::write(destination, filtered.as_bytes())
        .map_err(|error| format!("cannot write {}: {error}", destination.display()))
}

fn compare_dumps(
    first: &Path,
    second: &Path,
    diff_path: &Path,
    message: &str,
) -> Result<(), String> {
    let first_text = fs::read_to_string(first).unwrap_or_default();
    let second_text = fs::read_to_string(second).unwrap_or_default();
    if first_text == second_text {
        return Ok(());
    }
    let output = Command::new("diff")
        .args(["-u", &first.to_string_lossy(), &second.to_string_lossy()])
        .output();
    if let Ok(output) = output {
        let mut diff = output.stdout;
        diff.extend_from_slice(&output.stderr);
        let _ = fs::write(diff_path, &diff);
        let _ = io::stderr().write_all(&diff);
    }
    Err(message.to_string())
}

fn tcp_probe(host: &str, port: &str) -> i32 {
    let address: Result<SocketAddr, _> = format!("{host}:{port}").parse();
    let Ok(address) = address else {
        eprintln!(
            "postgres-scratch: the TCP probe to {host}:{port} failed unexpectedly: invalid address"
        );
        return 2;
    };
    match TcpStream::connect_timeout(&address, Duration::from_secs(5)) {
        Ok(_) => 0,
        Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => 1,
        Err(error) => {
            eprintln!(
                "postgres-scratch: the TCP probe to {host}:{port} failed unexpectedly: {error}"
            );
            2
        }
    }
}

fn require_declared(ctx: &Ctx, what: &str, declared: &str, name: &str) -> Result<(), String> {
    if declared.split_whitespace().any(|item| item == name) {
        return Ok(());
    }
    Err(format!(
        "the guest declares no {what} '{name}' (declared: '{}'); the schema-initialization check provisions the guest's declaration set",
        if declared.is_empty() { "<none>" } else { declared }
    ))
    .map_err(|error| fail(ctx, &error))
}

fn run_postgres_scratch(ctx: &Ctx) -> Result<(), String> {
    let bootstrap_sql = require_variable("BOOTSTRAP_SQL")?;
    let grants_sql = require_variable("OBJECT_GRANTS_SQL")?;
    step(
        ctx,
        &format!(
            "starting PostgreSQL with listen_addresses = '', socket {}, port {}",
            ctx.socket_dir.display(),
            ctx.pg_port
        ),
    );
    start_cluster(ctx)?;
    step(ctx, "asserting the pinned 18.7 server version");
    let version = pg_scalar(ctx, "postgres", "SHOW server_version")?;
    if !version.starts_with("18.7") {
        return Err(fail(
            ctx,
            &format!(
                "the scratch cluster reports PostgreSQL '{version}'; the guest pins 18.7 (Requirement 8.10)"
            ),
        ));
    }
    step(ctx, "asserting pg_textsearch is preloaded");
    let preloaded = pg_scalar(ctx, "postgres", "SHOW shared_preload_libraries")?;
    let normalized = format!(",{},", preloaded.replace(' ', ""));
    if !normalized.contains(",pg_textsearch,") {
        return Err(fail(
            ctx,
            &format!(
                "pg_textsearch is not in shared_preload_libraries (got '{preloaded}'); the guest preloads it (Requirement 3.2)"
            ),
        ));
    }
    step(
        ctx,
        "creating database scratch and installing the three extensions",
    );
    if !pg_psql(
        ctx,
        "postgres",
        &[
            "--command".to_string(),
            "CREATE DATABASE scratch".to_string(),
        ],
    )?
    .status
    .success()
    {
        return Err(fail(ctx, "could not create database scratch"));
    }
    for extension in ["pg_textsearch", "vector", "pg_uuidv7"] {
        let sql = format!("CREATE EXTENSION \"{extension}\"");
        if !pg_psql(ctx, "scratch", &["--command".to_string(), sql])?
            .status
            .success()
        {
            return Err(fail(
                ctx,
                &format!(
                    "CREATE EXTENSION {extension} failed in database scratch; services.postgresql.finalPackage must provide that extension package (Requirement 3.3)"
                ),
            ));
        }
    }
    step(ctx, "asserting uuid_generate_v7() returns a version-7 UUID");
    let generated_value = pg_scalar(ctx, "scratch", "SELECT uuid_generate_v7()")?;
    let uuid_ok = generated_value.len() == 36
        && generated_value
            .chars()
            .enumerate()
            .all(|(index, character)| match index {
                8 | 13 | 18 | 23 => character == '-',
                14 => character == '7',
                19 => matches!(character, '8' | '9' | 'a' | 'b'),
                _ => character.is_ascii_hexdigit() && !character.is_ascii_uppercase(),
            });
    if !uuid_ok {
        return Err(fail(
            ctx,
            &format!(
                "uuid_generate_v7() returned '{generated_value}', which is not a version-7 UUID (Requirement 3.4)"
            ),
        ));
    }
    step(
        ctx,
        "asserting the vector extension version is at least 0.8.6",
    );
    let vector_version = pg_scalar(
        ctx,
        "scratch",
        "SELECT extversion FROM pg_extension WHERE extname = 'vector'",
    )?;
    if vector_version.is_empty() {
        return Err(fail(
            ctx,
            "the vector extension is absent from database scratch (Requirement 3.3)",
        ));
    }
    let version_tuple = |value: &str| -> Vec<u64> {
        value
            .split(|character: char| !character.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .map(|part| part.parse().unwrap_or(0))
            .collect()
    };
    if version_tuple(&vector_version) < version_tuple("0.8.6") {
        return Err(fail(
            ctx,
            &format!(
                "the vector extension version is '{vector_version}'; the guest requires 0.8.6 or later (Requirement 3.5)"
            ),
        ));
    }
    step(ctx, "connecting over the Unix socket");
    if !ctx.socket.exists() {
        return Err(fail(
            ctx,
            &format!(
                "no Unix socket at {}; the cluster must listen on the socket directory (Requirement 2.1)",
                ctx.socket.display()
            ),
        ));
    }
    let socket_result = command_output(
        &pg_program(ctx, "psql"),
        &[
            "--no-psqlrc".to_string(),
            "--no-align".to_string(),
            "--tuples-only".to_string(),
            "--command".to_string(),
            "SELECT 1".to_string(),
        ],
        &[
            ("PGHOST", ctx.socket_dir.to_string_lossy().to_string()),
            ("PGPORT", ctx.pg_port.clone()),
            ("PGUSER", PG_SUPERUSER.to_string()),
            ("PGDATABASE", "scratch".to_string()),
        ],
    )?;
    let socket_value = String::from_utf8_lossy(&socket_result.stdout)
        .trim()
        .to_string();
    if !socket_result.status.success() || socket_value != "1" {
        return Err(fail(
            ctx,
            &format!(
                "the socket connection to {} returned '{socket_value}' instead of 1 (Requirement 2.1)",
                ctx.socket_dir.display()
            ),
        ));
    }
    step(
        ctx,
        &format!("asserting TCP 127.0.0.1:{} is refused", ctx.pg_port),
    );
    let is_ready = command_output(
        &pg_program(ctx, "pg_isready"),
        &[
            "--host".to_string(),
            "127.0.0.1".to_string(),
            "--port".to_string(),
            ctx.pg_port.clone(),
            "--timeout".to_string(),
            "5".to_string(),
        ],
        &[],
    )?;
    if is_ready.status.success() {
        return Err(fail(
            ctx,
            &format!(
                "pg_isready reached the cluster at 127.0.0.1:{}; listen_addresses must be empty (Requirement 2.8)",
                ctx.pg_port
            ),
        ));
    }
    match tcp_probe("127.0.0.1", &ctx.pg_port) {
        0 => {
            return Err(fail(
                ctx,
                &format!(
                    "a TCP connection to 127.0.0.1:{} was accepted; the cluster must bind no TCP address (Requirement 8.13)",
                    ctx.pg_port
                ),
            ))
        }
        1 => {}
        _ => {
            return Err(fail(
                ctx,
                &format!(
                    "the raw TCP probe to 127.0.0.1:{} did not report a refusal, so socket-only exposure is unverified (Requirement 8.13)",
                    ctx.pg_port
                ),
            ))
        }
    }
    let declared_databases = env_required("DECLARED_DATABASES");
    let declared_roles = env_required("DECLARED_ROLES");
    if declared_databases.is_empty() {
        return Err(fail(
            ctx,
            "the guest declares no fabro.postgres databases; there is no provisioning SQL to exercise (Requirement 4.1)",
        ));
    }
    if declared_roles.is_empty() {
        return Err(fail(
            ctx,
            "the guest declares no fabro.postgres roles; there are no fixture identities to create (Requirement 4.1)",
        ));
    }
    step(ctx, "creating the declared fixture databases");
    for database in declared_databases.split_whitespace() {
        let sql = format!("CREATE DATABASE \"{database}\"");
        if !pg_psql(ctx, "postgres", &["--command".to_string(), sql])?
            .status
            .success()
        {
            return Err(fail(
                ctx,
                &format!("could not create declared database '{database}' for the scratch fixture"),
            ));
        }
    }
    step(ctx, "creating the declared fixture roles");
    for role in declared_roles.split_whitespace() {
        let sql = format!("CREATE ROLE \"{role}\" LOGIN");
        if !pg_psql(ctx, "postgres", &["--command".to_string(), sql])?
            .status
            .success()
        {
            return Err(fail(
                ctx,
                &format!("could not create declared role '{role}' for the scratch fixture"),
            ));
        }
    }
    let first_dump = ctx.scratch_root.join("schema-first.sql");
    apply_sql(
        ctx,
        "the guest bootstrap SQL (first run)",
        &bootstrap_sql,
        None,
        false,
    )?;
    apply_sql(
        ctx,
        "the guest object-grant SQL (first run)",
        &grants_sql,
        None,
        false,
    )?;
    dump_schema(ctx, "litellm", &first_dump)?;
    let first_text = fs::read_to_string(&first_dump).unwrap_or_default();
    if !first_text.lines().any(|line| {
        line.starts_with("GRANT ")
            || line.starts_with("REVOKE ")
            || line.starts_with("ALTER DEFAULT PRIVILEGES")
    }) {
        return Err(fail(
            ctx,
            "the first provisioning run wrote no ACL statements to database litellm; the bootstrap and grant SQL must provision the declared grant set (Requirement 4.6)",
        ));
    }
    let catalog_sql = "
    SELECT format('database-acl:%s', coalesce(datacl::text, ''))
      FROM pg_database WHERE datname = current_database()
    UNION ALL
    SELECT format('schema-acl:%s', coalesce(nspacl::text, ''))
      FROM pg_namespace WHERE nspname = 'public'
    UNION ALL
    SELECT format('default-acl:%s:%s', defaclobjtype, coalesce(defaclacl::text, ''))
      FROM pg_default_acl
    ORDER BY 1;
  ";
    let first_catalog = pg_scalar(ctx, "litellm", catalog_sql)?;
    let second_dump = ctx.scratch_root.join("schema-second.sql");
    apply_sql(
        ctx,
        "the guest bootstrap SQL (second run)",
        &bootstrap_sql,
        None,
        false,
    )?;
    apply_sql(
        ctx,
        "the guest object-grant SQL (second run)",
        &grants_sql,
        None,
        false,
    )?;
    dump_schema(ctx, "litellm", &second_dump)?;
    let second_catalog = pg_scalar(ctx, "litellm", catalog_sql)?;
    step(
        ctx,
        "asserting the second provisioning run changed no object",
    );
    compare_dumps(
        &first_dump,
        &second_dump,
        &ctx.scratch_root.join("schema-second.diff"),
        "the second provisioning run changed the catalog of database litellm; the bootstrap or grant SQL is not idempotent (Requirement 4.6)",
    )?;
    if first_catalog != second_catalog {
        eprintln!("--- first run ACLs\n{first_catalog}\n--- second run ACLs\n{second_catalog}");
        return Err(fail(
            ctx,
            "the second provisioning run changed the database, schema, or default ACLs of litellm (Requirement 4.6)",
        ));
    }
    step(
        ctx,
        "asserting a run with the declared database absent fails and names the declaration",
    );
    if !pg_psql(
        ctx,
        "postgres",
        &["--command".to_string(), "DROP DATABASE litellm".to_string()],
    )?
    .status
    .success()
    {
        return Err(fail(
            ctx,
            "could not drop database litellm for the missing-database assertion",
        ));
    }
    let failed_log = ctx.scratch_root.join("bootstrap-failed.log");
    let failed = pg_psql(
        ctx,
        "postgres",
        &[
            "--echo-errors".to_string(),
            "--file".to_string(),
            bootstrap_sql.clone(),
        ],
    )?;
    let mut failed_combined = failed.stdout.clone();
    failed_combined.extend_from_slice(&failed.stderr);
    let _ = fs::write(&failed_log, &failed_combined);
    if failed.status.success() {
        return Err(fail(
            ctx,
            "the bootstrap SQL succeeded with declared database litellm absent; a missing declaration must fail the unit (Requirement 4.8)",
        ));
    }
    let failed_text = String::from_utf8_lossy(&failed_combined).to_string();
    if !failed_text.contains("fabro.postgres: database litellm") {
        return Err(fail(
            ctx,
            "the failed bootstrap run did not name the litellm database declaration (Requirement 8.15)",
        ));
    }
    let named = failed_text
        .lines()
        .find(|line| line.contains("fabro.postgres: database litellm"))
        .unwrap_or("");
    println!("postgres-scratch: the failed run named the declaration: {named}");
    step(
        ctx,
        "asserting provisioning converges after the failed run without manual cleanup",
    );
    if !pg_psql(
        ctx,
        "postgres",
        &[
            "--command".to_string(),
            "CREATE DATABASE litellm".to_string(),
        ],
    )?
    .status
    .success()
    {
        return Err(fail(ctx, "could not recreate database litellm"));
    }
    apply_sql(
        ctx,
        "the guest bootstrap SQL (convergence run 1)",
        &bootstrap_sql,
        None,
        false,
    )?;
    apply_sql(
        ctx,
        "the guest object-grant SQL (convergence run 1)",
        &grants_sql,
        None,
        false,
    )?;
    apply_sql(
        ctx,
        "the guest bootstrap SQL (convergence run 2)",
        &bootstrap_sql,
        None,
        false,
    )?;
    apply_sql(
        ctx,
        "the guest object-grant SQL (convergence run 2)",
        &grants_sql,
        None,
        false,
    )?;
    let converged_dump = ctx.scratch_root.join("schema-converged.sql");
    dump_schema(ctx, "litellm", &converged_dump)?;
    compare_dumps(
        &first_dump,
        &converged_dump,
        &ctx.scratch_root.join("schema-converged.diff"),
        "provisioning did not converge after a failed run: the catalog of database litellm differs from the clean first run (Requirement 4.7)",
    )?;
    step(ctx, "all scratch-cluster assertions passed");
    Ok(())
}

fn database_url(ctx: &Ctx, database: &str) -> String {
    format!(
        "postgresql://{}@localhost:{}/{}?host={}",
        MIGRATION_ROLE,
        ctx.pg_port,
        database,
        ctx.socket_dir.display()
    )
}

fn run_init(ctx: &Ctx, label: &str, database: &str, log: &Path) -> Result<(), String> {
    step(
        ctx,
        &format!(
            "running the installed litellm-db-init script against database {database} ({label})"
        ),
    );
    let program = require_variable("LITELLM_DB_INIT")?;
    let output = Command::new(&program)
        .env("DATABASE_URL", database_url(ctx, database))
        .env("PGDATABASE", database)
        .env("PGHOST", &ctx.socket_dir)
        .env("PGPORT", &ctx.pg_port)
        .env("PGUSER", MIGRATION_ROLE)
        .env("HOME", ctx.scratch_root.join("home"))
        .env("CHECKPOINT_DISABLE", "1")
        .env("PRISMA_HIDE_UPDATE_MESSAGE", "1")
        .env("LC_ALL", "C")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| format!("failed to run {program}: {error}"))?;
    let mut combined = output.stdout.clone();
    combined.extend_from_slice(&output.stderr);
    let _ = fs::write(log, &combined);
    if !output.status.success() {
        let _ = io::stderr().write_all(&combined);
        return Err(fail(
            ctx,
            &format!(
                "the {label} litellm-db-init run failed; the Prisma or psql error above names the failing statement"
            ),
        ));
    }
    let text = String::from_utf8_lossy(&combined);
    for line in text.split_inclusive('\n') {
        print!("litellm-db-init:   {line}");
    }
    Ok(())
}

fn unique_index(ctx: &Ctx, database: &str) -> Result<String, String> {
    pg_scalar(
        ctx,
        database,
        &format!(
            "SELECT c.relname FROM pg_index i JOIN pg_class c ON c.oid = i.indexrelid JOIN pg_class t ON t.oid = i.indrelid WHERE t.relname = '{UNIQUE_TABLE}' AND i.indisunique AND NOT i.indisprimary"
        ),
    )
}

fn run_litellm_db_init(ctx: &Ctx) -> Result<(), String> {
    let bootstrap_sql = require_variable("BOOTSTRAP_SQL")?;
    let grants_sql = require_variable("OBJECT_GRANTS_SQL")?;
    let litellm_db_init = require_variable("LITELLM_DB_INIT")?;
    let litellm_schema = require_variable("LITELLM_SCHEMA")?;
    let declared_databases = env_required("DECLARED_DATABASES");
    let declared_roles = env_required("DECLARED_ROLES");

    step(
        ctx,
        "asserting the installed script applies the pinned schema and guards the data-loss flag",
    );
    let script_text = fs::read_to_string(&litellm_db_init)
        .map_err(|_| fail(ctx, &format!("could not read {litellm_db_init}")))?;
    let required_script = format!("db push --skip-generate --schema {litellm_schema}");
    if !script_text.contains(&required_script) {
        return Err(fail(
            ctx,
            &format!(
                "the installed script must run 'prisma db push --skip-generate --schema {litellm_schema}' (Requirement 7.12); the installed text no longer matches the guest's schema"
            ),
        ));
    }
    if script_text.contains("--force-reset") {
        return Err(fail(
            ctx,
            "the installed script passes '--force-reset'; a destructive schema change must fail and name the change instead of dropping data (Requirement 7.8)",
        ));
    }
    if script_text
        .lines()
        .any(|line| line.contains("prisma db push") && line.contains("--accept-data-loss"))
    {
        return Err(fail(
            ctx,
            "the installed script passes '--accept-data-loss' directly to 'db push'; the flag may only reach the additive unique-constraint retry (Requirement 7.8)",
        ));
    }
    if !script_text.contains("A unique constraint covering the columns") {
        return Err(fail(
            ctx,
            "the installed script contains no additive unique-constraint guard; an accepted data-loss warning could drop data (Requirement 7.8)",
        ));
    }

    step(
        ctx,
        &format!("asserting the pinned schema declares {EXPECTED_TABLES} Prisma models"),
    );
    let schema_text = fs::read_to_string(&litellm_schema)
        .map_err(|_| fail(ctx, &format!("could not read the Prisma schema {litellm_schema}; the init script's schema must be in the guest's litellm-db closure")))?;
    let model_count = schema_text
        .lines()
        .filter(|line| line.starts_with("model "))
        .count();
    if model_count != EXPECTED_TABLES {
        return Err(fail(
            ctx,
            &format!(
                "the guest's pinned schema declares {model_count} model blocks; this check and the design expect {EXPECTED_TABLES} Prisma tables for LiteLLM 1.108.0 (Requirement 7.4)"
            ),
        ));
    }

    step(
        ctx,
        &format!(
            "starting PostgreSQL with listen_addresses = '', socket {}, port {}",
            ctx.socket_dir.display(),
            ctx.pg_port
        ),
    );
    start_cluster(ctx)?;
    step(ctx, "asserting the pinned 18.7 server version");
    let version = pg_scalar(ctx, "postgres", "SHOW server_version")?;
    if !version.starts_with("18.7") {
        return Err(fail(
            ctx,
            &format!("the scratch cluster reports PostgreSQL '{version}'; the guest pins 18.7"),
        ));
    }
    require_declared(ctx, "database", &declared_databases, LITELLM_DATABASE)?;
    require_declared(ctx, "role", &declared_roles, MIGRATION_ROLE)?;
    require_declared(ctx, "role", &declared_roles, APP_ROLE)?;
    if MIGRATION_ROLE == APP_ROLE {
        return Err(fail(
            ctx,
            "the schema-initialization role and the application role are both 'litellm_app'; the guest requires two distinct roles (Requirement 5.5)",
        ));
    }
    step(
        ctx,
        &format!("creating the declared fixture database {LITELLM_DATABASE}"),
    );
    if !pg_psql(
        ctx,
        "postgres",
        &[
            "--command".to_string(),
            format!("CREATE DATABASE \"{LITELLM_DATABASE}\""),
        ],
    )?
    .status
    .success()
    {
        return Err(fail(
            ctx,
            &format!(
                "could not create declared database '{LITELLM_DATABASE}' for the scratch fixture"
            ),
        ));
    }
    step(
        ctx,
        &format!("creating the declared fixture roles {MIGRATION_ROLE} and {APP_ROLE}"),
    );
    for role in [MIGRATION_ROLE, APP_ROLE] {
        if !pg_psql(
            ctx,
            "postgres",
            &[
                "--command".to_string(),
                format!("CREATE ROLE \"{role}\" LOGIN"),
            ],
        )?
        .status
        .success()
        {
            return Err(fail(
                ctx,
                &format!("could not create declared role '{role}' for the scratch fixture"),
            ));
        }
    }
    apply_sql(
        ctx,
        "the guest bootstrap SQL",
        &bootstrap_sql,
        Some(&ctx.scratch_root.join("bootstrap.log")),
        true,
    )?;
    apply_sql(
        ctx,
        "the guest object-grant SQL",
        &grants_sql,
        Some(&ctx.scratch_root.join("grants.log")),
        true,
    )?;
    run_init(
        ctx,
        "first run",
        LITELLM_DATABASE,
        &ctx.scratch_root.join("init-first.log"),
    )?;
    step(
        ctx,
        &format!("asserting the first run created the {EXPECTED_TABLES} Prisma tables"),
    );
    let table_count = pg_scalar(
        ctx,
        LITELLM_DATABASE,
        "SELECT count(*) FROM pg_tables WHERE schemaname = 'public'",
    )?;
    if table_count != EXPECTED_TABLES.to_string() {
        return Err(fail(
            ctx,
            &format!(
                "the first litellm-db-init run created {table_count} public tables in {LITELLM_DATABASE}; the pinned schema declares {EXPECTED_TABLES} (Requirement 7.4)"
            ),
        ));
    }
    step(
        ctx,
        &format!("asserting every one of the {EXPECTED_TABLES} Prisma tables is owned by {MIGRATION_ROLE}"),
    );
    let foreign_tables = pg_scalar(
        ctx,
        LITELLM_DATABASE,
        &format!(
            "SELECT count(*) FROM pg_tables WHERE schemaname = 'public' AND tableowner <> '{MIGRATION_ROLE}'"
        ),
    )?;
    if foreign_tables != "0" {
        return Err(fail(
            ctx,
            &format!(
                "{foreign_tables} Prisma tables in {LITELLM_DATABASE} are not owned by {MIGRATION_ROLE}; the schema-initialization role must own every object it creates (Requirement 5.6)"
            ),
        ));
    }
    step(
        ctx,
        "asserting the first run created the eight LiteLLM views",
    );
    let view_count = pg_scalar(
        ctx,
        LITELLM_DATABASE,
        "SELECT count(*) FROM pg_views WHERE schemaname = 'public'",
    )?;
    if view_count != EXPECTED_VIEWS.len().to_string() {
        return Err(fail(
            ctx,
            &format!(
                "the first litellm-db-init run created {view_count} public views in {LITELLM_DATABASE}; litellm-views.sql defines {} views (Requirement 5.6)",
                EXPECTED_VIEWS.len()
            ),
        ));
    }
    for view in EXPECTED_VIEWS {
        let present = pg_scalar(
            ctx,
            LITELLM_DATABASE,
            &format!(
                "SELECT count(*) FROM pg_views WHERE schemaname = 'public' AND viewname = '{view}'"
            ),
        )?;
        if present != "1" {
            return Err(fail(
                ctx,
                &format!(
                    "view {view} is missing from database {LITELLM_DATABASE}; litellm-views.sql must define all eight LiteLLM views (Requirement 5.6)"
                ),
            ));
        }
    }
    let foreign_views = pg_scalar(
        ctx,
        LITELLM_DATABASE,
        &format!(
            "SELECT count(*) FROM pg_views WHERE schemaname = 'public' AND viewowner <> '{MIGRATION_ROLE}'"
        ),
    )?;
    if foreign_views != "0" {
        return Err(fail(
            ctx,
            &format!(
                "{foreign_views} LiteLLM views in {LITELLM_DATABASE} are not owned by {MIGRATION_ROLE}; the schema-initialization role must own every object the step creates (Requirement 5.6)"
            ),
        ));
    }
    step(
        ctx,
        "asserting LiteLLM_VerificationTokenView exposes project_alias",
    );
    let aliased = pg_scalar(
        ctx,
        LITELLM_DATABASE,
        "SELECT count(*) FROM information_schema.columns WHERE table_schema = 'public' AND table_name = 'LiteLLM_VerificationTokenView' AND column_name = 'project_alias'",
    )?;
    if aliased != "1" {
        return Err(fail(
            ctx,
            "LiteLLM_VerificationTokenView has no project_alias column; the pinned view must expose the project alias (Requirement 5.6)",
        ));
    }
    apply_sql(
        ctx,
        "the guest object-grant SQL after schema initialization",
        &grants_sql,
        Some(&ctx.scratch_root.join("grants-after-init.log")),
        true,
    )?;
    step(
        ctx,
        &format!("asserting {APP_ROLE} can read a migrator-owned table and view"),
    );
    for query in [
        "SELECT count(*) FROM \"LiteLLM_Config\"",
        "SELECT count(*) FROM \"LiteLLM_VerificationTokenView\"",
    ] {
        let output = psql_output(
            ctx,
            APP_ROLE,
            LITELLM_DATABASE,
            &[
                "--no-align".to_string(),
                "--tuples-only".to_string(),
                "--command".to_string(),
                query.to_string(),
            ],
        )?;
        if !output.status.success() {
            let target = if query.contains("Config") {
                "LiteLLM_Config"
            } else {
                "LiteLLM_VerificationTokenView"
            };
            return Err(fail(
                ctx,
                &format!(
                    "{APP_ROLE} cannot SELECT from the migrator-owned table {target}; the guest must grant the application role the table DML privileges the proxy needs (Requirement 5.7)"
                ),
            ));
        }
    }
    step(
        ctx,
        &format!("asserting {APP_ROLE} can insert and delete a migrator-owned row"),
    );
    for (sql, action, target) in [
        (
            "INSERT INTO \"LiteLLM_Config\" (param_name, param_value) VALUES ('litellm-db-init-check', '1'::jsonb)",
            "INSERT",
            "LiteLLM_Config",
        ),
        (
            "DELETE FROM \"LiteLLM_Config\" WHERE param_name = 'litellm-db-init-check'",
            "DELETE",
            "LiteLLM_Config",
        ),
    ] {
        let output = psql_output(
            ctx,
            APP_ROLE,
            LITELLM_DATABASE,
            &[
                "--no-align".to_string(),
                "--tuples-only".to_string(),
                "--command".to_string(),
                sql.to_string(),
            ],
        )?;
        if !output.status.success() {
            return Err(fail(
                ctx,
                &format!(
                    "{APP_ROLE} cannot {action} into {target}; the guest must grant the application role the table DML privileges the proxy needs (Requirement 5.7)"
                ),
            ));
        }
    }
    let remaining = pg_scalar(
        ctx,
        LITELLM_DATABASE,
        "SELECT count(*) FROM \"LiteLLM_Config\" WHERE param_name = 'litellm-db-init-check'",
    )?;
    if remaining != "0" {
        return Err(fail(
            ctx,
            "the application role's DELETE from LiteLLM_Config left a row behind; the check cannot prove writable access",
        ));
    }
    step(
        ctx,
        &format!("asserting {APP_ROLE} cannot create a table in schema public"),
    );
    let ddl_output = psql_output(
        ctx,
        APP_ROLE,
        LITELLM_DATABASE,
        &[
            "--command".to_string(),
            "CREATE TABLE \"litellm_app_ddl_probe\" (id integer)".to_string(),
        ],
    )?;
    let mut ddl_text = ddl_output.stdout.clone();
    ddl_text.extend_from_slice(&ddl_output.stderr);
    let _ = fs::write(ctx.scratch_root.join("app-ddl.log"), &ddl_text);
    if ddl_output.status.success() {
        return Err(fail(
            ctx,
            &format!(
                "{APP_ROLE} created a table in {LITELLM_DATABASE}; the application role must hold no CREATE on the database or schema public (Requirement 5.8)"
            ),
        ));
    }
    let ddl_text = String::from_utf8_lossy(&ddl_text).to_string();
    if !ddl_text.contains("permission denied for schema public") {
        eprint!("{ddl_text}");
        return Err(fail(
            ctx,
            &format!(
                "{APP_ROLE}'s CREATE TABLE failed without 'permission denied for schema public'; the error above is the unexpected failure (Requirement 5.8)"
            ),
        ));
    }
    let first_dump = ctx.scratch_root.join("schema-first.sql");
    dump_schema(ctx, LITELLM_DATABASE, &first_dump)?;
    run_init(
        ctx,
        "second run",
        LITELLM_DATABASE,
        &ctx.scratch_root.join("init-second.log"),
    )?;
    let second_init =
        fs::read_to_string(ctx.scratch_root.join("init-second.log")).unwrap_or_default();
    if !second_init.contains("already in sync") {
        eprint!("{second_init}");
        return Err(fail(
            ctx,
            "the second litellm-db-init run did not report the Prisma schema as already in sync; a repeat run must change no object (Requirement 7.5)",
        ));
    }
    let second_dump = ctx.scratch_root.join("schema-second.sql");
    dump_schema(ctx, LITELLM_DATABASE, &second_dump)?;
    step(
        ctx,
        &format!("asserting the second run changed no object in {LITELLM_DATABASE}"),
    );
    compare_dumps(
        &first_dump,
        &second_dump,
        &ctx.scratch_root.join("schema-second.diff"),
        &format!(
            "the second litellm-db-init run changed the catalog of database {LITELLM_DATABASE}; the Prisma push or the eight views are not idempotent (Requirement 7.5)"
        ),
    )?;
    step(
        ctx,
        &format!("asserting the first run created the {UNIQUE_TABLE} unique index"),
    );
    let mut unique_name = unique_index(ctx, LITELLM_DATABASE)?;
    if unique_name.is_empty() {
        return Err(fail(
            ctx,
            &format!(
                "the first litellm-db-init run created no unique index on {UNIQUE_TABLE}; the pinned schema declares one and the upgrade-path assertion cannot run"
            ),
        ));
    }
    step(
        ctx,
        &format!("dropping {unique_name} to simulate a database created before the pinned schema"),
    );
    if !pg_psql(
        ctx,
        LITELLM_DATABASE,
        &[
            "--command".to_string(),
            format!("DROP INDEX \"{unique_name}\""),
        ],
    )?
    .status
    .success()
    {
        return Err(fail(
            ctx,
            &format!("could not drop {unique_name} for the upgrade-path fixture"),
        ));
    }
    run_init(
        ctx,
        "unique-constraint upgrade",
        LITELLM_DATABASE,
        &ctx.scratch_root.join("init-unique-constraint.log"),
    )?;
    let upgrade_log =
        fs::read_to_string(ctx.scratch_root.join("init-unique-constraint.log")).unwrap_or_default();
    if !upgrade_log.contains("retrying with --accept-data-loss") {
        eprint!("{upgrade_log}");
        return Err(fail(
            ctx,
            "the unique-constraint upgrade run did not report the guarded retry; only the additive unique-constraint warning may be accepted (Requirement 7.8)",
        ));
    }
    step(
        ctx,
        &format!("asserting the guarded retry restored the {UNIQUE_TABLE} unique index"),
    );
    unique_name = unique_index(ctx, LITELLM_DATABASE)?;
    if unique_name.is_empty() {
        return Err(fail(
            ctx,
            &format!("the guarded retry did not restore the unique index on {UNIQUE_TABLE}"),
        ));
    }
    let upgraded_dump = ctx.scratch_root.join("schema-upgraded.sql");
    dump_schema(ctx, LITELLM_DATABASE, &upgraded_dump)?;
    step(
        ctx,
        "asserting the guarded retry restored the first-run catalog",
    );
    compare_dumps(
        &first_dump,
        &upgraded_dump,
        &ctx.scratch_root.join("schema-upgraded.diff"),
        "the guarded retry left a different catalog than the first run; the retry must only re-add the unique constraint",
    )?;

    step(
        ctx,
        &format!("creating the duplicate unique-key fixture database {UNIQUE_FIXTURE_DATABASE}"),
    );
    if !pg_psql(
        ctx,
        "postgres",
        &[
            "--command".to_string(),
            format!("CREATE DATABASE \"{UNIQUE_FIXTURE_DATABASE}\" OWNER \"{MIGRATION_ROLE}\""),
        ],
    )?
    .status
    .success()
    {
        return Err(fail(
            ctx,
            &format!(
                "could not create the duplicate unique-key fixture database '{UNIQUE_FIXTURE_DATABASE}'"
            ),
        ));
    }
    run_init(
        ctx,
        "unique fixture first run",
        UNIQUE_FIXTURE_DATABASE,
        &ctx.scratch_root.join("unique-fixture-first.log"),
    )?;
    let fixture_unique = unique_index(ctx, UNIQUE_FIXTURE_DATABASE)?;
    if fixture_unique.is_empty() {
        return Err(fail(
            ctx,
            &format!(
                "the unique fixture first run created no unique index on {UNIQUE_TABLE}; the duplicate assertion cannot run"
            ),
        ));
    }
    step(
        ctx,
        &format!("seeding duplicate {UNIQUE_TABLE} rows in {UNIQUE_FIXTURE_DATABASE}"),
    );
    let seed = psql_output(
        ctx,
        MIGRATION_ROLE,
        UNIQUE_FIXTURE_DATABASE,
        &[
            "--command".to_string(),
            format!("DROP INDEX \"{fixture_unique}\""),
            "--command".to_string(),
            "INSERT INTO \"LiteLLM_VerificationToken\" (token, models) VALUES ('litellm-db-init-duplicate-token', '{}')".to_string(),
            "--command".to_string(),
            format!("INSERT INTO \"{UNIQUE_TABLE}\" (id, jwt_issuer, jwt_claim_name, jwt_claim_value, token, is_active, created_at, updated_at) VALUES ('litellm-db-init-duplicate-1', 'issuer', 'sub', 'subject', 'litellm-db-init-duplicate-token', true, now(), now())"),
            "--command".to_string(),
            format!("INSERT INTO \"{UNIQUE_TABLE}\" (id, jwt_issuer, jwt_claim_name, jwt_claim_value, token, is_active, created_at, updated_at) VALUES ('litellm-db-init-duplicate-2', 'issuer', 'sub', 'subject', 'litellm-db-init-duplicate-token', true, now(), now())"),
        ],
    )?;
    if !seed.status.success() {
        return Err(fail(
            ctx,
            &format!("could not seed duplicate {UNIQUE_TABLE} rows in {UNIQUE_FIXTURE_DATABASE}"),
        ));
    }
    step(
        ctx,
        "asserting the duplicate unique-key fixture fails the guarded retry",
    );
    let duplicate_log = ctx.scratch_root.join("unique-fixture-duplicate.log");
    let duplicate_output = Command::new(&litellm_db_init)
        .env("DATABASE_URL", database_url(ctx, UNIQUE_FIXTURE_DATABASE))
        .env("PGDATABASE", UNIQUE_FIXTURE_DATABASE)
        .env("PGHOST", &ctx.socket_dir)
        .env("PGPORT", &ctx.pg_port)
        .env("PGUSER", MIGRATION_ROLE)
        .env("HOME", ctx.scratch_root.join("home"))
        .env("CHECKPOINT_DISABLE", "1")
        .env("PRISMA_HIDE_UPDATE_MESSAGE", "1")
        .env("LC_ALL", "C")
        .output()
        .map_err(|error| format!("failed to run {litellm_db_init}: {error}"))?;
    let mut duplicate_combined = duplicate_output.stdout.clone();
    duplicate_combined.extend_from_slice(&duplicate_output.stderr);
    let _ = fs::write(&duplicate_log, &duplicate_combined);
    if duplicate_output.status.success() {
        let _ = io::stderr().write_all(&duplicate_combined);
        return Err(fail(
            ctx,
            &format!(
                "litellm-db-init accepted the unique-constraint warning even though duplicate {UNIQUE_TABLE} rows exist; the database must reject the constraint instead of the retry deleting rows"
            ),
        ));
    }
    let _ = io::stderr().write_all(&duplicate_combined);
    let duplicate_rows = pg_scalar(
        ctx,
        UNIQUE_FIXTURE_DATABASE,
        &format!("SELECT count(*) FROM \"{UNIQUE_TABLE}\""),
    )?;
    if duplicate_rows != "2" {
        return Err(fail(
            ctx,
            &format!(
                "the guarded retry changed the duplicate {UNIQUE_TABLE} rows (found {duplicate_rows} rows, expected 2); accepting the warning must never drop rows (Requirement 7.8)"
            ),
        ));
    }
    step(
        ctx,
        &format!("dropping the duplicate unique-key fixture database {UNIQUE_FIXTURE_DATABASE}"),
    );
    if !pg_psql(
        ctx,
        "postgres",
        &[
            "--command".to_string(),
            format!("DROP DATABASE \"{UNIQUE_FIXTURE_DATABASE}\""),
        ],
    )?
    .status
    .success()
    {
        return Err(fail(
            ctx,
            &format!(
                "could not drop the duplicate unique-key fixture database '{UNIQUE_FIXTURE_DATABASE}'"
            ),
        ));
    }

    step(
        ctx,
        &format!("creating the destructive fixture database {FIXTURE_DATABASE}"),
    );
    if !pg_psql(
        ctx,
        "postgres",
        &[
            "--command".to_string(),
            format!("CREATE DATABASE \"{FIXTURE_DATABASE}\" OWNER \"{MIGRATION_ROLE}\""),
        ],
    )?
    .status
    .success()
    {
        return Err(fail(
            ctx,
            &format!("could not create the destructive fixture database '{FIXTURE_DATABASE}'"),
        ));
    }
    run_init(
        ctx,
        "first fixture run",
        FIXTURE_DATABASE,
        &ctx.scratch_root.join("fixture-first.log"),
    )?;
    step(
        ctx,
        &format!(
            "adding the non-empty fixture table {FIXTURE_TABLE} the pinned schema does not declare"
        ),
    );
    let fixture = psql_output(
        ctx,
        MIGRATION_ROLE,
        FIXTURE_DATABASE,
        &[
            "--command".to_string(),
            format!("CREATE TABLE \"{FIXTURE_TABLE}\" (id integer PRIMARY KEY)"),
            "--command".to_string(),
            format!("INSERT INTO \"{FIXTURE_TABLE}\" (id) VALUES (1)"),
        ],
    )?;
    if !fixture.status.success() {
        return Err(fail(
            ctx,
            &format!(
                "could not add the destructive fixture table {FIXTURE_TABLE} as {MIGRATION_ROLE}"
            ),
        ));
    }
    step(
        ctx,
        "asserting the destructive fixture change fails the installed script",
    );
    let fixture_rerun_log = ctx.scratch_root.join("fixture-destructive.log");
    let fixture_output = Command::new(&litellm_db_init)
        .env("DATABASE_URL", database_url(ctx, FIXTURE_DATABASE))
        .env("PGDATABASE", FIXTURE_DATABASE)
        .env("PGHOST", &ctx.socket_dir)
        .env("PGPORT", &ctx.pg_port)
        .env("PGUSER", MIGRATION_ROLE)
        .env("HOME", ctx.scratch_root.join("home"))
        .env("CHECKPOINT_DISABLE", "1")
        .env("PRISMA_HIDE_UPDATE_MESSAGE", "1")
        .env("LC_ALL", "C")
        .output()
        .map_err(|error| format!("failed to run {litellm_db_init}: {error}"))?;
    let mut fixture_combined = fixture_output.stdout.clone();
    fixture_combined.extend_from_slice(&fixture_output.stderr);
    let _ = fs::write(&fixture_rerun_log, &fixture_combined);
    if fixture_output.status.success() {
        let _ = io::stderr().write_all(&fixture_combined);
        return Err(fail(
            ctx,
            &format!(
                "litellm-db-init succeeded on a fixture database whose schema would drop the non-empty table {FIXTURE_TABLE}; the script must not pass --accept-data-loss or --force-reset (Requirement 7.8)"
            ),
        ));
    }
    let _ = io::stderr().write_all(&fixture_combined);
    let fixture_text = String::from_utf8_lossy(&fixture_combined).to_string();
    if !fixture_text.contains(FIXTURE_TABLE) {
        return Err(fail(
            ctx,
            &format!(
                "the failed litellm-db-init run did not name the destructive table {FIXTURE_TABLE}; the failure must name the change instead of dropping the data (Requirement 7.8)"
            ),
        ));
    }
    if !fixture_text.contains("data loss") {
        return Err(fail(
            ctx,
            "the failed litellm-db-init run did not report the change as data loss; the destructive fixture was rejected for another reason (Requirement 7.8)",
        ));
    }
    step(
        ctx,
        "asserting the failed run left the fixture data and the real database intact",
    );
    let fixture_rows = pg_scalar(
        ctx,
        FIXTURE_DATABASE,
        &format!("SELECT count(*) FROM \"{FIXTURE_TABLE}\""),
    )?;
    if fixture_rows != "1" {
        return Err(fail(
            ctx,
            &format!(
                "the failed litellm-db-init run dropped or changed the destructive fixture row (found {fixture_rows} rows); a destructive change must fail without touching the database (Requirement 7.8)"
            ),
        ));
    }
    let real_tables = pg_scalar(
        ctx,
        LITELLM_DATABASE,
        "SELECT count(*) FROM pg_tables WHERE schemaname = 'public'",
    )?;
    let real_views = pg_scalar(
        ctx,
        LITELLM_DATABASE,
        "SELECT count(*) FROM pg_views WHERE schemaname = 'public'",
    )?;
    if real_tables != EXPECTED_TABLES.to_string() || real_views != EXPECTED_VIEWS.len().to_string()
    {
        return Err(fail(
            ctx,
            &format!(
                "the destructive fixture run changed the real {LITELLM_DATABASE} (tables {real_tables}/{EXPECTED_TABLES}, views {real_views}/{}); the fixture must live in its own database (Requirement 7.8)",
                EXPECTED_VIEWS.len()
            ),
        ));
    }
    step(
        ctx,
        &format!("dropping the destructive fixture database {FIXTURE_DATABASE}"),
    );
    if !pg_psql(
        ctx,
        "postgres",
        &[
            "--command".to_string(),
            format!("DROP DATABASE \"{FIXTURE_DATABASE}\""),
        ],
    )?
    .status
    .success()
    {
        return Err(fail(
            ctx,
            &format!("could not drop the destructive fixture database '{FIXTURE_DATABASE}'"),
        ));
    }
    step(ctx, "all schema-initialization assertions passed");
    Ok(())
}

fn main() {
    let mode = env::args().nth(1).unwrap_or_default();
    if mode != "postgres-scratch" && mode != "litellm-db-init" {
        eprintln!("usage: postgres-contract <postgres-scratch|litellm-db-init>");
        std::process::exit(2);
    }
    let ctx = match context(&mode) {
        Ok(ctx) => ctx,
        Err(error) => {
            eprintln!("{mode}: FAILED: {error}");
            std::process::exit(1);
        }
    };
    let result = if mode == "postgres-scratch" {
        run_postgres_scratch(&ctx)
    } else {
        run_litellm_db_init(&ctx)
    };
    match result {
        Ok(()) => {
            stop_cluster(&ctx);
            std::process::exit(0);
        }
        Err(error) => {
            if !error.is_empty() {
                eprintln!("{}: FAILED: {error}", mode_prefix(&ctx.mode));
            }
            print_server_log(&ctx);
            stop_cluster(&ctx);
            std::process::exit(1);
        }
    }
}
