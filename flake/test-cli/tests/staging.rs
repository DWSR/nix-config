mod support;

use nix_config::nixtest_stage_inputs::{self, StageOptions};
use regex::Regex;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use support::*;

const SYSTEM: &str = "aarch64-darwin";
const AREA: &str = "home-base";
const CHECK: &str = "nixtest-tailscale-serve";
const APP: &str = "nixtest-eval-tailscale-serve";

fn root_identity() -> Value {
    json!({
        "type": "gitlab",
        "owner": "TECHNOFAB",
        "repo": "nixtest",
        "rev": "1".repeat(40),
        "dir": "lib",
        "narHash": format!("sha256-{}{}", "A".repeat(43), "="),
    })
}

fn updated_identity() -> Value {
    json!({
        "type": "gitlab",
        "owner": "TECHNOFAB",
        "repo": "nixtest",
        "rev": "2".repeat(40),
        "dir": "lib",
        "narHash": format!("sha256-{}{}", "B".repeat(43), "="),
    })
}

fn fake_source() -> String {
    format!("/nix/store/{}-source", "a".repeat(32))
}

fn fake_check() -> String {
    format!("/nix/store/{}-nixtest-contract", "b".repeat(32))
}

fn fake_app() -> String {
    format!("/nix/store/{}-nixtest-eval-tailscale-serve", "c".repeat(32))
}

fn fake_revision() -> String {
    format!("sha256-{}{}", "R".repeat(43), "=")
}

const FAKE_NIX: &str = r##"#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >> "$FAKE_NIX_LOG"
if [[ "$1" == "--store" ]]; then
  shift 2
fi
case "$1" in
  flake)
    if [[ "$2" == "metadata" ]]; then
      printf '{"locked":{"narHash":"%s"}}\n' "$FAKE_NIX_REVISION"
    else
      printf '{"path":"%s"}\n' "$FAKE_NIX_SOURCE"
    fi
    ;;
  eval)
    printf '%s\n' "$FAKE_NIX_APP_PROGRAM"
    ;;
  path-info)
    exit 0
    ;;
  build)
    if [[ "$*" == *"#checks."* ]]; then
      printf '%s\n' "$FAKE_NIX_CHECK_OUTPUT"
    else
      printf '%s\n' "$FAKE_NIX_APP_PROGRAM"
    fi
    ;;
  *)
    printf 'unexpected nix invocation: %s\n' "$*" >&2
    exit 9
    ;;
esac
"##;

fn write_lock(path: &Path, identity: &Value) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    save_json(
        path,
        &json!({
            "nodes": {"nixtest": {"locked": identity}},
            "root": "root",
            "version": 7,
        }),
    );
}

fn snapshot(root: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    fn walk(root: &Path, current: &Path, files: &mut std::collections::BTreeMap<String, Vec<u8>>) {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(current)
            .map(|items| items.filter_map(Result::ok).map(|e| e.path()).collect())
            .unwrap_or_default();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                walk(root, &path, files);
            } else {
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .to_string();
                files.insert(rel, std::fs::read(&path).unwrap());
            }
        }
    }
    walk(root, root, &mut files);
    files
}

fn find_manifests(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    fn walk(current: &Path, found: &mut Vec<PathBuf>) {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(current)
            .map(|items| items.filter_map(Result::ok).map(|e| e.path()).collect())
            .unwrap_or_default();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                walk(&path, found);
            } else if path
                .file_name()
                .map(|name| name == "manifest.json")
                .unwrap_or(false)
            {
                found.push(path);
            }
        }
    }
    walk(root, &mut found);
    found
}

struct StagingFixture {
    temp: TempDir,
    base: PathBuf,
    repo: PathBuf,
    cache: PathBuf,
    bin_dir: PathBuf,
    fake_nix: PathBuf,
    log: PathBuf,
}

impl StagingFixture {
    fn new() -> Self {
        let temp = TempDir::new("staging");
        let base = temp.path.clone();
        let repo = base.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let cache = base.join("cache");
        let bin_dir = base.join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let fake_nix = bin_dir.join("nix");
        write_executable(&fake_nix, FAKE_NIX);
        let log = base.join("nix-args.log");
        let fx = Self {
            temp,
            base,
            repo,
            cache,
            bin_dir,
            fake_nix,
            log,
        };
        fx.write_repo(None, None);
        fx
    }

    fn write_repo(&self, root: Option<&Value>, home_base: Option<&Value>) {
        let root_value = root.cloned().unwrap_or_else(root_identity);
        write_lock(&self.repo.join("flake.lock"), &root_value);
        let home_value = home_base
            .cloned()
            .or_else(|| root.cloned())
            .unwrap_or_else(root_identity);
        write_lock(&self.repo.join("flakes/home-base/flake.lock"), &home_value);
    }

    fn existing(&self) -> Vec<String> {
        vec![fake_source(), fake_check(), fake_app()]
    }

    fn run_args(
        &self,
        args: &[String],
        existing: Option<&[String]>,
        extra_env: &[(&str, &str)],
    ) -> Output {
        let existing: Vec<String> = match existing {
            Some(values) => values.to_vec(),
            None => self.existing(),
        };
        let mut command = Command::new(nix_config_bin());
        command.args(args);
        command.envs([
            ("FAKE_NIX_LOG", self.log.to_string_lossy().to_string()),
            ("FAKE_NIX_SOURCE", fake_source()),
            ("FAKE_NIX_CHECK_OUTPUT", fake_check()),
            ("FAKE_NIX_APP_PROGRAM", fake_app()),
            ("FAKE_NIX_REVISION", fake_revision()),
            ("NIXTEST_STAGE_TEST_PATHS", existing.join(":")),
        ]);
        for (key, value) in extra_env {
            command.env(key, value);
        }
        command.output().expect("staging binary runs")
    }

    fn stage_args(&self, extra: &[&str]) -> Vec<String> {
        let mut args = vec![
            "nixtest-stage-inputs".to_string(),
            "stage".to_string(),
            "--root".to_string(),
            self.repo.to_string_lossy().to_string(),
            "--system".to_string(),
            SYSTEM.to_string(),
            "--cache-dir".to_string(),
            self.cache.to_string_lossy().to_string(),
            "--nix-bin".to_string(),
            self.fake_nix.to_string_lossy().to_string(),
        ];
        args.extend(extra.iter().map(|value| value.to_string()));
        args
    }

    fn stage(
        &self,
        extra: &[&str],
        existing: Option<&[String]>,
        env_extra: &[(&str, &str)],
    ) -> Output {
        self.run_args(&self.stage_args(extra), existing, env_extra)
    }

    fn check_args(&self, extra: &[&str]) -> Vec<String> {
        let mut args = vec![
            "nixtest-stage-inputs".to_string(),
            "check".to_string(),
            "--root".to_string(),
            self.repo.to_string_lossy().to_string(),
            "--system".to_string(),
            SYSTEM.to_string(),
            "--cache-dir".to_string(),
            self.cache.to_string_lossy().to_string(),
            "--nix-bin".to_string(),
            self.fake_nix.to_string_lossy().to_string(),
        ];
        args.extend(extra.iter().map(|value| value.to_string()));
        args
    }

    fn check(&self, existing: Option<&[String]>, extra: &[&str]) -> Output {
        self.run_args(&self.check_args(extra), existing, &[])
    }

    fn manifest_file(&self) -> PathBuf {
        let manifests = find_manifests(&self.cache);
        assert!(!manifests.is_empty(), "manifest written under cache");
        manifests[0].clone()
    }

    fn manifest(&self) -> Value {
        load_json(&self.manifest_file())
    }

    fn nix_calls(&self) -> Vec<String> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect()
    }
}

#[test]
fn staging_stage_writes_the_exact_key_identity_and_paths() {
    let fx = StagingFixture::new();
    let output = fx.stage(&[], None, &[]);
    assert!(output.status.success(), "{}", stderr_text(&output));
    let path = fx.manifest_file();
    assert!(path.is_file());
    let payload = load_json(&path);
    let key = payload["cacheKey"].as_str().unwrap();
    assert_eq!(payload["schemaVersion"], 2);
    assert_eq!(payload["system"], SYSTEM);
    assert_eq!(payload["area"], AREA);
    assert_eq!(payload["check"], CHECK);
    assert_eq!(payload["app"], APP);
    assert_eq!(payload["sourceRevision"], fake_revision());
    assert!(key.starts_with(&format!("{SYSTEM}-nixtest-")));
    assert!(key.contains(&root_identity()["rev"].as_str().unwrap()[..12]));
    assert_eq!(payload["rootIdentity"], root_identity());
    assert_eq!(payload["homeBaseIdentity"], root_identity());
    assert_eq!(payload["sourcePath"], fake_source());
    assert_eq!(payload["checkOutputPath"], fake_check());
    assert_eq!(payload["appProgramPath"], fake_app());
    let mut required: Vec<String> = payload["requiredPaths"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_string())
        .collect();
    required.sort();
    let mut expected = vec![fake_source(), fake_check(), fake_app()];
    expected.sort();
    assert_eq!(required, expected);
    let timestamp = payload["timestamp"].as_str().unwrap();
    let re = Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$").unwrap();
    assert!(re.is_match(timestamp), "{timestamp}");
}

fn staging_key(system: &str, identity: &Value) -> String {
    let fx = StagingFixture::new();
    fx.write_repo(Some(identity), Some(identity));
    let mut args = vec![
        "nixtest-stage-inputs".to_string(),
        "stage".to_string(),
        "--root".to_string(),
        fx.repo.to_string_lossy().to_string(),
        "--system".to_string(),
        system.to_string(),
        "--cache-dir".to_string(),
        fx.cache.to_string_lossy().to_string(),
        "--nix-bin".to_string(),
        fx.fake_nix.to_string_lossy().to_string(),
    ];
    let output = fx.run_args(&args, None, &[]);
    assert!(output.status.success(), "{}", stderr_text(&output));
    let _ = &mut args;
    fx.manifest()["cacheKey"].as_str().unwrap().to_string()
}

#[test]
fn staging_cache_key_changes_with_system_and_both_lock_identities() {
    let same = staging_key(SYSTEM, &root_identity());
    let other_system = staging_key("aarch64-linux", &root_identity());
    let other_identity = staging_key(SYSTEM, &updated_identity());
    assert_ne!(same, other_system);
    assert_ne!(same, other_identity);
}

#[test]
fn staging_stage_refuses_disagreeing_root_and_home_base_identities() {
    let fx = StagingFixture::new();
    fx.write_repo(Some(&root_identity()), Some(&updated_identity()));
    let output = fx.stage(&[], None, &[]);
    assert!(!output.status.success());
    let err = stderr_text(&output);
    assert!(err.contains("disagree"), "{err}");
    assert!(
        err.contains(root_identity()["rev"].as_str().unwrap()),
        "{err}"
    );
    assert!(
        err.contains(updated_identity()["rev"].as_str().unwrap()),
        "{err}"
    );
    assert!(find_manifests(&fx.cache).is_empty());
}

#[test]
fn staging_stage_refuses_a_missing_identity() {
    let fx = StagingFixture::new();
    save_json(
        &fx.repo.join("flake.lock"),
        &json!({"nodes": {}, "root": "root", "version": 7}),
    );
    let output = fx.stage(&[], None, &[]);
    assert!(!output.status.success());
    let err = stderr_text(&output);
    assert!(err.contains("nixtest"), "{err}");
    assert!(err.contains("root"), "{err}");
}

#[test]
fn staging_stage_refuses_an_incomplete_identity() {
    let fx = StagingFixture::new();
    let mut incomplete = root_identity();
    incomplete.as_object_mut().unwrap().remove("narHash");
    fx.write_repo(Some(&incomplete), Some(&incomplete));
    let output = fx.stage(&[], None, &[]);
    assert!(!output.status.success());
    assert!(stderr_text(&output).contains("narHash"));
}

#[test]
fn staging_stage_refuses_a_path_typed_source() {
    let fx = StagingFixture::new();
    let path_identity = {
        let mut value = root_identity();
        value["type"] = json!("path");
        value
    };
    fx.write_repo(Some(&path_identity), Some(&path_identity));
    let output = fx.stage(&[], None, &[]);
    assert!(!output.status.success());
    assert!(stderr_text(&output).contains("immutable"));
}

#[test]
fn staging_stage_uses_no_write_lock_file_and_leaves_locks_unchanged() {
    let fx = StagingFixture::new();
    let before = snapshot(&fx.repo);
    let output = fx.stage(&[], None, &[]);
    assert!(output.status.success(), "{}", stderr_text(&output));
    let calls = fx.nix_calls();
    assert_eq!(calls.len(), 5, "{calls:?}");
    for call in &calls {
        assert!(call.contains("--no-write-lock-file"), "{call}");
    }
    assert_eq!(snapshot(&fx.repo), before);
}

#[test]
fn staging_stage_does_not_touch_the_checkout_cache_or_manifest() {
    let fx = StagingFixture::new();
    let before = snapshot(&fx.repo);
    let output = fx.stage(&[], None, &[]);
    assert!(output.status.success(), "{}", stderr_text(&output));
    assert_eq!(snapshot(&fx.repo), before);
    let manifest = fx.manifest_file();
    assert!(!manifest
        .to_string_lossy()
        .starts_with(&fx.repo.to_string_lossy().to_string()));
}

#[test]
fn staging_offline_flag_propagates_to_every_nested_nix_command() {
    let fx = StagingFixture::new();
    let output = fx.stage(&["--offline"], None, &[]);
    assert!(output.status.success(), "{}", stderr_text(&output));
    let calls = fx.nix_calls();
    assert_eq!(calls.len(), 5, "{calls:?}");
    for call in &calls {
        assert!(call.contains("--offline"), "{call}");
    }
}

#[test]
fn staging_store_flag_targets_every_write_command() {
    let fx = StagingFixture::new();
    let store = format!("local?root={}", fx.base.join("store").to_string_lossy());
    let output = fx.stage(&["--store", &store], None, &[]);
    assert!(output.status.success(), "{}", stderr_text(&output));
    let calls = fx.nix_calls();
    let archive_calls: Vec<&String> = calls
        .iter()
        .filter(|call| call.starts_with("flake archive"))
        .collect();
    let build_calls: Vec<&String> = calls
        .iter()
        .filter(|call| {
            let padded = format!(" {call} ");
            padded.contains(" build ") || padded.contains(" eval ")
        })
        .collect();
    assert_eq!(archive_calls.len(), 1, "{calls:?}");
    assert!(
        !archive_calls[0].contains("--store"),
        "{:?}",
        archive_calls[0]
    );
    assert!(
        archive_calls[0].contains(&format!("--to {store}")),
        "{:?}",
        archive_calls[0]
    );
    assert_eq!(build_calls.len(), 3, "{calls:?}");
    for call in build_calls {
        assert!(call.contains(&format!("--store {store}")), "{call}");
    }
}

#[test]
fn staging_default_cache_dir_is_outside_the_repository() {
    let fx = StagingFixture::new();
    let xdg = fx.base.join("xdg");
    let args = vec![
        "nixtest-stage-inputs".to_string(),
        "stage".to_string(),
        "--root".to_string(),
        fx.repo.to_string_lossy().to_string(),
        "--system".to_string(),
        SYSTEM.to_string(),
        "--nix-bin".to_string(),
        fx.fake_nix.to_string_lossy().to_string(),
    ];
    let output = fx.run_args(&args, None, &[("XDG_CACHE_HOME", xdg.to_str().unwrap())]);
    assert!(output.status.success(), "{}", stderr_text(&output));
    let manifests = find_manifests(&xdg.join("nixtest-stage"));
    assert_eq!(manifests.len(), 1);
    assert!(!manifests[0]
        .to_string_lossy()
        .starts_with(&fx.repo.to_string_lossy().to_string()));
}

#[test]
fn staging_cache_dir_inside_the_repository_is_rejected() {
    let fx = StagingFixture::new();
    let cache_dir = fx.repo.join("worker-cache");
    let output = fx.stage(&["--cache-dir", cache_dir.to_str().unwrap()], None, &[]);
    assert!(!output.status.success());
    assert!(stderr_text(&output).contains("inside the repository"));
    assert!(!cache_dir.exists());
}

#[test]
fn staging_stage_reports_a_named_failure_when_nix_fails() {
    let fx = StagingFixture::new();
    let broken = fx.bin_dir.join("broken-nix");
    write_executable(
        &broken,
        "#!/usr/bin/env bash\nprintf 'nix exploded\\n' >&2\nexit 3\n",
    );
    let output = fx.stage(&["--nix-bin", broken.to_str().unwrap()], None, &[]);
    assert!(!output.status.success());
    let err = stderr_text(&output);
    assert!(err.contains("nix flake metadata"), "{err}");
    assert!(err.contains("nix exploded"), "{err}");
}

// ---------------------------------------------------------------------------
// Preflight and helper contracts.
// ---------------------------------------------------------------------------

#[test]
fn staging_missing_manifest_fails_preflight_with_system_and_identity() {
    let fx = StagingFixture::new();
    let output = fx.check(None, &[]);
    assert!(!output.status.success());
    let err = stderr_text(&output);
    assert!(err.contains("missing staged input"), "{err}");
    assert!(err.contains(SYSTEM), "{err}");
    assert!(
        err.contains(root_identity()["rev"].as_str().unwrap()),
        "{err}"
    );
    assert!(
        err.contains(root_identity()["narHash"].as_str().unwrap()),
        "{err}"
    );
    assert!(!err.contains("panicked"), "{err}");
}

#[test]
fn staging_stale_lock_identity_fails_preflight() {
    let fx = StagingFixture::new();
    assert!(fx.stage(&[], None, &[]).status.success());
    fx.write_repo(Some(&updated_identity()), Some(&updated_identity()));
    let output = fx.check(None, &[]);
    assert!(!output.status.success());
    let err = stderr_text(&output);
    assert!(err.contains("stale staged input"), "{err}");
    assert!(err.contains(SYSTEM), "{err}");
    assert!(
        err.contains(updated_identity()["rev"].as_str().unwrap()),
        "{err}"
    );
    assert!(
        err.contains(root_identity()["rev"].as_str().unwrap()),
        "{err}"
    );
    assert!(!err.contains("panicked"), "{err}");
}

#[test]
fn staging_manifest_at_expected_key_with_mismatched_identity_is_stale() {
    let fx = StagingFixture::new();
    assert!(fx.stage(&[], None, &[]).status.success());
    let path = fx.manifest_file();
    let mut manifest = load_json(&path);
    manifest["rootIdentity"] = updated_identity();
    save_json(&path, &manifest);
    let output = fx.check(None, &[]);
    assert!(!output.status.success());
    let err = stderr_text(&output);
    assert!(err.contains("stale staged input"), "{err}");
    assert!(err.contains(SYSTEM), "{err}");
}

#[test]
fn staging_manifest_from_another_area_check_or_app_is_stale() {
    let fx = StagingFixture::new();
    assert!(fx.stage(&[], None, &[]).status.success());
    let path = fx.manifest_file();
    let manifest = load_json(&path);
    for (field, value) in [
        ("area", "other-area"),
        ("check", "other-check"),
        ("app", "other-app"),
    ] {
        let mut changed = manifest.clone();
        changed[field] = json!(value);
        save_json(&path, &changed);
        let output = fx.check(None, &[]);
        assert!(!output.status.success(), "{field}");
        let err = stderr_text(&output);
        assert!(err.contains("stale staged input"), "{field}: {err}");
        assert!(err.contains(field), "{field}: {err}");
        assert!(err.contains(value), "{field}: {err}");
    }
}

#[test]
fn staging_manifest_from_another_working_tree_is_stale() {
    let fx = StagingFixture::new();
    assert!(fx.stage(&[], None, &[]).status.success());
    let path = fx.manifest_file();
    let mut manifest = load_json(&path);
    manifest["sourceRevision"] = json!(format!("sha256-{}{}", "Z".repeat(43), "="));
    save_json(&path, &manifest);
    let output = fx.check(None, &[]);
    assert!(!output.status.success());
    let err = stderr_text(&output);
    assert!(err.contains("stale staged input"), "{err}");
    assert!(err.contains("source revision"), "{err}");
    assert!(err.contains(&fake_revision()), "{err}");
}

#[test]
fn staging_preflight_can_target_a_separate_store() {
    let fx = StagingFixture::new();
    assert!(fx.stage(&[], None, &[]).status.success());
    let store = "local?root=/tmp/isolated";
    let output = fx.check(None, &["--store", store]);
    assert!(output.status.success(), "{}", stderr_text(&output));
    let calls = fx.nix_calls();
    let path_info: Vec<&String> = calls
        .iter()
        .filter(|call| call.contains("path-info"))
        .collect();
    assert!(!path_info.is_empty(), "{calls:?}");
    for call in path_info {
        assert!(call.contains("--store"), "{call}");
        assert!(call.contains(store), "{call}");
    }
}

#[test]
fn staging_malformed_manifest_fails_preflight() {
    let fx = StagingFixture::new();
    assert!(fx.stage(&[], None, &[]).status.success());
    let path = fx.manifest_file();
    std::fs::write(&path, "{not json\n").unwrap();
    let output = fx.check(None, &[]);
    assert!(!output.status.success());
    let err = stderr_text(&output);
    assert!(err.contains("malformed staged input manifest"), "{err}");
    assert!(!err.contains("panicked"), "{err}");
}

#[test]
fn staging_manifest_with_a_missing_path_fails_preflight() {
    let fx = StagingFixture::new();
    assert!(fx.stage(&[], None, &[]).status.success());
    let existing = vec![fake_source(), fake_app()];
    let output = fx.check(Some(&existing), &[]);
    assert!(!output.status.success());
    let err = stderr_text(&output);
    assert!(err.contains("missing"), "{err}");
    assert!(err.contains(&fake_check()), "{err}");
    assert!(err.contains(SYSTEM), "{err}");
}

#[test]
fn staging_valid_manifest_passes_preflight() {
    let fx = StagingFixture::new();
    assert!(fx.stage(&[], None, &[]).status.success());
    let output = fx.check(None, &[]);
    assert!(output.status.success(), "{}", stderr_text(&output));
    let stdout = stdout_text(&output);
    assert!(stdout.contains("verified"), "{stdout}");
    assert!(stdout.contains(SYSTEM), "{stdout}");
}

#[test]
fn staging_check_returns_the_staged_manifest() {
    let fx = StagingFixture::new();
    assert!(fx.stage(&[], None, &[]).status.success());
    let manifest = fx.manifest();
    let output = fx.check(None, &[]);
    assert!(output.status.success(), "{}", stderr_text(&output));
    assert!(stdout_text(&output).contains(manifest["cacheKey"].as_str().unwrap()));
    assert_eq!(load_json(&fx.manifest_file()), manifest);
}

#[test]
fn staging_store_path_guard_requires_an_existing_store_leaf() {
    for invalid in ["/tmp/not-a-store-path", "/nix/store/foo/bar"] {
        let fx = StagingFixture::new();
        let output = fx.stage(&[], None, &[("FAKE_NIX_SOURCE", invalid)]);
        assert!(!output.status.success(), "{invalid}");
        let err = stderr_text(&output);
        assert!(
            err.contains("locked source is not a Nix store path"),
            "{invalid}: {err}"
        );
    }
}

#[test]
fn staging_lock_identity_uses_the_locked_node_not_the_original() {
    let fx = StagingFixture::new();
    let root_lock = fx.repo.join("flake.lock");
    save_json(
        &root_lock,
        &json!({
            "nodes": {"nixtest": {
                "locked": root_identity(),
                "original": updated_identity(),
            }},
            "root": "root",
            "version": 7,
        }),
    );
    let home_lock = fx.repo.join("flakes/home-base/flake.lock");
    save_json(
        &home_lock,
        &json!({
            "nodes": {"nixtest": {
                "locked": root_identity(),
                "original": updated_identity(),
            }},
            "root": "root",
            "version": 7,
        }),
    );
    let output = fx.stage(&[], None, &[]);
    assert!(output.status.success(), "{}", stderr_text(&output));
    assert_eq!(fx.manifest()["rootIdentity"], root_identity());
}

// ---------------------------------------------------------------------------
// Real worker staging proofs. Ignored by default; run with
// `cargo test --test staging -- --ignored --test-threads=1` and
// NIXTEST_STAGING_INTEGRATION=1 on a connected worker.
// ---------------------------------------------------------------------------

fn find_in_path(name: &str) -> Option<String> {
    let path = std::env::var("PATH").ok()?;
    for directory in path.split(':') {
        let candidate = Path::new(directory).join(name);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().to_string());
        }
    }
    None
}

fn current_system(nix: &str) -> Result<String, String> {
    let output = Command::new(nix)
        .args([
            "eval",
            "--raw",
            "--impure",
            "--expr",
            "builtins.currentSystem",
        ])
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "cannot read builtins.currentSystem: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn host_system() -> String {
    let machine = std::env::consts::ARCH;
    if std::env::consts::OS == "macos" {
        if machine == "aarch64" {
            return "aarch64-darwin".to_string();
        }
        return "x86_64-darwin".to_string();
    }
    if std::env::consts::OS == "linux" {
        if machine == "aarch64" {
            return "aarch64-linux".to_string();
        }
        return "x86_64-linux".to_string();
    }
    "unknown".to_string()
}

fn network_isolation_prefix() -> (Vec<String>, String) {
    if std::env::consts::OS == "macos" && Path::new("/usr/bin/sandbox-exec").is_file() {
        return (
            vec![
                "sandbox-exec".to_string(),
                "-p".to_string(),
                "(version 1)(allow default)(deny network*)".to_string(),
            ],
            "sandbox-exec deny network".to_string(),
        );
    }
    if let Some(unshare) = find_in_path("unshare") {
        for flags in [vec!["-n"], vec!["-Urn"]] {
            let mut command = Command::new(&unshare);
            command.args(&flags).arg("true");
            if let Ok(output) = command.output() {
                if output.status.success() {
                    let mut prefix = vec![unshare.clone()];
                    prefix.extend(flags.iter().map(|flag| flag.to_string()));
                    return (prefix, format!("unshare {}", flags.join(" ")));
                }
            }
        }
    }
    (
        Vec::new(),
        "cold XDG_CACHE_HOME + --offline only".to_string(),
    )
}

fn remove_store(path: &Path) {
    fn force_remove(path: &Path) {
        let _ = std::fs::set_permissions(path, {
            use std::os::unix::fs::PermissionsExt;
            std::fs::Permissions::from_mode(0o700)
        });
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.filter_map(Result::ok) {
                let child = entry.path();
                if child.is_dir() {
                    force_remove(&child);
                } else {
                    let _ = std::fs::set_permissions(&child, {
                        use std::os::unix::fs::PermissionsExt;
                        std::fs::Permissions::from_mode(0o700)
                    });
                    let _ = std::fs::remove_file(&child);
                }
            }
        }
        let _ = std::fs::remove_dir_all(path);
    }
    force_remove(path);
}

struct StoreTemp(PathBuf);

impl Drop for StoreTemp {
    fn drop(&mut self) {
        remove_store(&self.0);
    }
}

struct NixRunResult {
    status: Option<i32>,
    stdout: String,
    stderr: String,
    args: Vec<String>,
}

impl NixRunResult {
    fn success(&self) -> bool {
        self.status == Some(0)
    }
}

struct IsolatedStore {
    root: PathBuf,
    uri: String,
    nix: String,
    fetch_cache: PathBuf,
    network_prefix: Vec<String>,
}

impl IsolatedStore {
    fn new(root: &Path, nix: &str) -> Self {
        std::fs::create_dir_all(root).expect("create isolated store root");
        let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let uri = format!("local?root={}", root.to_string_lossy());
        let fetch_cache = root.join("fetch-cache");
        Self {
            root,
            uri,
            nix: nix.to_string(),
            fetch_cache,
            network_prefix: Vec::new(),
        }
    }

    fn copy(&self, paths: &[String]) -> Result<(), String> {
        let output = Command::new(&self.nix)
            .args(["copy", "--to", &self.uri, "--no-check-sigs"])
            .args(paths)
            .output()
            .map_err(|error| error.to_string())?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let chars: Vec<char> = stderr.chars().collect();
            let tail: String = chars[chars.len().saturating_sub(4000)..].iter().collect();
            return Err(format!("nix copy failed: {tail}"));
        }
        Ok(())
    }

    fn run(
        &self,
        args: &[&str],
        isolate_network: bool,
        cold_cache: bool,
        env: &[(&str, &str)],
    ) -> NixRunResult {
        let mut command_args: Vec<String> =
            vec![self.nix.clone(), "--store".to_string(), self.uri.clone()];
        command_args.extend(args.iter().map(|arg| arg.to_string()));
        if isolate_network && !self.network_prefix.is_empty() {
            let mut prefixed = self.network_prefix.clone();
            prefixed.extend(command_args);
            command_args = prefixed;
        }
        let mut command = Command::new(&command_args[0]);
        command.args(&command_args[1..]);
        if cold_cache {
            std::fs::create_dir_all(&self.fetch_cache).ok();
            command.env("XDG_CACHE_HOME", &self.fetch_cache);
        }
        for (key, value) in env {
            command.env(key, value);
        }
        let output = command.output().expect("nix command runs");
        NixRunResult {
            status: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).to_string(),
            args: command_args,
        }
    }

    fn path_exists(&self, path: &str) -> bool {
        Command::new(&self.nix)
            .args(["--store", &self.uri, "path-info", path])
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    fn path_info(&self, path: &str) -> Value {
        let output = Command::new(&self.nix)
            .args(["--store", &self.uri, "path-info", "--json", path])
            .output()
            .expect("path-info runs");
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let chars: Vec<char> = stderr.chars().collect();
            let tail: String = chars[chars.len().saturating_sub(4000)..].iter().collect();
            panic!("nix path-info failed: {tail}");
        }
        serde_json::from_slice(&output.stdout).expect("path-info json")
    }

    fn git_cache_entries(&self) -> Vec<PathBuf> {
        let directory = self.fetch_cache.join("nix").join("gitv3");
        std::fs::read_dir(directory)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .filter(|path| path.is_dir())
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn prewarm_expression(repo: &Path) -> String {
    let repo = repo.to_string_lossy();
    format!(
        "let root = builtins.getFlake \"path:{repo}\"; in (import {repo}/flakes/fabro-vm/scripts/fabro-flake-inputs.nix) {{ inputs = root.inputs; rootOutPath = root.outPath; }}"
    )
}

fn host_expression(repo: &Path) -> String {
    let repo = repo.to_string_lossy();
    format!(
        "let flake = builtins.getFlake \"path:{repo}\"; inputs = flake.inputs; in (inputs.nixpkgs.lib.nixosSystem {{ system = \"aarch64-linux\"; specialArgs = {{ inherit inputs; }}; modules = [ inputs.nixos-lima.nixosModules.lima inputs.sops-nix.nixosModules.default inputs.area-builders.nixosModules.linux-builder inputs.area-builders.nixosModules.linux-builder-lima \"{repo}/configurations/linux-builder\" ]; }}).config.system.build.toplevel.drvPath"
    )
}

fn store_source_root(path: &str) -> String {
    let value = Path::new(path);
    if value.file_name().map(|name| name == "lib").unwrap_or(false) {
        value
            .parent()
            .map(|parent| parent.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string())
    } else {
        path.to_string()
    }
}

fn check_ref(repo: &Path, system: &str) -> String {
    format!(
        "path:{}?dir=flakes/{AREA}#checks.{system}.{CHECK}",
        repo.to_string_lossy()
    )
}

fn app_ref(repo: &Path, system: &str) -> String {
    format!(
        "path:{}?dir=flakes/{AREA}#apps.{system}.{APP}.program",
        repo.to_string_lossy()
    )
}

fn assert_no_fetch(isolated: &IsolatedStore, result: &NixRunResult) {
    let stderr = result.stderr.to_lowercase();
    for needle in [
        "unable to download",
        "downloading",
        "fetching",
        "git clone",
        "remote: enumerating",
    ] {
        assert!(!stderr.contains(needle), "{}", result.stderr);
    }
    assert!(isolated.git_cache_entries().is_empty());
}

fn staging_options(
    repo: &Path,
    system: &str,
    nix: &str,
    cache_dir: Option<&Path>,
    store: Option<&str>,
    offline: bool,
) -> StageOptions {
    StageOptions {
        root: repo.to_string_lossy().to_string(),
        system: system.to_string(),
        cache_dir: cache_dir.map(|path| path.to_string_lossy().to_string()),
        area: AREA.to_string(),
        check_name: CHECK.to_string(),
        app_name: APP.to_string(),
        offline,
        nix_bin: nix.to_string(),
        store: store.map(str::to_string),
    }
}

#[test]
#[ignore = "requires NIXTEST_STAGING_INTEGRATION=1 and a connected Nix worker"]
fn real_staging_store_proof() {
    let repo = live_repo().expect("repository checkout");
    let nix = find_in_path("nix").expect("nix is available");
    let system = std::env::var("NIXTEST_STAGING_SYSTEM")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| current_system(&nix).expect("current system"));
    let (network_prefix, network_description) = network_isolation_prefix();
    let store_temp = StoreTemp(std::env::temp_dir().join(format!(
            "nixtest-isolated-store-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        )));
    let mut isolated = IsolatedStore::new(&store_temp.0.join("store"), &nix);
    isolated.network_prefix = network_prefix.clone();
    println!(
        "isolated store: {} (network isolation: {network_description})",
        isolated.uri
    );

    let prewarm_expression_value = prewarm_expression(&repo);
    let prewarm = Command::new(&nix)
        .args([
            "eval",
            "--json",
            "--impure",
            "--no-write-lock-file",
            "--expr",
            &prewarm_expression_value,
        ])
        .output()
        .expect("prewarm eval runs");
    assert!(
        prewarm.status.success(),
        "cannot read the deployment prewarm sources: {}",
        String::from_utf8_lossy(&prewarm.stderr)
    );
    let deployment_sources: Vec<String> =
        serde_json::from_slice(&prewarm.stdout).expect("deployment sources json");
    assert!(
        !deployment_sources.is_empty(),
        "the deployment prewarm sources are empty"
    );
    let nixtest_out = Command::new(&nix)
        .args([
            "eval",
            "--raw",
            "--impure",
            "--no-write-lock-file",
            "--expr",
            &format!(
                "(builtins.getFlake \"path:{}\").inputs.nixtest.outPath",
                repo.to_string_lossy()
            ),
        ])
        .output()
        .expect("nixtest outPath eval runs");
    assert!(
        nixtest_out.status.success(),
        "cannot read nixtest outPath: {}",
        String::from_utf8_lossy(&nixtest_out.stderr)
    );
    let nixtest_source = store_source_root(String::from_utf8_lossy(&nixtest_out.stdout).trim());
    assert!(
        !deployment_sources.contains(&nixtest_source),
        "deployment prewarm contains the Nixtest source {nixtest_source}"
    );
    let leaked: Vec<&String> = deployment_sources
        .iter()
        .filter(|source| source.starts_with(&format!("{nixtest_source}/")))
        .collect();
    assert!(
        leaked.is_empty(),
        "deployment prewarm contains Nixtest children: {leaked:?}"
    );
    isolated
        .copy(&deployment_sources)
        .expect("copy deployment sources");

    // Phase 1: non-test metadata and host evaluation offline in prewarm-only store.
    assert!(!isolated.path_exists(&nixtest_source));
    let metadata_path = format!("path:{}", repo.to_string_lossy());
    let metadata = isolated.run(
        &[
            "flake",
            "metadata",
            "--offline",
            "--no-write-lock-file",
            &metadata_path,
        ],
        true,
        true,
        &[],
    );
    assert!(metadata.success(), "{}", metadata.stderr);
    assert!(metadata.stdout.contains("Resolved URL:"));
    assert!(metadata.args.iter().any(|arg| arg == "--offline"));
    assert_no_fetch(&isolated, &metadata);

    let host_expression_value = host_expression(&repo);
    let drv = isolated.run(
        &[
            "eval",
            "--offline",
            "--impure",
            "--raw",
            "--no-write-lock-file",
            "--expr",
            &host_expression_value,
        ],
        true,
        true,
        &[],
    );
    assert!(drv.success(), "{}", drv.stderr);
    assert!(drv.stdout.trim().ends_with(".drv"), "{}", drv.stdout);
    assert!(drv.args.iter().any(|arg| arg == "--offline"));
    assert_no_fetch(&isolated, &drv);
    assert!(!isolated.path_exists(&nixtest_source));
    let host = system.split('-').next().unwrap().to_string();
    assert!(host == "aarch64" || host == "x86_64");
    println!(
        "prewarm-only offline metadata and NixOS host drvPath passed; Nixtest source absent: {nixtest_source}"
    );

    // Phase 2: separated store requires the staged source and paths.
    let base = TempDir::new("real-staging");
    let cache = base.path.join("cache");
    let preflight_cache = base.path.join("preflight-cache");
    let manifest = nixtest_stage_inputs::stage(&staging_options(
        &repo,
        &system,
        &nix,
        Some(&cache),
        None,
        false,
    ))
    .expect("connected stage");
    assert_eq!(
        manifest["sourceRevision"],
        nixtest_stage_inputs::source_revision(&repo, &nix, None, false).expect("source revision")
    );
    let manifest_cache_key = manifest["cacheKey"].as_str().unwrap();
    nixtest_stage_inputs::write_manifest(
        &manifest,
        &preflight_cache
            .join(manifest_cache_key)
            .join("manifest.json"),
    )
    .expect("write preflight manifest");
    let preflight_error = nixtest_stage_inputs::check(&staging_options(
        &repo,
        &system,
        &nix,
        Some(&preflight_cache),
        Some(&isolated.uri),
        true,
    ))
    .expect_err("preflight should fail without store paths");
    assert!(
        preflight_error.contains("missing from"),
        "{preflight_error}"
    );
    let check_ref_value = check_ref(&repo, &system);
    let before = isolated.run(
        &[
            "build",
            "--offline",
            "--no-link",
            "--no-write-lock-file",
            "--print-out-paths",
            &check_ref_value,
        ],
        true,
        true,
        &[],
    );
    assert!(!before.success());
    assert!(before.stderr.to_lowercase().contains("nixtest"));
    if !isolated.network_prefix.is_empty() {
        let re = Regex::new(
            "Could not resolve host|Temporary failure in name resolution|Network is unreachable|Operation not permitted",
        )
        .unwrap();
        assert!(re.is_match(&before.stderr), "{}", before.stderr);
    }
    assert!(!isolated.path_exists(&nixtest_source));
    isolated
        .copy(&[
            manifest["checkOutputPath"].as_str().unwrap().to_string(),
            manifest["appProgramPath"].as_str().unwrap().to_string(),
        ])
        .expect("copy realized outputs");
    assert!(isolated.path_exists(manifest["checkOutputPath"].as_str().unwrap()));
    assert!(isolated.path_exists(manifest["appProgramPath"].as_str().unwrap()));
    assert!(!isolated.path_exists(&nixtest_source));
    let preflight_error = nixtest_stage_inputs::check(&staging_options(
        &repo,
        &system,
        &nix,
        Some(&preflight_cache),
        Some(&isolated.uri),
        true,
    ))
    .expect_err("preflight should fail without staged source");
    assert!(
        preflight_error.contains(manifest["sourcePath"].as_str().unwrap()),
        "{preflight_error}"
    );
    let (identity, _) = nixtest_stage_inputs::read_lock_identities(&repo).expect("identities");
    let source =
        nixtest_stage_inputs::stage_source(&identity, false, &nix, &repo, Some(&isolated.uri))
            .expect("stage source into isolated store");
    assert_eq!(source, manifest["sourcePath"].as_str().unwrap());
    let info = isolated.path_info(&source);
    assert!(info.get(&source).is_some(), "{info}");
    assert_eq!(info[&source]["narHash"], identity["narHash"]);
    assert!(isolated.path_exists(&nixtest_source));
    println!(
        "staged source {source} narHash {} (lock identity match)",
        identity["narHash"]
    );
    let loaded = nixtest_stage_inputs::check(&staging_options(
        &repo,
        &system,
        &nix,
        Some(&preflight_cache),
        Some(&isolated.uri),
        true,
    ))
    .expect("preflight passes after source staging");
    assert_eq!(loaded, manifest);
    let check_run = isolated.run(
        &[
            "build",
            "--offline",
            "--no-link",
            "--no-write-lock-file",
            "--print-out-paths",
            &check_ref_value,
        ],
        true,
        true,
        &[],
    );
    assert!(check_run.success(), "{}", check_run.stderr);
    assert_eq!(
        check_run.stdout.trim().lines().last().unwrap(),
        manifest["checkOutputPath"].as_str().unwrap()
    );
    assert_no_fetch(&isolated, &check_run);
    let app_ref_value = app_ref(&repo, &system);
    let app_run = isolated.run(
        &[
            "eval",
            "--offline",
            "--raw",
            "--no-write-lock-file",
            &app_ref_value,
        ],
        true,
        true,
        &[],
    );
    assert!(app_run.success(), "{}", app_run.stderr);
    assert_eq!(
        app_run.stdout.trim(),
        manifest["appProgramPath"].as_str().unwrap()
    );
    assert_no_fetch(&isolated, &app_run);

    // Phase 3: connected stage, preflight, and pilot app.
    let connected_base = TempDir::new("real-staging-connected");
    let connected_cache = connected_base.path.join("cache");
    let preflight_error = nixtest_stage_inputs::check(&staging_options(
        &repo,
        &system,
        &nix,
        Some(&connected_cache),
        None,
        false,
    ))
    .expect_err("connected preflight should fail before staging");
    assert!(
        preflight_error.contains("missing staged input"),
        "{preflight_error}"
    );
    let connected_manifest = nixtest_stage_inputs::stage(&staging_options(
        &repo,
        &system,
        &nix,
        Some(&connected_cache),
        None,
        false,
    ))
    .expect("connected stage");
    let loaded = nixtest_stage_inputs::check(&staging_options(
        &repo,
        &system,
        &nix,
        Some(&connected_cache),
        None,
        false,
    ))
    .expect("connected preflight passes");
    assert_eq!(loaded, connected_manifest);
    assert!(!connected_cache
        .to_string_lossy()
        .starts_with(&repo.to_string_lossy().to_string()));
    assert_eq!(connected_manifest["area"], AREA);
    assert_eq!(connected_manifest["check"], CHECK);
    assert_eq!(connected_manifest["app"], APP);
    let check_run = Command::new(&nix)
        .args([
            "build",
            "--offline",
            "--no-link",
            "--print-out-paths",
            &check_ref_value,
        ])
        .output()
        .expect("connected check build runs");
    assert!(
        check_run.status.success(),
        "{}",
        String::from_utf8_lossy(&check_run.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&check_run.stdout)
            .trim()
            .lines()
            .last()
            .unwrap(),
        connected_manifest["checkOutputPath"].as_str().unwrap()
    );
    let prewarm = Command::new(&nix)
        .args([
            "eval",
            "--json",
            "--impure",
            "--no-write-lock-file",
            "--expr",
            &prewarm_expression_value,
        ])
        .output()
        .expect("connected prewarm eval runs");
    assert!(
        prewarm.status.success(),
        "{}",
        String::from_utf8_lossy(&prewarm.stderr)
    );
    let sources: Vec<String> =
        serde_json::from_slice(&prewarm.stdout).expect("prewarm sources json");
    for path in connected_manifest["requiredPaths"].as_array().unwrap() {
        let path = path.as_str().unwrap();
        assert!(!sources.contains(&path.to_string()), "{path}");
    }
    assert!(!sources.contains(
        &connected_manifest["sourcePath"]
            .as_str()
            .unwrap()
            .to_string()
    ));
    if system != host_system() {
        eprintln!(
            "skipping evaluator app execution on {system} host {}",
            host_system()
        );
        return;
    }
    let observation = connected_base.path.join("observation.json");
    let app_program = connected_manifest["appProgramPath"].as_str().unwrap();
    let app = Command::new(app_program)
        .args(["--offline", "--output", observation.to_str().unwrap()])
        .env("XDG_CACHE_HOME", connected_base.path.join("app-cache"))
        .output()
        .expect("evaluator app runs");
    assert!(
        app.status.success(),
        "{}",
        String::from_utf8_lossy(&app.stderr)
    );
    let payload: Value = load_json(&observation);
    let entries = payload.as_array().expect("observation list");
    assert_eq!(entries.len(), 12);
    let suites: std::collections::BTreeSet<&str> = entries
        .iter()
        .map(|entry| entry["suite"].as_str().unwrap())
        .collect();
    assert_eq!(
        suites,
        std::collections::BTreeSet::from(["home-base/tailscale-serve"])
    );
    let cases: std::collections::BTreeSet<&str> = entries
        .iter()
        .map(|entry| entry["case"].as_str().unwrap())
        .collect();
    assert_eq!(cases.len(), 12);
    assert!(entries[0]["actual"]["diagnostic"]
        .as_str()
        .unwrap()
        .contains("TCP port from 1 through 65535"));
}
