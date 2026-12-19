#![allow(dead_code)]

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

pub fn fixtures_scope() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("scope")
}

pub fn run_bin(args: &[String]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nix-config"))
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
    let mut current = Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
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
