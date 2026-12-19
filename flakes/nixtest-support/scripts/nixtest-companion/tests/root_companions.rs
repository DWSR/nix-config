use nixtest_companion::root_git_mcp_signing as signing;
use nixtest_companion::root_litellm_catalog as catalog;
use nixtest_companion::root_litellm_service as service;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> Option<PathBuf> {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|path| {
            path.join("flake.nix").is_file()
                && path.join("tests/nixtest-migration/root/fixtures").is_dir()
        })
        .map(Path::to_path_buf)
}

fn bash() -> String {
    let path = std::env::var("PATH").expect("PATH");
    for directory in std::env::split_paths(&path) {
        let candidate = directory.join("bash");
        if candidate.is_file() {
            return candidate.to_string_lossy().to_string();
        }
    }
    "/bin/bash".to_string()
}

fn temp_dir(prefix: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "{prefix}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_executable(path: &Path, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    let temporary = path.with_extension(format!(
        "tmp-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(&temporary, script).unwrap();
    std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::rename(&temporary, path).unwrap();
}

fn fake_nix(dir: &Path, body: &str) -> String {
    let path = dir.join("fake-nix");
    write_executable(&path, &format!("#!{}\nset -euo pipefail\n{body}\n", bash()));
    path.to_string_lossy().to_string()
}

fn shell_quote(text: &str) -> String {
    text.replace('\'', "'\\''")
}

fn make_fixture_repo(dir: &Path, fixture_dir: &str, fixtures: &[&str]) -> PathBuf {
    let repo = dir.join("repo");
    let fixtures_path = repo.join(fixture_dir);
    std::fs::create_dir_all(&fixtures_path).unwrap();
    std::fs::write(repo.join("flake.nix"), "{}\n").unwrap();
    for fixture in fixtures {
        std::fs::write(fixtures_path.join(fixture), "# fixture\n").unwrap();
    }
    repo
}

fn catalog_fixtures() -> Vec<&'static str> {
    let mut names = vec!["control.nix"];
    names.extend([
        "disagreeing-mode.nix",
        "disagreeing-request-defaults.nix",
        "disagreeing-limits-context-tokens.nix",
        "disagreeing-limits-max-output-tokens.nix",
        "missing-limits-context-tokens.nix",
        "missing-mode.nix",
        "non-positive-order.nix",
        "empty-group.nix",
        "unknown-provider.nix",
        "logical-id-slash.nix",
        "logical-id-provider-token.nix",
        "duplicate-deployment-id.nix",
        "invalid-default-model.nix",
    ]);
    names
}

fn catalog_control_stdout() -> String {
    json!([{
        "model_name": "solo",
        "model_info": {"id": "solo@p"},
        "litellm_params": {"weight": 1, "order": 1},
    }])
    .to_string()
}

#[test]
fn catalog_fixtures_and_cases_are_locked() {
    if let Some(repo) = repo_root() {
        for fixture in catalog_fixtures() {
            assert!(repo
                .join("tests/nixtest-migration/root/fixtures/litellm-catalog")
                .join(fixture)
                .is_file());
        }
    }
    let error = catalog::validate_control(1, "", "error: evaluation failed").unwrap_err();
    assert!(error.contains("valid control failed"));
    let error = catalog::validate_control(
        0,
        &catalog_control_stdout(),
        "error: cannot connect to daemon",
    )
    .unwrap_err();
    assert!(error.contains("unrelated"));
    let mut payload: Value = serde_json::from_str(&catalog_control_stdout()).unwrap();
    payload[0]["litellm_params"]["order"] = json!(2);
    let error = catalog::validate_control(0, &payload.to_string(), "").unwrap_err();
    assert!(error.contains("projected"));
    let error = catalog::validate_control(0, "[]", "").unwrap_err();
    assert!(error.contains("one-entry model list"));
    let error = catalog::validate_control(0, "not json", "").unwrap_err();
    assert!(error.contains("did not return JSON"));
}

#[test]
fn catalog_collects_thirteen_negative_observations() {
    let dir = temp_dir("nixtest-catalog-test");
    let repo = make_fixture_repo(
        &dir,
        "tests/nixtest-migration/root/fixtures/litellm-catalog",
        &catalog_fixtures(),
    );
    let nixpkgs = dir.join("nixpkgs");
    std::fs::create_dir_all(nixpkgs.join("lib")).unwrap();
    let cases = [
        (
            "disagreeing-mode.nix",
            "litellm-catalog: logical model 'bar' deployments 'bar@p' and 'bar@q' disagree on 'mode'",
        ),
        (
            "disagreeing-request-defaults.nix",
            "litellm-catalog: logical model 'bar' deployments 'bar@p' and 'bar@q' disagree on 'requestDefaults'",
        ),
        (
            "disagreeing-limits-context-tokens.nix",
            "litellm-catalog: logical model 'bar' deployments 'bar@p' and 'bar@q' disagree on 'limits.contextTokens'",
        ),
        (
            "disagreeing-limits-max-output-tokens.nix",
            "litellm-catalog: logical model 'bar' deployments 'bar@p' and 'bar@q' disagree on 'limits.maxOutputTokens'",
        ),
        (
            "missing-limits-context-tokens.nix",
            "litellm-catalog: logical model 'foo' deployment 'foo@p' is missing field 'limits.contextTokens'",
        ),
        (
            "missing-mode.nix",
            "litellm-catalog: logical model 'foo' deployment 'foo@p' is missing field 'mode'",
        ),
        (
            "non-positive-order.nix",
            "litellm-catalog: logical model 'solo' deployment 'solo@p' must set an integer order of at least 1",
        ),
        (
            "empty-group.nix",
            "litellm-catalog: logical model 'foo' has no deployments",
        ),
        (
            "unknown-provider.nix",
            "litellm-catalog: logical model 'foo' deployment 'foo@nope' names unknown provider 'nope'",
        ),
        (
            "logical-id-slash.nix",
            "litellm-catalog: logical model 'foo/bar' must not contain provider or path token '/'",
        ),
        (
            "logical-id-provider-token.nix",
            "litellm-catalog: logical model 'chatgptfoo' must not contain provider or path token 'chatgpt'",
        ),
        (
            "duplicate-deployment-id.nix",
            "litellm-catalog: logical model 'baz' has duplicate deployment id 'baz@p'",
        ),
        (
            "invalid-default-model.nix",
            "litellm-catalog: default model 'nope' is not a logical model",
        ),
    ];
    let mut body = String::from(
        "expr=\"\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"--expr\" ]; then expr=\"$2\"; shift 2; else shift; fi\ndone\ncase \"$expr\" in\n",
    );
    body.push_str(&format!(
        "  *control.nix*) printf '%s\\n' '{}'; exit 0 ;;\n",
        shell_quote(&catalog_control_stdout())
    ));
    for (fixture, diagnostic) in cases {
        body.push_str(&format!(
            "  *{fixture}*) printf 'error: %s\\n' '{}' >&2; exit 1 ;;\n",
            shell_quote(diagnostic)
        ));
    }
    body.push_str("  *) exit 9 ;;\nesac");
    let nix = fake_nix(&dir, &body);
    let observations = catalog::collect_observations(&repo, &nix, &nixpkgs, 5.0).unwrap();
    assert_eq!(observations.as_array().unwrap().len(), 13);
    assert_eq!(observations[0]["suite"], "root/litellm-catalog");
    assert_eq!(observations[0]["actual"]["status"], 1);
    let _ = std::fs::remove_dir_all(dir);
}

fn service_control_stdout() -> String {
    json!({
        "hasAgent": true,
        "label": "dev.dwsr.litellm",
        "wrapperRendered": true,
        "settingsRendered": true,
        "masterKeyExcluded": true,
    })
    .to_string()
}

#[test]
fn service_validation_and_collection() {
    if let Some(repo) = repo_root() {
        for fixture in [
            "control.nix",
            "empty-settings.nix",
            "undeclared-master-key-reference.nix",
            "undeclared-provider-key-reference.nix",
        ] {
            assert!(repo
                .join("tests/nixtest-migration/root/fixtures/litellm-service")
                .join(fixture)
                .is_file());
        }
    }
    let error = service::validate_control(1, "", "error: evaluation failed").unwrap_err();
    assert!(error.contains("valid control failed"));
    let error = service::validate_control(
        0,
        &service_control_stdout(),
        "error: cannot connect to daemon",
    )
    .unwrap_err();
    assert!(error.contains("unrelated"));
    let mut payload: Value = serde_json::from_str(&service_control_stdout()).unwrap();
    payload["label"] = json!("org.example.wrong");
    let error = service::validate_control(0, &payload.to_string(), "").unwrap_err();
    assert!(error.contains("projected"));
    let error = service::validate_control(0, "[]", "").unwrap_err();
    assert!(error.contains("JSON object"));

    let dir = temp_dir("nixtest-service-test");
    let repo = make_fixture_repo(
        &dir,
        "tests/nixtest-migration/root/fixtures/litellm-service",
        &[
            "control.nix",
            "empty-settings.nix",
            "undeclared-master-key-reference.nix",
            "undeclared-provider-key-reference.nix",
        ],
    );
    let control = shell_quote(&service_control_stdout());
    let body = format!(
        "expr=\"\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"--expr\" ]; then expr=\"$2\"; shift 2; else shift; fi\ndone\ncase \"$expr\" in\n  *control.nix*) printf '%s\\n' '{control}'; exit 0 ;;\n  *empty-settings.nix*) printf 'error: %s\\n' 'programs.litellm.settings must be non-empty' >&2; exit 1 ;;\n  *undeclared-master-key-reference.nix*) printf 'error: %s\\n' 'programs.litellm.masterKeyReference must name a home.mcp.keychainSecrets entry' >&2; exit 1 ;;\n  *undeclared-provider-key-reference.nix*) printf 'error: %s\\n' 'programs.litellm.providerKeys.OPENCODE_API_KEY must name a home.mcp.keychainSecrets entry' >&2; exit 1 ;;\n  *) exit 9 ;;\nesac"
    );
    let nix = fake_nix(&dir, &body);
    let observations = service::collect_observations(&repo, &nix, 5.0).unwrap();
    assert_eq!(observations.as_array().unwrap().len(), 3);
    assert_eq!(
        observations[0]["case"],
        "enabled with empty settings fails the eval loudly"
    );
    let _ = std::fs::remove_dir_all(dir);
}

fn signing_enrollment() -> Value {
    json!({
        "enable": true,
        "stateDir": "/var/tmp/git-mcp-signing-fixture-state",
        "identityLabel": "git-mcp-signing-fixture",
        "ctkPublicKeyHash": "abcdefabcdefabcdefabcdefabcdefabcdefabcd",
        "sshPublicKey": "sk-ecdsa-sha2-nistp256@openssh.com AAAAInNrLWVjZHNhLXNoYTItbmlzdHAyNTZAb3BlbnNzaC5jb20AAAAIbmlzdHAyNTYAAABBBGsX0fLhLEJH+Lzm5WOkQPJ3A32BLeszoPShOUXYmMKWT+NC4v4af5uO5+tKfA+eFivOM1drMV7Oy7ZAaDe/UfUAAAAEc3NoOg== fixture",
        "sshFingerprint": "SHA256:Sq6FPgsPWZc3RXSXKFq4uzEhPEwaHZCAoX46/7Q5024",
        "githubSigningKeyRegistered": true,
    })
}

fn signing_cases_data() -> Value {
    let mut cases = vec![json!({
        "fixture": "isolated-enabled",
        "case": "control",
        "mcpEnabled": true,
        "overrides": {},
        "rawPackages": {},
        "valid": true,
    })];
    for index in 0..23 {
        cases.push(json!({
            "fixture": format!("negative-{index}"),
            "case": format!("negative case {index}"),
            "baselineCase": "baseline",
            "subcase": format!("subcase {index}"),
            "mcpEnabled": true,
            "overrides": {},
            "rawPackages": {},
            "required": ["identityLabel"],
            "forbidden": [],
        }));
    }
    json!({
        "schemaVersion": 1,
        "fixtureEnrollment": signing_enrollment(),
        "cases": cases,
    })
}

fn signing_control_stdout() -> String {
    let enrollment = signing_enrollment();
    json!({
        "drvPath": "/nix/store/00000000000000000000000000000000-darwin-system.drv",
        "signing": {
            "enable": true,
            "identityLabel": enrollment["identityLabel"],
            "ctkPublicKeyHash": enrollment["ctkPublicKeyHash"],
            "stateDir": enrollment["stateDir"],
        },
    })
    .to_string()
}

#[test]
fn signing_fixture_validation_and_key_construction() {
    let data = if let Some(repo) = repo_root() {
        let data = signing::load_cases(&repo).unwrap();
        let fixtures = repo.join("tests/nixtest-migration/root/fixtures/git-mcp-signing");
        let large =
            std::fs::read_to_string(fixtures.join(signing::LARGE_VALID_KEY_FIXTURE)).unwrap();
        let trimmed = large.trim();
        assert!(trimmed.len() > 16 * 1024);
        assert!(trimmed.len() <= signing::MAX_SSH_PUBLIC_KEY_LINE_LENGTH);
        assert!(!trimmed.contains("PRIVATE KEY"));
        data
    } else {
        let data = signing_cases_data();
        signing::validate_fixture(&data).unwrap();
        data
    };
    let negatives = signing::negative_cases(&data);
    assert_eq!(negatives.len(), 23);

    let enrollment = signing_enrollment();
    let truncated = signing::build_ssh_public_key(
        &json!({"kind": "truncate-base64", "characters": 8}),
        &enrollment,
    )
    .unwrap();
    let original = enrollment["sshPublicKey"]
        .as_str()
        .unwrap()
        .split(' ')
        .nth(1)
        .unwrap();
    assert_eq!(
        truncated.split(' ').nth(1).unwrap(),
        &original[..original.len() - 8]
    );
    let trailing =
        signing::build_ssh_public_key(&json!({"kind": "trailing-wire"}), &enrollment).unwrap();
    assert_eq!(
        trailing.split(' ').nth(1).unwrap().len() - original.len(),
        4
    );
    let invalid =
        signing::build_ssh_public_key(&json!({"kind": "invalid-point"}), &enrollment).unwrap();
    assert_eq!(invalid.split(' ').nth(1).unwrap().len(), original.len());
    assert_ne!(invalid.split(' ').nth(1).unwrap(), original);
    let nul =
        signing::build_ssh_public_key(&json!({"kind": "nul-application"}), &enrollment).unwrap();
    assert!(signing::base64_decode(nul.split(' ').nth(1).unwrap())
        .unwrap()
        .contains(&0));
    let large_application = signing::build_ssh_public_key(
        &json!({"kind": "large-application", "bytes": 48 * 1024}),
        &enrollment,
    )
    .unwrap();
    assert!(large_application.len() > signing::MAX_SSH_PUBLIC_KEY_LINE_LENGTH);
    let sixteen = signing::build_ssh_public_key(
        &json!({"kind": "application", "bytes": 16 * 1024}),
        &enrollment,
    )
    .unwrap();
    assert!(sixteen.len() > 16 * 1024);
    let unpadded =
        signing::build_ssh_public_key(&json!({"kind": "unpadded-partial"}), &enrollment).unwrap();
    assert!(!unpadded.split(' ').nth(1).unwrap().ends_with('='));

    let error = signing::build_ssh_public_key(&json!({"kind": "bogus"}), &enrollment).unwrap_err();
    assert!(error.contains("unknown sshPublicKeySpec kind"));
}

#[test]
fn signing_control_and_rejection_validation() {
    let enrollment = signing_enrollment();
    signing::validate_control(0, &signing_control_stdout(), "", &enrollment).unwrap();
    let error =
        signing::validate_control(1, "", "error: evaluation failed", &enrollment).unwrap_err();
    assert!(error.contains("valid control failed"));
    let error = signing::validate_control(
        0,
        &signing_control_stdout(),
        "error: cannot connect to daemon",
        &enrollment,
    )
    .unwrap_err();
    assert!(error.contains("unrelated"));
    let mut payload: Value = serde_json::from_str(&signing_control_stdout()).unwrap();
    payload["signing"]["identityLabel"] = json!("wrong");
    let error = signing::validate_control(0, &payload.to_string(), "", &enrollment).unwrap_err();
    assert!(error.contains("signing"));
    payload = serde_json::from_str(&signing_control_stdout()).unwrap();
    payload["drvPath"] = json!("not-a-store-path");
    let error = signing::validate_control(0, &payload.to_string(), "", &enrollment).unwrap_err();
    assert!(error.contains("drvPath"));
    let error = signing::validate_control(0, "[]", "", &enrollment).unwrap_err();
    assert!(error.contains("JSON object"));
    let error = signing::validate_control(0, "not json", "", &enrollment).unwrap_err();
    assert!(error.contains("did not return JSON"));

    let data = signing_cases_data();
    let negative = signing::negative_cases(&data)[0].clone();
    let diagnostics = negative["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|token| format!("error: {}", token.as_str().unwrap()))
        .collect::<Vec<_>>()
        .join("\n");
    let observation = signing::validate_rejection(&negative, 1, "", &diagnostics).unwrap();
    assert_eq!(observation["suite"], "root/git-mcp-signing");
    assert_eq!(observation["case"], negative["case"]);
    let error = signing::validate_rejection(&negative, 1, "", "error: some other diagnostic\n")
        .unwrap_err();
    assert!(error.contains("required diagnostic"));
    let error = signing::validate_rejection(&negative, 0, "{}", "").unwrap_err();
    assert!(error.contains("unexpectedly succeeded"));
    let error = signing::validate_rejection(&negative, 1, "", "error: cannot connect to daemon\n")
        .unwrap_err();
    assert!(error.contains("unrelated"));
}

#[test]
fn signing_collects_all_negative_observations() {
    let dir = temp_dir("nixtest-signing-test");
    let repo = dir.join("repo");
    let fixtures = repo.join("tests/nixtest-migration/root/fixtures/git-mcp-signing");
    std::fs::create_dir_all(&fixtures).unwrap();
    std::fs::write(repo.join("flake.nix"), "{}\n").unwrap();
    std::fs::write(
        fixtures.join("declaration.nix"),
        "{ case, sshPublicKey }: {}\n",
    )
    .unwrap();
    std::fs::write(
        fixtures.join("cases.json"),
        signing_cases_data().to_string(),
    )
    .unwrap();
    let control = shell_quote(&signing_control_stdout());
    let body = format!(
        "expr=\"\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"--expr\" ]; then expr=\"$2\"; shift 2; else shift; fi\ndone\ncase \"$expr\" in\n  *isolated-enabled*) printf '%s\\n' '{control}'; exit 0 ;;\n  *) printf 'error: identityLabel\\n' >&2; exit 1 ;;\nesac"
    );
    let nix = fake_nix(&dir, &body);
    let observations = signing::collect_observations(&repo, &nix, 5.0).unwrap();
    assert_eq!(observations.as_array().unwrap().len(), 23);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn root_companion_cli_removes_stale_output_and_requires_checkout() {
    let dir = temp_dir("nixtest-root-cli-test");
    let output = dir.join("observation.json");
    std::fs::write(&output, "stale").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_nixtest-companion"))
        .args([
            "root-litellm-service",
            "--repo",
            dir.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(!output.exists());
    assert!(String::from_utf8_lossy(&result.stderr).contains("not a nix-config checkout"));

    std::fs::write(&output, "stale").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_nixtest-companion"))
        .args([
            "root-litellm-catalog",
            "--repo",
            dir.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
        ])
        .env_remove("NIXTEST_LITELLM_NIXPKGS")
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(!output.exists());
    assert!(String::from_utf8_lossy(&result.stderr).contains("NIXTEST_LITELLM_NIXPKGS"));
    let _ = std::fs::remove_dir_all(dir);
}
