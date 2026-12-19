use nixtest_companion::area_fabro_service as fabro;
use nixtest_companion::area_hammerspoon as hammerspoon;
use nixtest_companion::area_sandbox_pin as sandbox;
use nixtest_companion::area_tailscale as tailscale;
use serde_json::json;
use std::path::{Path, PathBuf};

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
    std::fs::write(path, script).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn fake_nix(dir: &Path, body: &str) -> String {
    let path = dir.join("fake-nix");
    write_executable(&path, &format!("#!{}\nset -euo pipefail\n{body}\n", bash()));
    path.to_string_lossy().to_string()
}

fn shell_quote(text: &str) -> String {
    text.replace('\'', "'\\''")
}

fn touch_fixtures(root: &Path, relative_dir: &str, names: &[&str]) {
    let dir = root.join(relative_dir);
    std::fs::create_dir_all(&dir).unwrap();
    for name in names {
        std::fs::write(dir.join(name), "# fixture\n").unwrap();
    }
}

const TAILSCALE_CASES: &[(&str, &str)] = &[
    (
        "tailscale-serve-invalid-port.nix",
        "home.tailscaleServe.entries.badPort.listen.port TCP port from 1 through 65535",
    ),
    (
        "tailscale-serve-invalid-funnel-public.nix",
        "home.tailscaleServe.entries.publicWeb.public does not exist",
    ),
    (
        "tailscale-serve-invalid-file-kind.nix",
        "home.tailscaleServe.entries.fileServer.target.kind `kind' not of type",
    ),
    (
        "tailscale-serve-invalid-directory-kind.nix",
        "home.tailscaleServe.entries.dirServer.target.path `kind' not of type",
    ),
    (
        "tailscale-serve-invalid-text-kind.nix",
        "home.tailscaleServe.entries.textServer.target.text `kind' not of type",
    ),
    (
        "tailscale-serve-invalid-remote-url.nix",
        "home.tailscaleServe.entries.remote.target.url local loopback proxy URL",
    ),
    (
        "tailscale-serve-invalid-listener-port-above.nix",
        "home.tailscaleServe.entries.badPort.listen.port TCP port from 1 through 65535",
    ),
    (
        "tailscale-serve-invalid-target-port-below.nix",
        "home.tailscaleServe.entries.badTargetPort.target.port TCP port from 1 through 65535",
    ),
    (
        "tailscale-serve-invalid-target-port-above.nix",
        "home.tailscaleServe.entries.badTargetPort.target.port TCP port from 1 through 65535",
    ),
    (
        "tailscale-serve-invalid-tcp-path.nix",
        "home.tailscaleServe.entries.tcpPath.listen.path only supported for http and https listeners",
    ),
    (
        "tailscale-serve-invalid-tls-tcp-path.nix",
        "home.tailscaleServe.entries.tlsPath.listen.path only supported for http and https listeners",
    ),
    (
        "tailscale-serve-invalid-url-port-above.nix",
        "home.tailscaleServe.entries.badUrlPort.target.url local loopback proxy URL",
    ),
];

fn expr_script(body: &str) -> String {
    format!(
        "expr=\"\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"--expr\" ]; then expr=\"$2\"; shift 2; else shift; fi\ndone\n{body}"
    )
}

#[test]
fn tailscale_validation_and_collection() {
    let case = "a case";
    let ok = tailscale::validate_invalid(
        case,
        "error: home.tailscaleServe.entries.badPort.listen.port TCP port from 1 through 65535\n",
        &[
            &["home.tailscaleServe.entries.badPort.listen.port"],
            &["TCP port from 1 through 65535"],
        ],
        &["Applying Tailscale Serve entry:"],
    )
    .unwrap();
    assert!(ok.contains("TCP port"));
    let missing = tailscale::validate_invalid(
        case,
        "error: unrelated\n",
        &[
            &["home.tailscaleServe.entries.badPort.listen.port"],
            &["TCP port from 1 through 65535"],
        ],
        &[],
    )
    .unwrap_err();
    assert!(missing.contains("missing required diagnostic fragment"));
    let forbidden = tailscale::validate_invalid(
        case,
        "home.tailscaleServe.entries.badPort.listen.port TCP port from 1 through 65535 Applying Tailscale Serve entry:",
        &[&["home.tailscaleServe.entries.badPort.listen.port"], &["TCP port from 1 through 65535"]],
        &["Applying Tailscale Serve entry:"],
    )
    .unwrap_err();
    assert!(forbidden.contains("forbidden activation diagnostic"));
    let unrelated = tailscale::validate_invalid(
        case,
        "home.tailscaleServe.entries.badPort.listen.port TCP port from 1 through 65535 cannot connect to daemon",
        &[&["home.tailscaleServe.entries.badPort.listen.port"], &["TCP port from 1 through 65535"]],
        &[],
    )
    .unwrap_err();
    assert!(unrelated.contains("unrelated evaluator failure"));

    let dir = temp_dir("nixtest-tailscale-test");
    let area = dir.join("area");
    let mut fixtures: Vec<&str> = TAILSCALE_CASES.iter().map(|(name, _)| *name).collect();
    fixtures.push("tailscale-serve-valid-control.nix");
    touch_fixtures(&area, "tests/nixtest/fixtures", &fixtures);
    std::fs::create_dir_all(area.join("modules")).unwrap();
    let control = json!({
        "entries": {
            "web": {
                "listen": {"path": null, "port": 443, "protocol": "https"},
                "target": {"kind": "url", "port": null, "url": "http://localhost:3000"},
            }
        },
        "renderedCommands": [{
            "name": "web",
            "argv": [
                "/opt/tailscale/bin/tailscale", "serve", "--bg", "--yes", "--https=443", "http://localhost:3000"
            ],
        }],
    })
    .to_string();
    let mut arms = vec![format!(
        "  *valid-control.nix*) printf '%s\\n' '{}'; exit 0 ;;",
        shell_quote(&control)
    )];
    for (fixture, diagnostic) in TAILSCALE_CASES {
        arms.push(format!(
            "  *{fixture}*) printf 'error: %s\\n' '{}' >&2; exit 1 ;;",
            shell_quote(diagnostic)
        ));
    }
    let body = expr_script(&format!(
        "case \"$expr\" in\n{}\n  *) exit 9 ;;\nesac",
        arms.join("\n")
    ));
    let nix = fake_nix(&dir, &body);
    let args = tailscale::Args {
        area_root: area,
        nixpkgs_path: "/tmp/nixpkgs".to_string(),
        home_manager_path: "/tmp/hm".to_string(),
        system: "aarch64-darwin".to_string(),
        nix_bin: nix,
        timeout: 5.0,
        output: None,
        offline: false,
    };
    let observations = tailscale::collect_observations(&args).unwrap();
    assert_eq!(observations.as_array().unwrap().len(), 12);
    assert_eq!(observations[0]["suite"], "home-base/tailscale-serve");
    let _ = std::fs::remove_dir_all(dir);
}

fn fabro_control() -> String {
    json!({
        "hasAgent": true,
        "programArguments": [
            "/nix/store/00000000000000000000000000000000-fabro/bin/fabro",
            "server", "start", "--foreground", "--no-web"
        ],
        "wrapper": null,
    })
    .to_string()
}

#[test]
fn fabro_validation_and_collection() {
    let ok = fabro::validate_invalid(
        "error: programs.fabro.keychainSecrets.SESSION_SECRET must name a home.mcp.keychainSecrets entry\n",
        &["unavailable from macOS Keychain"],
    )
    .unwrap();
    assert!(ok.contains("SESSION_SECRET"));
    let missing = fabro::validate_invalid("error: other\n", &[]).unwrap_err();
    assert!(missing.contains("missing required diagnostic fragment"));
    let forbidden = fabro::validate_invalid(
        "programs.fabro.keychainSecrets.SESSION_SECRET must name a home.mcp.keychainSecrets entry unavailable from macOS Keychain",
        &["unavailable from macOS Keychain"],
    )
    .unwrap_err();
    assert!(forbidden.contains("forbidden keychain wrapper"));
    let unrelated = fabro::validate_invalid(
        "programs.fabro.keychainSecrets.SESSION_SECRET must name a home.mcp.keychainSecrets entry read-only store",
        &[],
    )
    .unwrap_err();
    assert!(unrelated.contains("unrelated evaluator failure"));

    let dir = temp_dir("nixtest-fabro-test");
    let area = dir.join("area");
    touch_fixtures(
        &area,
        "tests/nixtest/fixtures",
        &[
            "fabro-service-valid-control.nix",
            "fabro-service-undeclared-keychain.nix",
        ],
    );
    std::fs::create_dir_all(area.join("modules")).unwrap();
    let control = shell_quote(&fabro_control());
    let body = expr_script(&format!(
        "case \"$expr\" in\n  *fabro-service-valid-control.nix*) printf '%s\\n' '{control}'; exit 0 ;;\n  *) printf 'error: programs.fabro.keychainSecrets.SESSION_SECRET must name a home.mcp.keychainSecrets entry\\n' >&2; exit 1 ;;\nesac"
    ));
    let nix = fake_nix(&dir, &body);
    let args = fabro::Args {
        area_root: area,
        nixpkgs_path: "/tmp/nixpkgs".to_string(),
        home_manager_path: "/tmp/hm".to_string(),
        system: "aarch64-darwin".to_string(),
        nix_bin: nix,
        timeout: 5.0,
        output: None,
        offline: false,
    };
    let observations = fabro::collect_observations(&args).unwrap();
    assert_eq!(observations.as_array().unwrap().len(), 1);
    assert_eq!(observations[0]["suite"], "fabro/fabro-service");
    let _ = std::fs::remove_dir_all(dir);
}

fn sandbox_control() -> String {
    json!({
        "name": "fabro-sandbox-pinned",
        "passthru": {"node": "nix-snapshotter_2"},
        "env": {
            "rev": "8e875fb8eeb28947e2b4c3e7552f511d8d1f405a",
            "narHash": "sha256-uPdgkgNV4nOKeGRH2Ucy0XlR0pVgfxvi7w55GfBVo3A=",
        },
    })
    .to_string()
}

#[test]
fn sandbox_validation_and_collection() {
    let fragment = "fabro-sandbox-pinned: flake.lock has no root.inputs.nix-snapshotter edge";
    assert_eq!(
        sandbox::validate_invalid(
            "flake.lock.missing",
            fragment,
            &format!("error: {fragment}\n")
        )
        .unwrap(),
        format!("error: {fragment}")
    );
    let missing =
        sandbox::validate_invalid("flake.lock.missing", fragment, "error: other\n").unwrap_err();
    assert!(missing.contains("missing required diagnostic fragment"));
    let unrelated = sandbox::validate_invalid(
        "flake.lock.missing",
        fragment,
        &format!("error: {fragment}\nread-only store\n"),
    )
    .unwrap_err();
    assert!(unrelated.contains("unrelated evaluator failure"));

    let dir = temp_dir("nixtest-sandbox-test");
    let area = dir.join("area");
    touch_fixtures(
        &area,
        "tests/sandbox/fixtures",
        &[
            "flake.lock.renamed",
            "flake.lock.follows",
            "flake.lock.unpinned",
            "flake.lock.missing",
            "flake.lock.dangling",
        ],
    );
    std::fs::create_dir_all(area.join("scripts")).unwrap();
    let control = shell_quote(&sandbox_control());
    let unpinned = shell_quote("fabro-sandbox-pinned: the node 'nix-snapshotter_2' resolved from flake.lock root.inputs.nix-snapshotter is unpinned");
    let missing_edge =
        shell_quote("fabro-sandbox-pinned: flake.lock has no root.inputs.nix-snapshotter edge");
    let dangling = shell_quote(
        "fabro-sandbox-pinned: flake.lock root.inputs.nix-snapshotter edge is dangling",
    );
    let body = expr_script(&format!(
        "case \"$expr\" in\n  *flake.lock.renamed*|*flake.lock.follows*) printf '%s\\n' '{control}'; exit 0 ;;\n  *flake.lock.unpinned*) printf 'error: %s\\n' '{unpinned}' >&2; exit 1 ;;\n  *flake.lock.missing*) printf 'error: %s\\n' '{missing_edge}' >&2; exit 1 ;;\n  *flake.lock.dangling*) printf 'error: %s\\n' '{dangling}' >&2; exit 1 ;;\n  *) exit 9 ;;\nesac"
    ));
    let nix = fake_nix(&dir, &body);
    let args = sandbox::Args {
        area_root: area,
        nix_bin: nix,
        timeout: 5.0,
        output: None,
    };
    let observations = sandbox::collect_observations(&args).unwrap();
    assert_eq!(observations.as_array().unwrap().len(), 3);
    assert_eq!(observations[0]["suite"], "fabro-vm/sandbox-pin");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn hammerspoon_validation_and_collection() {
    let ok = hammerspoon::validate_invalid(
        "duplicate",
        "duplicate hotkey 'cmd+ctrl+a'",
        "error: hammerspoon-keybindings: duplicate hotkey 'cmd+ctrl+a'",
    )
    .unwrap();
    assert!(ok.contains("duplicate hotkey"));
    let prefix =
        hammerspoon::validate_invalid("duplicate", "duplicate", "error: other").unwrap_err();
    assert!(prefix.contains("hammerspoon-keybindings: prefix"));
    let fragment = hammerspoon::validate_invalid(
        "duplicate",
        "duplicate hotkey",
        "error: hammerspoon-keybindings: nope",
    )
    .unwrap_err();
    assert!(fragment.contains("missing required diagnostic fragment"));
    let unrelated = hammerspoon::validate_invalid(
        "duplicate",
        "duplicate hotkey 'cmd+ctrl+a'",
        "error: hammerspoon-keybindings: duplicate hotkey 'cmd+ctrl+a' is not a flake",
    )
    .unwrap_err();
    assert!(unrelated.contains("unrelated evaluator failure"));

    let dir = temp_dir("nixtest-hammerspoon-test");
    let area = dir.join("area");
    touch_fixtures(&area, "tests/hammerspoon-keybindings", &["fixtures.nix"]);
    std::fs::create_dir_all(area.join("modules/hammerspoon-keybindings")).unwrap();
    let duplicate = shell_quote("hammerspoon-keybindings: duplicate hotkey 'cmd+ctrl+a'");
    let bad_key = shell_quote("hammerspoon-keybindings: unsupported key 'F21'");
    let body = expr_script(&format!(
        "case \"$expr\" in\n  *validMulti*) printf '%s\\n' 'hs.automaticallyCheckForUpdates(false)' 'hs.hotkey.bind('; exit 0 ;;\n  *duplicate*) printf 'error: %s\\n' '{duplicate}' >&2; exit 1 ;;\n  *zeroAction*) printf 'error: hammerspoon-keybindings: declares no action\\n' >&2; exit 1 ;;\n  *twoAction*) printf 'error: hammerspoon-keybindings: declares 2 actions\\n' >&2; exit 1 ;;\n  *emptyKey*) printf 'error: hammerspoon-keybindings: is missing its key\\n' >&2; exit 1 ;;\n  *badMod*) printf 'error: hammerspoon-keybindings: unsupported modifier(s) hyper\\n' >&2; exit 1 ;;\n  *badKey*) printf 'error: %s\\n' '{bad_key}' >&2; exit 1 ;;\n  *) exit 9 ;;\nesac"
    ));
    let nix = fake_nix(&dir, &body);
    let args = hammerspoon::Args {
        area_root: area,
        nixpkgs_path: "/tmp/nixpkgs".to_string(),
        nix_bin: nix,
        timeout: 5.0,
        output: None,
    };
    let observations = hammerspoon::collect_observations(&args).unwrap();
    assert_eq!(observations.as_array().unwrap().len(), 6);
    assert_eq!(
        observations[0]["suite"],
        "macos-desktop/hammerspoon-keybindings"
    );
    let _ = std::fs::remove_dir_all(dir);
}
