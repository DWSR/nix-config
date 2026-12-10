mod support;

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::Value;

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "kiro-spec-list-{tag}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(root.join(".kiro/specs")).expect("create fixture specs directory");
        Self { root }
    }

    fn add_spec(&self, name: &str, spec_json: &[u8], tasks: Option<&str>) -> &Self {
        let directory = self.root.join(".kiro/specs").join(name);
        fs::create_dir_all(&directory).expect("create fixture spec directory");
        fs::write(directory.join("spec.json"), spec_json).expect("write fixture spec.json");
        if let Some(tasks) = tasks {
            fs::write(directory.join("tasks.md"), tasks).expect("write fixture tasks.md");
        }
        self
    }

    fn write_at(&self, relative: &str, contents: &[u8]) -> &Self {
        let path = self.root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create fixture parent directory");
        }
        fs::write(path, contents).expect("write fixture file");
        self
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kiro-spec"))
            .arg("--root")
            .arg(&self.root)
            .args(args)
            .output()
            .expect("binary runs")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn success_stdout(output: Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");
    assert!(output.stderr.is_empty(), "stderr: {stderr}");
    String::from_utf8(output.stdout).expect("utf-8 stdout")
}

fn parse_document(text: &str) -> Value {
    serde_json::from_str(text).expect("exactly one JSON document")
}

const ALPHA_SPEC: &[u8] = br#"{"phase":"implemented"}"#;
const BETA_SPEC: &[u8] = br#"{"phase":"tasks-approved"}"#;
const ALPHA_TASKS: &str = "- [x] 1. Done\n";
const BETA_TASKS: &str = "- [ ] 1. Foundation\n- [x] 1.1 Pin inputs\n";

fn two_specs(tag: &str) -> Fixture {
    let fixture = Fixture::new(tag);
    fixture.add_spec("beta", BETA_SPEC, Some(BETA_TASKS));
    fixture.add_spec("alpha", ALPHA_SPEC, Some(ALPHA_TASKS));
    fixture.write_at(".kiro/specs/stray-file", b"not a spec");
    fixture
}

const TWO_SPECS_OUTPUT: &str = "\
alpha  implemented     total: 1  completed: 1  pending: 0 (optional: 0)  blocked: 0
beta   tasks-approved  total: 2  completed: 1  pending: 1 (optional: 0)  blocked: 0
";

#[test]
fn list_human_reports_every_spec_in_name_order_with_stage_and_counts() {
    let fixture = two_specs("human");
    assert_eq!(success_stdout(fixture.run(&["list"])), TWO_SPECS_OUTPUT);
}

#[test]
fn list_json_reports_the_document_schema() {
    let fixture = two_specs("json");
    let stdout = success_stdout(fixture.run(&["--json", "list"]));
    let document = parse_document(&stdout);

    assert_eq!(document["schema_version"].as_u64(), Some(1));
    let specs = document["specs"].as_array().expect("specs array");
    let names: Vec<&str> = specs
        .iter()
        .map(|spec| spec["name"].as_str().expect("name"))
        .collect();
    assert_eq!(names, ["alpha", "beta"]);

    for pair in [
        ("\"schema_version\"", "\"specs\""),
        ("\"name\": \"alpha\"", "\"stage\": \"implemented\""),
        ("\"stage\"", "\"total\""),
        ("\"total\"", "\"counts\""),
        ("\"counts\"", "\"optional_pending\""),
    ] {
        assert!(
            stdout.find(pair.0) < stdout.find(pair.1),
            "{} must precede {}:\n{stdout}",
            pair.0,
            pair.1
        );
    }

    assert_eq!(specs[0]["stage"].as_str(), Some("implemented"));
    assert_eq!(specs[0]["total"].as_u64(), Some(1));
    assert_eq!(specs[0]["counts"]["completed"].as_u64(), Some(1));
    assert_eq!(specs[0]["counts"]["pending"].as_u64(), Some(0));
    assert_eq!(specs[0]["counts"]["blocked"].as_u64(), Some(0));
    assert_eq!(specs[0]["optional_pending"].as_u64(), Some(0));

    assert_eq!(specs[1]["stage"].as_str(), Some("tasks-approved"));
    assert_eq!(specs[1]["total"].as_u64(), Some(2));
    assert_eq!(specs[1]["counts"]["completed"].as_u64(), Some(1));
    assert_eq!(specs[1]["counts"]["pending"].as_u64(), Some(1));
    assert!(stdout.ends_with("}\n"), "{stdout}");
    assert!(!stdout.ends_with("}\n\n"), "{stdout}");
}

#[test]
fn list_rejects_spec_and_exits_two() {
    let fixture = two_specs("reject-spec");
    for args in [&["--spec", "alpha", "list"][..], &["--spec=alpha", "list"][..]] {
        let output = fixture.run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        let stderr = String::from_utf8(output.stderr).expect("utf-8 stderr");
        assert!(stderr.starts_with("kiro-spec: "), "{args:?}: {stderr}");
        assert!(stderr.contains("--spec"), "{args:?}: {stderr}");
        assert!(stderr.contains("list"), "{args:?}: {stderr}");
    }
}

#[test]
fn list_without_a_specs_directory_fails_by_path() {
    let fixture = Fixture::new("missing-specs-dir");
    fs::remove_dir_all(fixture.root.join(".kiro")).expect("remove .kiro");
    let path = fixture.root.join(".kiro/specs").display().to_string();

    for args in [&["list"][..], &["--json", "list"][..]] {
        let output = fixture.run(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        let stderr = String::from_utf8(output.stderr).expect("utf-8 stderr");
        assert!(stderr.starts_with("kiro-spec: "), "{args:?}: {stderr}");
        assert!(stderr.contains(&path), "{args:?}: {stderr}");
        assert!(stderr.contains("does not exist"), "{args:?}: {stderr}");
    }
}

#[test]
fn list_empty_specs_directory_prints_no_specs_and_an_empty_array() {
    let fixture = Fixture::new("empty");
    assert_eq!(success_stdout(fixture.run(&["list"])), "No specs.\n");

    let document = parse_document(&success_stdout(fixture.run(&["--json", "list"])));
    assert_eq!(document["schema_version"].as_u64(), Some(1));
    assert_eq!(
        document["specs"].as_array().map(|specs| specs.len()),
        Some(0)
    );
}

#[test]
fn list_reports_zero_counts_when_tasks_md_is_absent() {
    let fixture = Fixture::new("no-tasks");
    fixture.add_spec("designing", br#"{"phase":"design-generated"}"#, None);

    assert_eq!(
        success_stdout(fixture.run(&["list"])),
        "designing  design-generated  total: 0  completed: 0  pending: 0 (optional: 0)  blocked: 0\n"
    );

    let document = parse_document(&success_stdout(fixture.run(&["--json", "list"])));
    assert_eq!(document["specs"][0]["total"].as_u64(), Some(0));
    assert_eq!(document["specs"][0]["counts"]["pending"].as_u64(), Some(0));
}

#[test]
fn list_fails_on_a_missing_spec_json_naming_the_path() {
    let fixture = Fixture::new("missing-spec-json");
    fixture.write_at(".kiro/specs/broken/tasks.md", b"- [ ] 1. Task\n");
    let path = fixture.root.join(".kiro/specs/broken/spec.json");

    for args in [&["list"][..], &["--json", "list"][..]] {
        let output = fixture.run(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        let stderr = String::from_utf8(output.stderr).expect("utf-8 stderr");
        assert!(stderr.starts_with("kiro-spec: "), "{args:?}: {stderr}");
        assert!(
            stderr.contains(&path.display().to_string()),
            "{args:?}: {stderr}"
        );
    }
}

#[test]
fn list_fails_on_an_invalid_spec_json_naming_the_path() {
    let fixture = Fixture::new("invalid-spec-json");
    fixture.add_spec("broken", b"{ not json", Some("- [ ] 1. Task\n"));
    let path = fixture.root.join(".kiro/specs/broken/spec.json");

    for args in [&["list"][..], &["--json", "list"][..]] {
        let output = fixture.run(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        let stderr = String::from_utf8(output.stderr).expect("utf-8 stderr");
        assert!(
            stderr.contains(&path.display().to_string()),
            "{args:?}: {stderr}"
        );
    }
}

#[test]
fn list_is_deterministic_and_leaves_the_tree_unchanged() {
    let fixture = two_specs("read-only");
    let before = support::tree_hash(&fixture.root);

    for args in [&["list"][..], &["--json", "list"][..]] {
        let first = fixture.run(args);
        let second = fixture.run(args);
        let label = args.join(" ");
        let stderr = String::from_utf8_lossy(&first.stderr);
        assert_eq!(first.status.code(), Some(0), "{label}: {stderr}");
        assert_eq!(first.stdout, second.stdout, "{label}");
        assert!(first.stderr.is_empty(), "{label}");
        assert!(second.stderr.is_empty(), "{label}");
        assert!(!first.stdout.is_empty(), "{label}");
    }

    assert_eq!(support::tree_hash(&fixture.root), before);
}

#[test]
fn list_does_not_require_a_spec_and_matches_both_formats() {
    let fixture = two_specs("parity");
    let human = fixture.run(&["list"]);
    let json = fixture.run(&["--json", "list"]);
    assert_eq!(human.status.code(), Some(0));
    assert_eq!(json.status.code(), Some(0));
    assert_eq!(human.stdout, TWO_SPECS_OUTPUT.as_bytes());
    parse_document(&success_stdout(json));

    let empty = Fixture::new("parity-empty");
    assert_eq!(empty.run(&["list"]).status.code(), Some(0));
    assert_eq!(empty.run(&["--json", "list"]).status.code(), Some(0));
    assert!(!empty.run(&["list"]).stdout.is_empty());
    assert!(!empty.run(&["--json", "list"]).stdout.is_empty());
}

#[test]
fn list_does_not_leak_root_paths() {
    let fixture = two_specs("no-root");
    let stdout = success_stdout(fixture.run(&["list"]));
    assert!(!stdout.contains(&fixture.root.display().to_string()));
    assert!(!stdout.contains(".kiro"));
}
