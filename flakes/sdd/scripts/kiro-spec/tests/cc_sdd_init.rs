use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

fn temp_dir(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "kiro-spec-cc-sdd-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_kiro-spec")
}

#[test]
fn help_and_unknown_option() {
    let help = Command::new(binary())
        .arg("cc-sdd-init")
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("cc-sdd-init [--force]"));

    let bad = Command::new(binary())
        .arg("cc-sdd-init")
        .arg("--bogus")
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("unknown option: --bogus"));
}

#[test]
fn refuses_existing_without_force_and_copies_with_force() {
    let root = temp_dir("copy");
    let skills = root.join("skills");
    fs::create_dir_all(skills.join("kiro-settings/templates")).unwrap();
    fs::write(
        skills.join("kiro-settings/templates/requirements.md"),
        "template",
    )
    .unwrap();
    let project = root.join("project");
    fs::create_dir_all(project.join(".git")).unwrap();

    let output = Command::new(binary())
        .args(["cc-sdd-init"])
        .current_dir(&project)
        .env("CC_SDD_SKILLS", &skills)
        .env("CC_SDD_VERSION", "3.1.0")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        fs::read_to_string(project.join(".kiro/settings/templates/requirements.md")).unwrap(),
        "template"
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("cc-sdd v3.1.0"));

    let refused = Command::new(binary())
        .arg("cc-sdd-init")
        .current_dir(&project)
        .env("CC_SDD_SKILLS", &skills)
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("already exists"));

    fs::write(project.join(".kiro/settings/stale.txt"), "stale").unwrap();
    let forced = Command::new(binary())
        .args(["cc-sdd-init", "--force"])
        .current_dir(&project)
        .env("CC_SDD_SKILLS", &skills)
        .output()
        .unwrap();
    assert!(forced.status.success());
    assert!(!project.join(".kiro/settings/stale.txt").exists());
    let mode = fs::metadata(project.join(".kiro/settings/templates/requirements.md"))
        .unwrap()
        .permissions()
        .mode();
    assert_ne!(mode & 0o200, 0, "copied templates must be user-writable");

    fs::remove_dir_all(&root).unwrap();
}
