use std::env;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const VERSION: &str = "0.1.0";
const USAGE: &str = r#"git cache-clone — create isolated Git clones from a local base-branch cache

USAGE:
  git cache-clone refresh --repo <url> [--branch <name>] [--cache-root <path>]
  git cache-clone clone --repo <url> [--dest <path>] [--branch <name>] [--cache-root <path>] [--clone-root <path>] [--no-lfs-hydration]
  git cache-clone --help
  git cache-clone --version

COMMANDS:
  refresh       Create or update the local bare cache for a repository.
  clone         Create an isolated working clone from the local cache.

OPTIONS:
  --repo        Upstream repository URL.
  --branch      Base branch name. Defaults to the configured branch or main.
  --cache-root  Cache state root. Defaults to XDG state.
  --dest        Destination path for clone.
  --clone-root  Root directory for generated clone destinations.
  --no-lfs-hydration
                Skip explicit Git LFS fetch/checkout after clone creation.
  --help, -h    Print this help and exit 0.
  --version     Print the command version and exit 0.

FAILURE CONTRACT:
  [git-cache-clone: <label>] <detail>

  Labels currently emitted by the command:
    invalid_arguments
    cache_fetch_failed
    cache_lock_failed
    unsafe_destination
    clone_failed
    remote_rewrite_failed
    checkout_failed
    lfs_hydration_failed
    isolation_check_failed
"#;

#[derive(Default)]
struct Options {
    repo: String,
    branch: String,
    cache_root: PathBuf,
    clone_root: PathBuf,
    dest: Option<PathBuf>,
    hydrate: bool,
}
fn failure(label: &str, detail: impl AsRef<str>) -> ! {
    eprintln!("[git-cache-clone: {label}] {}", detail.as_ref());
    std::process::exit(1)
}
fn option_value(args: &[String], i: usize, name: &str) -> Result<String, String> {
    args.get(i + 1)
        .filter(|v| !v.is_empty() && !v.starts_with("--"))
        .cloned()
        .ok_or_else(|| format!("{name} requires a value; see --help"))
}
fn defaults() -> (String, PathBuf, PathBuf) {
    let branch = env::var("GIT_CLONE_ISOLATION_DEFAULT_BRANCH")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "main".into());
    let cache = env::var_os("GIT_CLONE_ISOLATION_CACHE_ROOT")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("XDG_STATE_HOME").unwrap_or_else(|| {
                PathBuf::from(env::var_os("HOME").unwrap_or_default())
                    .join(".local/state")
                    .into_os_string()
            }))
            .join("git-clone-isolation")
        });
    let clone = env::var_os("GIT_CLONE_ISOLATION_CLONE_ROOT")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env::var_os("HOME").unwrap_or_default()).join("scratch"));
    (branch, cache, clone)
}
fn normalized(value: &str, allowed: impl Fn(char) -> bool) -> String {
    let mut out = String::new();
    let mut invalid = false;
    for c in value.chars() {
        if allowed(c) {
            if invalid && !out.is_empty() {
                out.push('-');
            }
            out.push(c);
            invalid = false;
        } else {
            invalid = true;
        }
    }
    if invalid && !out.is_empty() {
        out.push('-');
    }
    out
}
fn repo_slug(repo: &str) -> String {
    let name = repo
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .strip_suffix(".git")
        .unwrap_or_else(|| repo.trim_end_matches('/').rsplit('/').next().unwrap_or(""));
    let lower = name.to_ascii_lowercase();
    let slug = normalized(&lower, |c| c.is_ascii_alphanumeric() || ".-_".contains(c));
    if slug.is_empty() {
        "repository".into()
    } else {
        slug
    }
}
fn cache_relative_path(repo: &str) -> String {
    let mut value = repo.to_string();
    if let Some((_, rest)) = value.split_once("://") {
        if value.starts_with("http://")
            || value.starts_with("https://")
            || value.starts_with("ssh://")
        {
            value = if repo.starts_with("ssh://") {
                rest.split_once('@').map_or(rest, |(_, p)| p).into()
            } else {
                rest.into()
            };
        }
    } else if let Some(rest) = value.strip_prefix("file://") {
        value = format!("local/{rest}");
    } else if value.starts_with('/') {
        value = format!("local/{value}");
    } else if let Some((_, address)) = value.split_once('@')
        && let Some((host, path)) = address.split_once(':')
    {
        value = format!("{host}/{path}");
    }
    if let Some((before, _)) = value.split_once('?') {
        value = before.into();
    }
    if let Some((before, _)) = value.split_once('#') {
        value = before.into();
    }
    value = value
        .trim_end_matches('/')
        .strip_suffix(".git")
        .unwrap_or(value.trim_end_matches('/'))
        .into();
    value = normalized(&value, |c| c.is_ascii_alphanumeric() || "._/-".contains(c));
    while value.contains("..") {
        value = value.replace("..", "-");
    }
    while value.contains("//") {
        value = value.replace("//", "/");
    }
    value = value.trim_start_matches('/').into();
    if value.is_empty() {
        "repository".into()
    } else {
        value
    }
}
fn cache_path(repo: &str, root: &Path) -> PathBuf {
    root.join(cache_relative_path(repo))
}
fn run(program: &str, args: &[&OsStr], cwd: Option<&Path>, quiet: bool) -> Result<Output, String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    if let Some(path) = cwd {
        cmd.current_dir(path);
    }
    let output = cmd.output().map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(output)
    } else {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if quiet {
            String::new()
        } else if detail.is_empty() {
            String::from_utf8_lossy(&output.stdout).trim().to_string()
        } else {
            detail
        })
    }
}
fn git(args: &[&str], cwd: Option<&Path>, quiet: bool) -> Result<Output, String> {
    run(
        "git",
        &args.iter().map(OsStr::new).collect::<Vec<_>>(),
        cwd,
        quiet,
    )
}
fn refresh(repo: &str, branch: &str, root: &Path, path: &Path) {
    let parent = path.parent().unwrap_or(root);
    fs::create_dir_all(parent).unwrap_or_else(|_| {
        failure(
            "cache_fetch_failed",
            format!("failed to create cache parent: {}", parent.display()),
        )
    });
    let lock = PathBuf::from(format!("{}.lock", path.display()));
    fs::create_dir(&lock).unwrap_or_else(|_| {
        failure(
            "cache_lock_failed",
            format!(
                "cache lock already held for {}: {}",
                path.display(),
                lock.display()
            ),
        )
    });
    let temp = tempfile(parent, ".refresh.").unwrap_or_else(|_| {
        failure(
            "cache_fetch_failed",
            format!(
                "failed to create temporary cache under {}",
                parent.display()
            ),
        )
    });
    let cache = temp.join("cache.git");
    let steps: Vec<(Vec<String>, String)> = vec![
        (
            vec!["init".into(), "--bare".into(), cache.display().to_string()],
            format!("failed to initialize temporary bare cache for {repo}"),
        ),
        (
            vec![
                format!("--git-dir={}", cache.display()),
                "remote".into(),
                "add".into(),
                "origin".into(),
                repo.into(),
            ],
            format!("failed to configure origin for {repo}"),
        ),
        (
            vec![
                format!("--git-dir={}", cache.display()),
                "fetch".into(),
                "--no-tags".into(),
                "origin".into(),
                format!("+refs/heads/{branch}:refs/heads/{branch}"),
            ],
            format!(
                "failed to fetch branch '{branch}' from {repo}; existing cache preserved at {}",
                path.display()
            ),
        ),
        (
            vec![
                format!("--git-dir={}", cache.display()),
                "symbolic-ref".into(),
                "HEAD".into(),
                format!("refs/heads/{branch}"),
            ],
            format!(
                "failed to set cache HEAD to branch '{branch}'; existing cache preserved at {}",
                path.display()
            ),
        ),
    ];
    for (args, detail) in steps {
        let refs = args.iter().map(OsStr::new).collect::<Vec<_>>();
        if run("git", &refs, None, true).is_err() {
            let _ = fs::remove_dir_all(&temp);
            let _ = fs::remove_dir(&lock);
            failure("cache_fetch_failed", detail);
        }
    }
    let backup = PathBuf::from(format!(
        "{}.previous.{}",
        path.display(),
        std::process::id()
    ));
    if path.exists() {
        fs::rename(path, &backup).unwrap_or_else(|_| {
            let _ = fs::remove_dir_all(&temp);
            let _ = fs::remove_dir(&lock);
            failure(
                "cache_fetch_failed",
                format!(
                    "failed to preserve existing cache before refresh: {}",
                    path.display()
                ),
            )
        });
    }
    if fs::rename(&cache, path).is_err() {
        if backup.exists() {
            let _ = fs::rename(&backup, path);
        }
        let _ = fs::remove_dir_all(&temp);
        let _ = fs::remove_dir(&lock);
        failure(
            "cache_fetch_failed",
            format!(
                "failed to install refreshed cache; existing cache preserved at {}",
                path.display()
            ),
        );
    }
    let _ = fs::remove_dir_all(temp);
    if backup.exists() {
        let _ = fs::remove_dir_all(backup);
    }
    fs::remove_dir(&lock).unwrap_or_else(|_| {
        failure(
            "cache_lock_failed",
            format!(
                "failed to release cache lock for {}: {}",
                path.display(),
                lock.display()
            ),
        )
    });
}
fn tempfile(parent: &Path, prefix: &str) -> std::io::Result<PathBuf> {
    for n in 0..1000 {
        let p = parent.join(format!("{prefix}{}-{n}", std::process::id()));
        let mut builder = fs::DirBuilder::new();
        builder.mode(0o700);
        match builder.create(&p) {
            Ok(()) => return Ok(p),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("temporary directory collisions"))
}
fn safe_dest(dest: &Path, cache_root: &Path) {
    let text = dest.to_string_lossy();
    let root = cache_root.to_string_lossy();
    if text.is_empty() || text == "/" {
        failure(
            "unsafe_destination",
            format!("destination is unsafe: {text}"),
        );
    }
    if text == root || text.starts_with(&format!("{root}/")) {
        failure(
            "unsafe_destination",
            format!("destination must not be inside cache root: dest={text} cache-root={root}"),
        );
    }
    if fs::symlink_metadata(dest).is_ok_and(|m| m.file_type().is_symlink()) {
        failure(
            "unsafe_destination",
            format!("destination must not be a symlink: {text}"),
        );
    }
    if dest.exists() && !dest.is_dir() {
        failure(
            "unsafe_destination",
            format!("destination exists and is not a directory: {text}"),
        );
    }
    if dest.is_dir() && fs::read_dir(dest).is_ok_and(|mut d| d.next().is_some()) {
        failure(
            "unsafe_destination",
            format!("destination is not empty: {text}"),
        );
    }
}
fn clone(repo: &str, branch: &str, cache_root: &Path, cache: &Path, dest: &Path, hydrate: bool) {
    safe_dest(dest, cache_root);
    let parent = dest.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(parent).unwrap_or_else(|_| {
        failure(
            "clone_failed",
            format!(
                "step=prepare_destination dest={} failed to create parent directory: {}",
                dest.display(),
                parent.display()
            ),
        )
    });
    let staging = tempfile(parent, ".git-cache-clone.").unwrap_or_else(|_| {
        failure(
            "clone_failed",
            format!(
                "step=prepare_staging dest={} failed to create staging directory",
                dest.display()
            ),
        )
    });
    fs::remove_dir(&staging).unwrap();
    let output = Command::new("git")
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .args([
            "clone",
            "--no-local",
            "--single-branch",
            "--branch",
            branch,
            "--reference-if-able",
        ])
        .arg(cache)
        .args(["--dissociate"])
        .arg(cache)
        .arg(&staging)
        .output();
    if let Err(e) = output {
        let _ = fs::remove_dir_all(&staging);
        failure(
            "clone_failed",
            format!(
                "step=clone_from_cache dest={} cache={} branch={} detail={e}",
                dest.display(),
                cache.display(),
                branch
            ),
        );
    }
    let output = output.unwrap();
    if !output.status.success() {
        let _ = fs::remove_dir_all(&staging);
        failure(
            "clone_failed",
            format!(
                "step=clone_from_cache dest={} cache={} branch={} detail={}",
                dest.display(),
                cache.display(),
                branch,
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        );
    }
    if git(&["remote", "set-url", "origin", repo], Some(&staging), true).is_err() {
        let _ = fs::remove_dir_all(&staging);
        failure(
            "remote_rewrite_failed",
            format!("step=remote_set_url dest={} origin={repo}", dest.display()),
        );
    }
    let checkout = Command::new("git")
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .args(["-C"])
        .arg(&staging)
        .args(["checkout", branch])
        .output();
    if !checkout.as_ref().is_ok_and(|o| o.status.success()) {
        let detail = checkout
            .map(|o| String::from_utf8_lossy(&o.stderr).trim().to_string())
            .unwrap_or_default();
        let _ = fs::remove_dir_all(&staging);
        failure(
            "checkout_failed",
            format!(
                "step=checkout dest={} branch={branch} detail={detail}",
                dest.display()
            ),
        );
    }
    if hydrate {
        for (args, step) in [
            (
                vec!["lfs", "install", "--local", "--skip-repo"],
                "lfs_install",
            ),
            (vec!["lfs", "fetch", "origin", branch], "lfs_fetch"),
            (vec!["lfs", "checkout"], "lfs_checkout"),
        ] {
            let result = Command::new("git")
                .args(["-C"])
                .arg(&staging)
                .args(args)
                .output();
            if !result.as_ref().is_ok_and(|o| o.status.success()) {
                let detail = result
                    .map(|o| String::from_utf8_lossy(&o.stderr).trim().to_string())
                    .unwrap_or_default();
                let _ = fs::remove_dir_all(&staging);
                failure(
                    "lfs_hydration_failed",
                    format!(
                        "step={step} dest={} branch={branch} detail={detail}",
                        dest.display()
                    ),
                );
            }
        }
    }
    if dest.is_dir() && fs::remove_dir(dest).is_err() {
        let _ = fs::remove_dir_all(&staging);
        failure(
            "unsafe_destination",
            format!(
                "destination became non-empty before install: {}",
                dest.display()
            ),
        );
    }
    if fs::rename(&staging, dest).is_err() {
        let _ = fs::remove_dir_all(&staging);
        failure(
            "clone_failed",
            format!(
                "step=install_clone dest={} staging={}",
                dest.display(),
                staging.display()
            ),
        );
    }
    if !dest.join(".git").is_dir() {
        failure(
            "isolation_check_failed",
            format!(
                "step=verify_git_dir dest={} expected independent .git directory",
                dest.display()
            ),
        );
    }
    if dest.join(".git/objects/info/alternates").exists() {
        failure(
            "isolation_check_failed",
            format!(
                "step=verify_no_alternates dest={} alternates={}",
                dest.display(),
                dest.join(".git/objects/info/alternates").display()
            ),
        );
    }
}
fn parse(subcommand: &str, args: &[String]) -> Options {
    let (branch, cache_root, clone_root) = defaults();
    let mut o = Options {
        branch,
        cache_root,
        clone_root,
        hydrate: true,
        ..Options::default()
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--repo" => {
                o.repo = option_value(args, i, "--repo")
                    .unwrap_or_else(|error| failure("invalid_arguments", error));
                i += 2
            }
            "--branch" => {
                o.branch = option_value(args, i, "--branch")
                    .unwrap_or_else(|error| failure("invalid_arguments", error));
                i += 2
            }
            "--cache-root" => {
                o.cache_root = option_value(args, i, "--cache-root")
                    .unwrap_or_else(|error| failure("invalid_arguments", error))
                    .into();
                i += 2
            }
            "--dest" if subcommand == "clone" => {
                o.dest = Some(
                    option_value(args, i, "--dest")
                        .unwrap_or_else(|error| failure("invalid_arguments", error))
                        .into(),
                );
                i += 2
            }
            "--clone-root" if subcommand == "clone" => {
                o.clone_root = option_value(args, i, "--clone-root")
                    .unwrap_or_else(|error| failure("invalid_arguments", error))
                    .into();
                i += 2
            }
            "--no-lfs-hydration" if subcommand == "clone" => {
                o.hydrate = false;
                i += 1
            }
            "--help" | "-h" => {
                print!("{USAGE}");
                std::process::exit(0)
            }
            value if value.starts_with("--") => failure(
                "invalid_arguments",
                format!("unknown {subcommand} option: {value} (try --help)"),
            ),
            value => failure(
                "invalid_arguments",
                format!("unexpected {subcommand} argument: {value} (try --help)"),
            ),
        }
    }
    if o.repo.is_empty() {
        failure(
            "invalid_arguments",
            format!("{subcommand} requires --repo <url>; see --help"),
        );
    }
    o
}
fn main() {
    let args = env::args().skip(1).collect::<Vec<_>>();
    match args.first().map(String::as_str) {
        Some("--help" | "-h") => print!("{USAGE}"),
        Some("--version") => println!("git-cache-clone {VERSION}"),
        Some("refresh") => {
            let o = parse("refresh", &args[1..]);
            let path = cache_path(&o.repo, &o.cache_root);
            refresh(&o.repo, &o.branch, &o.cache_root, &path);
            println!(
                "git-cache-clone: refreshed cache repo={} branch={} cache-root={} cache-path={}",
                o.repo,
                o.branch,
                o.cache_root.display(),
                path.display()
            );
        }
        Some("clone") => {
            let o = parse("clone", &args[1..]);
            let dest = o
                .dest
                .unwrap_or_else(|| o.clone_root.join(repo_slug(&o.repo)));
            let path = cache_path(&o.repo, &o.cache_root);
            clone(&o.repo, &o.branch, &o.cache_root, &path, &dest, o.hydrate);
            println!(
                "git-cache-clone: cloned repo={} branch={} dest={} cache-root={} clone-root={} cache-path={} lfs-hydration={}",
                o.repo,
                o.branch,
                dest.display(),
                o.cache_root.display(),
                o.clone_root.display(),
                path.display(),
                if o.hydrate { 1 } else { 0 }
            );
        }
        None => {
            eprint!("{USAGE}");
            failure("invalid_arguments", "subcommand required; see --help");
        }
        Some(v) => failure(
            "invalid_arguments",
            format!("unknown subcommand: {v} (try --help)"),
        ),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    #[test]
    fn tempfile_is_private() {
        let parent =
            env::temp_dir().join(format!("git-clone-isolation-test-{}", std::process::id()));
        fs::create_dir_all(&parent).unwrap();
        let path = tempfile(&parent, ".private.").unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o700
        );
        fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn repo_slug_normalizes_and_falls_back() {
        assert_eq!(
            repo_slug("https://github.com/Shopify/globaldb-yugabyte.git"),
            "globaldb-yugabyte"
        );
        assert_eq!(repo_slug("/"), "repository");
    }
    #[test]
    fn cache_paths_match_git_hosts_and_local_paths() {
        assert_eq!(
            cache_relative_path("https://github.com/Shopify/repo.git"),
            "github.com/Shopify/repo"
        );
        assert_eq!(
            cache_relative_path("git@github.com:Shopify/repo.git"),
            "github.com/Shopify/repo"
        );
        assert_eq!(cache_relative_path("/tmp/repo.git"), "local/tmp/repo");
    }
    #[test]
    fn normalization_collapses_disallowed_runs() {
        assert_eq!(normalized("a ?# b", |c| c.is_ascii_alphanumeric()), "a-b");
    }
    #[test]
    fn option_value_rejects_missing_and_option_like_values() {
        assert_eq!(
            option_value(&["--repo".into(), "origin".into()], 0, "--repo"),
            Ok("origin".into())
        );
        assert_eq!(
            option_value(&["--repo".into()], 0, "--repo"),
            Err("--repo requires a value; see --help".into())
        );
        assert_eq!(
            option_value(&["--repo".into(), "--branch".into()], 0, "--repo"),
            Err("--repo requires a value; see --help".into())
        );
    }
    #[test]
    fn cache_identity_strips_query_fragment_and_rejects_empty_identity() {
        assert_eq!(
            cache_relative_path("https://example.test/team/repo.git?token=x#readme"),
            "example.test/team/repo"
        );
        assert_eq!(cache_relative_path(""), "repository");
    }
}
