#![allow(dead_code)]

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

pub fn manifest_dir() -> PathBuf {
    if let Ok(explicit) = std::env::var("NIX_CONFIG_MANIFEST_DIR") {
        return PathBuf::from(explicit);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn nix_config_bin() -> String {
    std::env::var("NIX_CONFIG_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_nix-config").to_string())
}

pub fn fixtures_scope() -> PathBuf {
    manifest_dir().join("tests").join("fixtures").join("scope")
}

pub fn run_bin(args: &[String]) -> Output {
    Command::new(nix_config_bin())
        .args(args)
        .output()
        .expect("nix-config runs")
}

pub fn load_json(path: &Path) -> Value {
    let text =
        std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()))
}

pub fn save_json(path: &Path, value: &Value) {
    let text = format!(
        "{}\n",
        serde_json::to_string_pretty(value).expect("serialize json")
    );
    std::fs::write(path, text).unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
}

pub fn copy_dir_all(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap_or_else(|e| panic!("mkdir {}: {e}", to.display()));
    for entry in
        std::fs::read_dir(from).unwrap_or_else(|e| panic!("read_dir {}: {e}", from.display()))
    {
        let entry = entry.expect("dir entry");
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir_all(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).expect("copy fixture file");
        }
    }
}

pub struct Fixture {
    pub base: PathBuf,
    pub repo: PathBuf,
}

impl Fixture {
    pub fn new() -> Self {
        let base = std::env::temp_dir().join(format!(
            "nix-config-scope-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let repo = base.join("repo");
        copy_dir_all(&fixtures_scope().join("repo"), &repo);
        Self { base, repo }
    }

    pub fn checks_path(&self) -> PathBuf {
        fixtures_scope().join("checks.json")
    }

    pub fn dag_path(&self) -> PathBuf {
        fixtures_scope().join("dag.json")
    }

    pub fn temp_json(&self, name: &str, value: &Value) -> PathBuf {
        let path = self.base.join(name);
        save_json(&path, value);
        path
    }

    pub fn validate(&self, extra: &[&str]) -> Output {
        let mut args = vec![
            "flake-scope".to_string(),
            "validate".to_string(),
            "--root".to_string(),
            self.repo.to_string_lossy().to_string(),
            "--checks".to_string(),
            self.checks_path().to_string_lossy().to_string(),
            "--dag".to_string(),
            self.dag_path().to_string_lossy().to_string(),
        ];
        args.extend(extra.iter().map(|value| value.to_string()));
        run_bin(&args)
    }

    pub fn matrix(&self, extra: &[&str]) -> Output {
        let mut args = vec![
            "flake-scope".to_string(),
            "matrix".to_string(),
            "--root".to_string(),
            self.repo.to_string_lossy().to_string(),
            "--checks".to_string(),
            self.checks_path().to_string_lossy().to_string(),
            "--dag".to_string(),
            self.dag_path().to_string_lossy().to_string(),
        ];
        args.extend(extra.iter().map(|value| value.to_string()));
        run_bin(&args)
    }

    pub fn root_lock(&self) -> Value {
        load_json(&self.repo.join("flake.lock"))
    }

    pub fn save_root_lock(&self, lock: &Value) {
        save_json(&self.repo.join("flake.lock"), lock);
    }

    pub fn area_lock(&self, area: &str) -> Value {
        load_json(&self.repo.join("flakes").join(area).join("flake.lock"))
    }

    pub fn save_area_lock(&self, area: &str, lock: &Value) {
        save_json(
            &self.repo.join("flakes").join(area).join("flake.lock"),
            lock,
        );
    }

    pub fn area_json(&self, area: &str) -> Value {
        load_json(&self.repo.join("flakes").join(area).join("area.json"))
    }

    pub fn save_area_json(&self, area: &str, manifest: &Value) {
        save_json(
            &self.repo.join("flakes").join(area).join("area.json"),
            manifest,
        );
    }

    pub fn add_nixtest_pin(&self) {
        let pin = nixtest_pin();
        let mut original = pin.clone();
        original.as_object_mut().unwrap().remove("narHash");
        let mut root = self.root_lock();
        root["nodes"]["nixtest"] = serde_json::json!({"locked": pin.clone(), "original": original});
        root["nodes"]["root"]["inputs"]["nixtest"] = serde_json::json!("nixtest");
        root["nodes"]["area-packages"]["inputs"]["nixtest"] = serde_json::json!(["nixtest"]);
        self.save_root_lock(&root);
        let mut area = self.area_lock("packages");
        area["nodes"]["nixtest"] = serde_json::json!({"locked": pin, "original": original});
        area["nodes"]["root"]["inputs"]["nixtest"] = serde_json::json!("nixtest");
        self.save_area_lock("packages", &area);
    }

    pub fn write_fly_fixture(&self, identity: &Value, capture: &str) {
        let fixture = self.repo.join("tests").join("fly-app").join("fixture");
        std::fs::create_dir_all(&fixture).expect("mkdir fly fixture");
        let mut original = identity.clone();
        original.as_object_mut().unwrap().remove("narHash");
        save_json(
            &fixture.join("flake.lock"),
            &serde_json::json!({
                "nodes": {
                    "root": {"inputs": {"repo": "repo"}},
                    "repo": {"locked": {"type": "path", "path": capture},
                             "original": {"type": "path", "path": capture}, "parent": []},
                    "nixtest": {"locked": identity, "original": original},
                },
                "root": "root",
            }),
        );
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

pub fn nixtest_pin() -> Value {
    serde_json::json!({
        "type": "gitlab",
        "owner": "TECHNOFAB",
        "repo": "nixtest",
        "rev": "c4ab29d7964ac1fabca4960aad12fe8c71242077",
        "dir": "lib",
        "narHash": "sha256-eDCb7LSqUC7Dg6wur1AWetVeTen9RWC0v/Cz4dTY44g=",
    })
}

pub fn stdout_json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "stdout is not JSON: {e}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

pub fn stdout_text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

pub fn stderr_text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

pub fn failures_text(report: &Value) -> String {
    report["failures"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

pub fn assert_failure_names(report: &Value, needles: &[&str]) {
    let text = failures_text(report);
    for needle in needles {
        assert!(
            text.contains(needle),
            "missing {needle:?} in failures:\n{text}"
        );
    }
    assert_eq!(report["status"], "pass".replace("pass", "fail"));
}

/// Walk up from the crate manifest directory to find the repository root.
/// Returns `None` when the crate is built outside the full repository (for
/// example in an isolated package sandbox), so live-repository tests skip
/// there; the dedicated live check builds with the repository source.
pub fn live_repo() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("NIX_CONFIG_REPO") {
        let path = PathBuf::from(explicit);
        if path.join("flake.nix").is_file() {
            return Some(path);
        }
    }
    let mut current = manifest_dir();
    loop {
        if current.join("flake.nix").is_file()
            && current
                .join("flake")
                .join("test-cli")
                .join("Cargo.toml")
                .is_file()
        {
            return Some(current);
        }
        if !current.pop() {
            return None;
        }
    }
}

pub fn workflow_area_inventory(repo: &Path) -> (Value, Value) {
    let text = std::fs::read_to_string(repo.join(".github/workflows/ci.yml")).expect("read ci.yml");
    let checks_block = text
        .split_once("      AREA_CHECKS: |\n")
        .expect("AREA_CHECKS block")
        .1
        .split_once("      AREA_DAG: |")
        .expect("AREA_CHECKS terminator")
        .0;
    let dag_block = text
        .split_once("      AREA_DAG: |\n")
        .expect("AREA_DAG block")
        .1
        .split_once("\n    steps:")
        .expect("AREA_DAG terminator")
        .0;
    (
        serde_json::from_str(checks_block).expect("parse AREA_CHECKS"),
        serde_json::from_str(dag_block).expect("parse AREA_DAG"),
    )
}

use std::collections::BTreeMap;

pub struct TempDir {
    pub path: PathBuf,
}

impl TempDir {
    pub fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "nix-config-{prefix}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub fn bash_path() -> Option<String> {
    let path = std::env::var("PATH").ok()?;
    for directory in std::env::split_paths(&path) {
        let candidate = directory.join("bash");
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().to_string());
        }
    }
    None
}

pub fn write_executable(path: &Path, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    let script = match bash_path() {
        Some(bash) => script
            .strip_prefix("#!/usr/bin/env bash\n")
            .map(|rest| format!("#!{bash}\n{rest}"))
            .unwrap_or_else(|| script.to_string()),
        None => script.to_string(),
    };
    std::fs::write(path, script).unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|e| panic!("chmod {}: {e}", path.display()));
}

pub fn step_run(text: &str, name: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    for (index, line) in lines.iter().enumerate() {
        if line.trim() != format!("- name: {name}") {
            continue;
        }
        let step_indent = line.len() - line.trim_start().len();
        for cursor in (index + 1)..lines.len() {
            let candidate = lines[cursor];
            let stripped = candidate.trim();
            let indent = candidate.len() - candidate.trim_start().len();
            if stripped.starts_with("- name:") && indent <= step_indent {
                break;
            }
            if stripped != "run: |" {
                continue;
            }
            let mut body = Vec::new();
            for payload in &lines[(cursor + 1)..] {
                if !payload.trim().is_empty()
                    && (payload.len() - payload.trim_start().len()) <= indent
                {
                    break;
                }
                let chars: Vec<char> = payload.chars().collect();
                let start = indent + 2;
                body.push(if chars.len() > start {
                    chars[start..].iter().collect::<String>()
                } else {
                    String::new()
                });
            }
            return body.join("\n");
        }
    }
    panic!("no run block for workflow step '{name}'");
}

pub fn workflow_step_block(text: &str, name: &str) -> String {
    let marker = format!("      - name: {name}\n");
    let start = text
        .find(&marker)
        .unwrap_or_else(|| panic!("no workflow step '{name}'"));
    let block = &text[start + marker.len()..];
    let end = block.find("\n      - name:");
    format!(
        "{marker}{}",
        match end {
            Some(end) => &block[..end],
            None => block,
        }
    )
}

pub fn area_directories(repo: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(repo.join("flakes"))
        .expect("read flakes dir")
        .filter_map(Result::ok)
        .filter(|entry| {
            let path = entry.path();
            path.is_dir() && path.join("area.json").is_file()
        })
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

pub fn flake_scope_inventory(repo: &Path, area: &str) -> Option<BTreeMap<String, Vec<String>>> {
    let text = std::fs::read_to_string(repo.join("modules/features/tooling.nix")).expect("read root tooling module");
    let block = text
        .split_once("pkgs.writeText \"flake-layout-checks.json\"")
        .expect("checks block")
        .1
        .split_once("pkgs.writeText \"flake-layout-dag.json\"")
        .expect("checks terminator")
        .0;
    let find_names = |body: &str| -> Vec<String> {
        let re = regex::Regex::new(r#""([^"]+)""#).unwrap();
        re.find_iter(body)
            .map(|m| m.as_str().trim_matches('"').to_string())
            .collect()
    };
    let shared = regex::Regex::new(&format!(
        r"(?s)\n\s+{} = both \[(.*?)\n\s+\];",
        regex::escape(area)
    ))
    .unwrap();
    if let Some(caps) = shared.captures(block) {
        let names = find_names(&caps[1]);
        let mut map = BTreeMap::new();
        map.insert("aarch64-darwin".to_string(), names.clone());
        map.insert("aarch64-linux".to_string(), names);
        return Some(map);
    }
    let per_system = regex::Regex::new(&format!(
        r"(?s)\n\s+{} = \{{(.*?)\n\s+\}};",
        regex::escape(area)
    ))
    .unwrap();
    let caps = per_system.captures(block)?;
    let systems = regex::Regex::new(r"(?s)([a-z0-9_]+(?:-[a-z0-9_]+)*) = \[(.*?)\];").unwrap();
    let mut map = BTreeMap::new();
    for capture in systems.captures_iter(&caps[1]) {
        map.insert(capture[1].to_string(), find_names(&capture[2]));
    }
    Some(map)
}

pub struct ShellHarness {
    pub temp: TempDir,
    pub root: PathBuf,
    pub bin: PathBuf,
}

impl ShellHarness {
    pub fn new(repo: &Path) -> Self {
        let temp = TempDir::new("shell");
        let root = temp.path.clone();
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).expect("create bin");
        let github = root.join(".github");
        std::fs::create_dir_all(&github).expect("create .github");
        std::fs::copy(
            repo.join(".github/ci-root-checks.json"),
            github.join("ci-root-checks.json"),
        )
        .expect("copy root checks");
        std::fs::copy(
            repo.join(".github/ci-lockfile-hashes.json"),
            github.join("ci-lockfile-hashes.json"),
        )
        .expect("copy lockfile hashes");
        for area in area_directories(repo) {
            let directory = root.join("flakes").join(&area);
            std::fs::create_dir_all(&directory).expect("create area dir");
            std::fs::write(
                directory.join("area.json"),
                format!("{{\"id\": \"{area}\"}}\n"),
            )
            .expect("write area manifest");
        }
        std::os::unix::fs::symlink(nix_config_bin(), bin.join("nix-config"))
            .expect("symlink nix-config into harness bin");
        let harness = Self { temp, root, bin };
        harness.stub(
            "git",
            "#!/usr/bin/env bash\nset -euo pipefail\ncase \"${1:-}\" in\n  cat-file) exit 0 ;;\n  merge-base)\n    if [[ -n ${FAKE_GIT_MERGE_FAIL:-} ]]; then echo 'no common ancestor' >&2; exit 1; fi\n    printf '%s\\n' \"${FAKE_GIT_MERGE_BASE:-${FAKE_GIT_BASE:-base}}\" ;;\n  rev-parse) printf '%s\\n' \"${FAKE_GIT_REV_PARSE:-${FAKE_GIT_BASE:-base}}\" ;;\n  diff)\n    if [[ -n ${FAKE_GIT_DIFF_FILE:-} ]]; then cat \"$FAKE_GIT_DIFF_FILE\";\n    elif [[ -n ${FAKE_GIT_DIFF:-} ]]; then printf '%s\\0' $FAKE_GIT_DIFF; fi\n    ;;\n  *) exit 0 ;;\nesac\n",
        );
        harness
    }

    pub fn stub(&self, name: &str, script: &str) -> PathBuf {
        let path = self.bin.join(name);
        write_executable(&path, script);
        path
    }

    pub fn run(&self, script: &str, env: &[(&str, &str)]) -> (Output, BTreeMap<String, String>) {
        let output_path = self.root.join("github-output");
        let _ = std::fs::remove_file(&output_path);
        let old_path = std::env::var("PATH").unwrap_or_default();
        let mut command = Command::new("bash");
        command
            .arg("-c")
            .arg(script)
            .current_dir(&self.root)
            .env("GITHUB_OUTPUT", &output_path)
            .env("PATH", format!("{}:{old_path}", self.bin.display()));
        for (key, value) in env {
            command.env(key, value);
        }
        let output = command.output().expect("bash runs");
        let mut outputs = BTreeMap::new();
        if let Ok(text) = std::fs::read_to_string(&output_path) {
            for line in text.lines() {
                if let Some((key, value)) = line.split_once('=') {
                    outputs.insert(key.to_string(), value.to_string());
                }
            }
        }
        (output, outputs)
    }
}

pub fn full_matrix_report(
    repo: &Path,
    workdir: &Path,
    root: Option<&Path>,
    allow_fail: bool,
    policy: Option<&Path>,
) -> (Value, PathBuf) {
    let text = std::fs::read_to_string(repo.join(".github/workflows/ci.yml")).expect("read ci.yml");
    let (checks, dag) = workflow_area_inventory(repo);
    let _ = text;
    std::fs::create_dir_all(workdir).expect("create workdir");
    let checks_path = workdir.join("checks.json");
    let dag_path = workdir.join("dag.json");
    let report_path = workdir.join("matrix.json");
    save_json(&checks_path, &checks);
    save_json(&dag_path, &dag);
    let root_path = root.unwrap_or(repo);
    let mut args: Vec<String> = vec![
        "flake-scope".to_string(),
        "matrix".to_string(),
        "--root".to_string(),
        root_path.to_string_lossy().to_string(),
        "--checks".to_string(),
        checks_path.to_string_lossy().to_string(),
        "--dag".to_string(),
        dag_path.to_string_lossy().to_string(),
        "--json".to_string(),
        "--output".to_string(),
        report_path.to_string_lossy().to_string(),
    ];
    let candidate = root_path.join(".github/ci-area-policy.json");
    let policy_path: Option<PathBuf> = match policy {
        Some(path) => Some(path.to_path_buf()),
        None => {
            if candidate.is_file() {
                Some(candidate)
            } else {
                None
            }
        }
    };
    if let Some(policy_path) = policy_path {
        args.push("--policy".to_string());
        args.push(policy_path.to_string_lossy().to_string());
    }
    let output = run_bin(&args);
    if !output.status.success() && !allow_fail {
        panic!("flake-scope matrix failed: {}", stderr_text(&output));
    }
    (load_json(&report_path), dag_path)
}
