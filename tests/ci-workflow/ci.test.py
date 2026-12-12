#!/usr/bin/env python3
"""Offline dispatch and matrix contracts for the repository CI workflow.

The matrix tests run ``scripts/flake-scope.py`` against the synthetic
flake-layout fixture; the workflow tests extract the dispatch and aggregate
shell steps from ``.github/workflows/ci.yml`` and execute them with synthetic
event/needs data. No GitHub API, runner, or network access is used.
"""

import importlib.util
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parents[1]
SCRIPT = REPO / "scripts" / "flake-scope.py"
PLAN_SCRIPT = REPO / "scripts" / "ci-plan.py"
ROOT_CHECKS = REPO / ".github" / "ci-root-checks.json"
CI = REPO / ".github" / "workflows" / "ci.yml"
AUTO_MERGE = REPO / ".github" / "workflows" / "auto-merge.yml"
LOCKFILE_HASHES = REPO / ".github" / "ci-lockfile-hashes.json"
FIXTURES = REPO / "tests" / "flake-layout" / "fixtures" / "scope"
FLY_CHECKS = ["fly-app-consumer", "fly-app-image", "fly-app-module"]
BUILDERS_CHECKS = [
    "nixtest-builder-roles",
    "nixtest-lima-vm",
]
BUILDERS_SYSTEMS = ["aarch64-darwin", "aarch64-linux"]
FABRO_CHECKS = [
    "fabro-tailscale-reconcile",
    "nixtest-fabro-service",
]
FABRO_SYSTEMS = ["aarch64-darwin", "x86_64-darwin", "aarch64-linux"]
FABRO_VM_CHECKS = [
    "boot-image-fixture",
    "fabro-service-fixture",
    "iii-packages",
    "nixtest-sandbox-loader",
    "nixtest-sandbox-pin",
    "nixtest-sandbox-rules",
    "sandbox-loader-fixture",
    "sandbox-pin-fixture",
    "sandbox-rules-fixture",
]
FABRO_VM_SYSTEMS = ["aarch64-darwin", "aarch64-linux"]
OPENCODE_DARWIN_CHECKS = [
    "nixtest-nono-module",
    "nixtest-rtk-module",
    "nixtest-subagent-context-budget-module",
    "opencode-cost-diagnosis-tests",
    "opencode-nono-audit-tests",
    "opencode-nono-audit-validate-check",
    "opencode-nono-fixture",
    "opencode-nono-validate-check",
    "opencode-turn-timestamps-package",
    "opencode-turn-timestamps-tests",
    "opencode-web-fixture",
    "rtk-opencode-fixture",
    "rtk-opencode-validate-check",
    "session-compaction-tests",
    "subagent-context-budget-tests",
]
OPENCODE_X86_CHECKS = [
    "nixtest-rtk-module",
    "nixtest-subagent-context-budget-module",
    "opencode-cost-diagnosis-tests",
    "opencode-nono-audit-tests",
    "opencode-nono-audit-validate-check",
    "opencode-turn-timestamps-tests",
    "opencode-web-fixture",
    "rtk-opencode-fixture",
    "rtk-opencode-validate-check",
    "session-compaction-tests",
    "subagent-context-budget-tests",
]
OPENCODE_LINUX_CHECKS = [
    "nixtest-rtk-module",
    "nixtest-subagent-context-budget-module",
    "opencode-cost-diagnosis-tests",
    "opencode-nono-audit-validate-check",
    "opencode-turn-timestamps-package",
    "opencode-turn-timestamps-tests",
    "opencode-web-fixture",
    "rtk-opencode-fixture",
    "rtk-opencode-validate-check",
    "session-compaction-tests",
    "subagent-context-budget-tests",
]
OPENCODE_CHECKS = {
    "aarch64-darwin": OPENCODE_DARWIN_CHECKS,
    "x86_64-darwin": OPENCODE_X86_CHECKS,
    "aarch64-linux": OPENCODE_LINUX_CHECKS,
}
OPENCODE_SYSTEMS = ["aarch64-darwin", "x86_64-darwin", "aarch64-linux"]
AGENTMEMORY_CHECKS = [
    "agentmemory-importer-fixture",
    "nixtest-module-render",
    "nixtest-package-contract",
]
AGENTMEMORY_SYSTEMS = ["aarch64-darwin", "x86_64-darwin"]
HOME_BASE_CHECKS = [
    "git-cache-clone",
    "git-cache-clone-package",
    "git-clone-isolation",
    "git-clone-isolation-package",
    "nixtest-git-clone-isolation",
    "nixtest-tailscale-serve",
    "shell-render",
]
HOME_BASE_SYSTEMS = ["aarch64-darwin", "x86_64-darwin", "aarch64-linux"]
PACKAGES_CHECKS = ["overlay-metadata"]
PACKAGES_SYSTEMS = ["aarch64-darwin", "x86_64-darwin", "aarch64-linux"]
NIXVIM_CHECKS = [
    "nixvim-config-fixture",
    "nixvim-integration-fixture",
    "nixvim-smoke-fixture",
    "nixvim-textobjects-keymaps-fixture",
]
NIXVIM_SYSTEMS = ["aarch64-darwin", "x86_64-darwin", "aarch64-linux"]
MACOS_DESKTOP_DARWIN_CHECKS = [
    "deskflow-render",
    "hammerspoon-annotations",
    "hammerspoon-brightness-ac-semantic",
    "hammerspoon-caffeinate-semantic",
    "hammerspoon-config-semantic",
    "hammerspoon-config-semantic-rejects-bogus",
    "hammerspoon-deskflow-watchdog-render",
    "hammerspoon-deskflow-watchdog-semantic",
    "hammerspoon-deskflow-watchdog-tests",
    "hammerspoon-keybindings",
    "hammerspoon-package",
    "hammerspoon-timezone-menubar-semantic",
    "hammerspoon-timezone-menubar-tests",
    "nixtest-hammerspoon-keybindings",
]
MACOS_DESKTOP_X86_CHECKS = [
    "deskflow-render",
    "hammerspoon-annotations",
    "hammerspoon-keybindings",
    "hammerspoon-package",
    "nixtest-hammerspoon-keybindings",
]
MACOS_DESKTOP_LINUX_CHECKS = [
    "deskflow-render",
    "hammerspoon-keybindings",
    "nixtest-hammerspoon-keybindings",
]
MACOS_DESKTOP_SYSTEMS = ["aarch64-darwin", "x86_64-darwin", "aarch64-linux"]
SQLITE_BACKUP_DARWIN_CHECKS = [
    "litestream-runtime-pin",
    "sqlite-backup-cli",
    "sqlite-backup-tests",
]
SQLITE_BACKUP_X86_CHECKS = [
    "sqlite-backup-cli",
    "sqlite-backup-tests",
]
SQLITE_BACKUP_LINUX_CHECKS = [
    "litestream-runtime-pin",
    "sqlite-backup-cli",
]
SQLITE_BACKUP_SYSTEMS = ["aarch64-darwin", "x86_64-darwin", "aarch64-linux"]
MCP_DARWIN_CHECKS = [
    "github-mcp-server",
    "git-mcp-fixture",
    "gh-stack-mcp-fixture",
    "nixtest-packages",
    "nixtest-module-render",
    "nixtest-sops-bridge",
]
MCP_X86_CHECKS = [
    "github-mcp-server",
    "git-mcp-fixture",
    "nixtest-packages",
    "nixtest-module-render",
    "nixtest-sops-bridge",
]
MCP_LINUX_CHECKS = [
    "github-mcp-server",
    "nixtest-packages",
    "nixtest-module-render",
]
MCP_CHECKS = {
    "aarch64-darwin": MCP_DARWIN_CHECKS,
    "x86_64-darwin": MCP_X86_CHECKS,
    "aarch64-linux": MCP_LINUX_CHECKS,
}
MCP_SYSTEMS = ["aarch64-darwin", "x86_64-darwin", "aarch64-linux"]
SDD_CHECKS = ["kiro-spec-cli", "sdd-packages"]
SDD_SYSTEMS = ["aarch64-darwin", "x86_64-darwin", "aarch64-linux"]
PI_CHECKS = ["nixtest-module-render", "pi-packages-fixture"]
PI_SYSTEMS = ["aarch64-darwin", "x86_64-darwin", "aarch64-linux"]
AGENTS_CHECKS = ["agents-assets"]
AGENTS_SYSTEMS = ["aarch64-linux"]
REX_CHECKS = {
    "aarch64-darwin": ["rex-app", "rex-skill"],
    "aarch64-linux": ["rex-skill"],
}
REX_SYSTEMS = ["aarch64-darwin", "aarch64-linux"]
LITELLM_DARWIN_CHECKS = [
    "litellm-affinity-bridge-fixture",
    "litellm-catalog-fixture",
    "litellm-gateway-fixture",
    "litellm-home-manager-fixture",
]
LITELLM_X86_CHECKS = LITELLM_DARWIN_CHECKS[:3]
LITELLM_LINUX_CHECKS = LITELLM_DARWIN_CHECKS + ["litellm-package-provenance"]
LITELLM_CHECKS = {
    "aarch64-darwin": LITELLM_DARWIN_CHECKS,
    "x86_64-darwin": LITELLM_X86_CHECKS,
    "aarch64-linux": LITELLM_LINUX_CHECKS,
}
LITELLM_SYSTEMS = ["aarch64-darwin", "x86_64-darwin", "aarch64-linux"]


def load_module():
    spec = importlib.util.spec_from_file_location("flake_scope_ci", SCRIPT)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


SCOPE = load_module()


def load_plan_module():
    spec = importlib.util.spec_from_file_location("ci_plan", PLAN_SCRIPT)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


CI_PLAN = load_plan_module()


def load(path):
    return json.loads(pathlib.Path(path).read_text())


def save(path, value):
    pathlib.Path(path).write_text(json.dumps(value, indent=2) + "\n")


def step_run(text, name):
    """Return the de-indented ``run: |`` body for the named workflow step."""
    lines = text.splitlines()
    for index, line in enumerate(lines):
        if line.strip() != "- name: " + name:
            continue
        step_indent = len(line) - len(line.lstrip())
        for cursor in range(index + 1, len(lines)):
            candidate = lines[cursor]
            stripped = candidate.strip()
            indent = len(candidate) - len(candidate.lstrip())
            if stripped.startswith("- name:") and indent <= step_indent:
                break
            if stripped != "run: |":
                continue
            body = []
            for inner in range(cursor + 1, len(lines)):
                payload = lines[inner]
                if payload.strip() and (len(payload) - len(payload.lstrip())) <= indent:
                    break
                body.append(payload[indent + 2:] if len(payload) > indent + 2 else "")
            return "\n".join(body)
    raise AssertionError("no run block for workflow step %r" % name)


def workflow_step_block(text, name):
    """Return the YAML block for the named area-checks workflow step."""
    marker = "      - name: " + name + "\n"
    start = text.find(marker)
    if start == -1:
        raise AssertionError("no workflow step %r" % name)
    block = text[start + len(marker):]
    end = block.find("\n      - name:")
    return marker + (block if end == -1 else block[:end])


def workflow_area_inventory(text):
    """Return the ``AREA_CHECKS``/``AREA_DAG`` JSON env literals from the job."""
    checks = text.split("      AREA_CHECKS: |\n", 1)[1].split("      AREA_DAG: |", 1)[0]
    dag = text.split("      AREA_DAG: |\n", 1)[1].split("\n    steps:", 1)[0]
    return json.loads(checks), json.loads(dag)


def area_directories():
    """Return the registered area directories under ``flakes/``."""
    return sorted(path.name for path in (REPO / "flakes").iterdir()
                  if path.is_dir() and (path / "area.json").is_file())


def flake_scope_inventory(area):
    """Return the root scope check's ``{system: [check names]}`` for an area."""
    text = (REPO / "flake" / "outputs.nix").read_text()
    block = text.split('pkgs.writeText "flake-layout-checks.json"', 1)[1]
    block = block.split('pkgs.writeText "flake-layout-dag.json"', 1)[0]
    match = re.search(r"\n\s+%s = \{(.*?)\n\s+\};" % re.escape(area), block, re.S)
    if match is None:
        raise AssertionError("no root flake-layout-scope checks entry for %r" % area)
    return {
        system: re.findall(r'"([^"]+)"', names)
        for system, names in re.findall(
            r"([a-z0-9_]+(?:-[a-z0-9_]+)*) = \[(.*?)\];", match.group(1), re.S
        )
    }


class ShellStep:
    def __init__(self, testcase):
        self.test = testcase
        self.temp = tempfile.TemporaryDirectory()
        testcase.addCleanup(self.temp.cleanup)
        self.root = pathlib.Path(self.temp.name)
        self.bin = self.root / "bin"
        self.bin.mkdir()
        scripts = self.root / "scripts"
        scripts.mkdir()
        shutil.copy(PLAN_SCRIPT, scripts / PLAN_SCRIPT.name)
        github = self.root / ".github"
        github.mkdir()
        shutil.copy(REPO / ".github" / "ci-root-checks.json",
                    github / "ci-root-checks.json")
        shutil.copy(LOCKFILE_HASHES, github / "ci-lockfile-hashes.json")
        for area in (path.name for path in (REPO / "flakes").iterdir()
                     if (path / "area.json").is_file()):
            directory = self.root / "flakes" / area
            directory.mkdir(parents=True)
            (directory / "area.json").write_text('{"id": "%s"}\n' % area)
        git = self.bin / "git"
        git.write_text(
            "#!/usr/bin/env bash\n"
            "set -euo pipefail\n"
            "case \"${1:-}\" in\n"
            "  cat-file) exit 0 ;;\n"
            "  merge-base)\n"
            "    if [[ -n ${FAKE_GIT_MERGE_FAIL:-} ]]; then echo 'no common ancestor' >&2; exit 1; fi\n"
            "    printf '%s\\n' \"${FAKE_GIT_MERGE_BASE:-${FAKE_GIT_BASE:-base}}\" ;;\n"
            "  rev-parse) printf '%s\\n' \"${FAKE_GIT_REV_PARSE:-${FAKE_GIT_BASE:-base}}\" ;;\n"
            "  diff)\n"
            "    if [[ -n ${FAKE_GIT_DIFF_FILE:-} ]]; then cat \"$FAKE_GIT_DIFF_FILE\";\n"
            "    elif [[ -n ${FAKE_GIT_DIFF:-} ]]; then printf '%s\\0' $FAKE_GIT_DIFF; fi\n"
            "    ;;\n"
            "  *) exit 0 ;;\n"
            "esac\n"
        )
        git.chmod(0o755)

    def stub(self, name, script):
        path = self.bin / name
        path.write_text(script)
        path.chmod(0o755)
        return path

    def run(self, script, env=None):
        output = self.root / "github-output"
        if output.exists():
            output.unlink()
        environment = dict(os.environ)
        environment.update(
            {
                "GITHUB_OUTPUT": str(output),
                "PATH": str(self.bin) + os.pathsep + environment["PATH"],
            }
        )
        environment.update(env or {})
        result = subprocess.run(
            ["bash", "-c", script],
            cwd=self.root,
            env=environment,
            capture_output=True,
            text=True,
        )
        outputs = {}
        if output.is_file():
            for line in output.read_text().splitlines():
                key, _, value = line.partition("=")
                outputs[key] = value
        return result, outputs


class MatrixEntrypointTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.repo = pathlib.Path(self.temp.name) / "repo"
        shutil.copytree(FIXTURES / "repo", self.repo)
        self.checks = load(FIXTURES / "checks.json")
        self.dag = load(FIXTURES / "dag.json")

    def matrix(self, checks=None, dag=None, **kwargs):
        return SCOPE.matrix_rows(
            self.repo,
            checks=self.checks if checks is None else checks,
            dag=self.dag if dag is None else dag,
            **kwargs,
        )

    def failures(self, report):
        return "\n".join(report["failures"])

    def test_rows_follow_declared_systems_and_native_runners(self):
        report = self.matrix()
        self.assertEqual(report["status"], "pass", self.failures(report))
        self.assertEqual(report, self.matrix())
        rows = {(row["area"], row["system"]): row for row in report["include"]}
        self.assertEqual(
            set(rows),
            {
                ("home-base", "aarch64-darwin"),
                ("home-base", "aarch64-linux"),
                ("packages", "aarch64-darwin"),
                ("packages", "aarch64-linux"),
            },
        )
        self.assertEqual(rows[("packages", "aarch64-linux")]["runner"], "ubuntu-24.04-arm")
        self.assertEqual(rows[("packages", "aarch64-darwin")]["runner"], "macos-latest")
        self.assertEqual(rows[("packages", "aarch64-linux")]["checks"], ["overlay-metadata"])
        self.assertNotIn(("packages", "x86_64-darwin"), rows)
        self.assertEqual([note["system"] for note in report["exceptions"]], ["x86_64-darwin"])
        self.assertEqual(SCOPE.matrix_output(report), {"include": report["include"]})

    def test_unsupported_system_has_no_row_and_is_named(self):
        manifest = load(self.repo / "flakes" / "packages" / "area.json")
        manifest["systems"].append("riscv64-linux")
        save(self.repo / "flakes" / "packages" / "area.json", manifest)
        report = self.matrix()
        self.assertEqual(report["status"], "fail")
        self.assertIn("unsupported system", self.failures(report))
        self.assertIn("riscv64-linux", self.failures(report))
        self.assertEqual(report["include"], [])

    def test_declared_system_without_shards_is_a_named_failure(self):
        checks = json.loads(json.dumps(self.checks))
        del checks["home-base"]["aarch64-linux"]
        report = self.matrix(checks=checks)
        self.assertEqual(report["status"], "fail")
        self.assertIn("home-base", self.failures(report))
        self.assertIn("aarch64-linux", self.failures(report))
        self.assertIn("no eligible shards", self.failures(report))
        self.assertEqual(report["include"], [])

    def test_missing_area_manifest_is_a_named_failure(self):
        (self.repo / "flakes" / "home-base" / "area.json").unlink()
        report = self.matrix()
        self.assertEqual(report["status"], "fail")
        self.assertIn("home-base", self.failures(report))
        self.assertIn("area.json", self.failures(report))
        self.assertEqual(report["include"], [])

    def test_unknown_inventory_area_is_a_named_failure(self):
        checks = json.loads(json.dumps(self.checks))
        checks["ghost"] = {"aarch64-linux": ["ghost-check"]}
        report = self.matrix(checks=checks)
        self.assertEqual(report["status"], "fail")
        self.assertIn("ghost", self.failures(report))
        self.assertIn("unknown area", self.failures(report))
        self.assertEqual(report["include"], [])

    def test_runner_and_lane_mapping_overrides_are_used(self):
        report = self.matrix(
            runners={"aarch64-darwin": "macos-26", "aarch64-linux": "linux-arm"},
            lanes={"packages": "package-substrate"},
        )
        self.assertEqual(report["status"], "pass", self.failures(report))
        rows = {(row["area"], row["system"]): row for row in report["include"]}
        self.assertEqual(rows[("packages", "aarch64-linux")]["runner"], "linux-arm")
        self.assertEqual(rows[("packages", "aarch64-linux")]["lane"], "package-substrate")
        self.assertEqual(rows[("home-base", "aarch64-darwin")]["lane"], "area")

    def test_cli_emits_strategy_matrix_for_registered_areas(self):
        with tempfile.TemporaryDirectory() as workdir:
            checks = pathlib.Path(workdir) / "checks.json"
            dag = pathlib.Path(workdir) / "dag.json"
            checks.write_text(
                json.dumps(
                    {
                        "agents": {
                            system: AGENTS_CHECKS for system in AGENTS_SYSTEMS
                        },
                        "fly": {"aarch64-linux": FLY_CHECKS},
                        "builders": {
                            system: BUILDERS_CHECKS for system in BUILDERS_SYSTEMS
                        },
                        "fabro": {
                            system: FABRO_CHECKS for system in FABRO_SYSTEMS
                        },
                        "fabro-vm": {
                            system: FABRO_VM_CHECKS for system in FABRO_VM_SYSTEMS
                        },
                        "opencode": OPENCODE_CHECKS,
                        "agentmemory": {
                            system: AGENTMEMORY_CHECKS for system in AGENTMEMORY_SYSTEMS
                        },
                        "audiomxd-governor": {"aarch64-darwin": ["audiomxd-governor"]},
                        "home-base": {
                            system: HOME_BASE_CHECKS for system in HOME_BASE_SYSTEMS
                        },
                        "packages": {
                            system: PACKAGES_CHECKS for system in PACKAGES_SYSTEMS
                        },
                        "nixvim": {
                            system: NIXVIM_CHECKS for system in NIXVIM_SYSTEMS
                        },
                        "macos-desktop": {
                            "aarch64-darwin": MACOS_DESKTOP_DARWIN_CHECKS,
                            "x86_64-darwin": MACOS_DESKTOP_X86_CHECKS,
                            "aarch64-linux": MACOS_DESKTOP_LINUX_CHECKS,
                        },
                        "sqlite-backup": {
                            "aarch64-darwin": SQLITE_BACKUP_DARWIN_CHECKS,
                            "x86_64-darwin": SQLITE_BACKUP_X86_CHECKS,
                            "aarch64-linux": SQLITE_BACKUP_LINUX_CHECKS,
                        },
                        "mcp": MCP_CHECKS,
                        "sdd": {system: SDD_CHECKS for system in SDD_SYSTEMS},
                        "pi": {system: PI_CHECKS for system in PI_SYSTEMS},
                        "agents": {system: AGENTS_CHECKS for system in AGENTS_SYSTEMS},
                        "litellm": LITELLM_CHECKS,
                        "rex": REX_CHECKS,
                    }
                )
            )
            dag.write_text(json.dumps({
                "agents": [],
                "agentmemory": ["packages"],
                "audiomxd-governor": [],
                "builders": ["packages"],
                "fabro": ["packages"],
                "fabro-vm": ["packages"],
                "fly": [],
                "home-base": ["packages"],
                "opencode": ["packages", "agents"],
                "litellm": ["packages"],
                "macos-desktop": [],
                "nixvim": ["packages"],
                "mcp": ["packages"],
                "packages": [],
                "pi": ["packages", "agents"],
                "rex": [],
                "sdd": ["packages"],
                "sqlite-backup": ["packages"],
            }))
            result = subprocess.run(
                [sys.executable, str(SCRIPT), "matrix", "--root", str(REPO),
                 "--checks", str(checks), "--dag", str(dag)],
                capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        matrix = json.loads(result.stdout)
        rows = {(row["area"], row["system"]): row for row in matrix["include"]}
        self.assertEqual(
            set(rows),
            {("agents", "aarch64-linux"),
             ("agentmemory", "aarch64-darwin"), ("audiomxd-governor", "aarch64-darwin"),
             ("builders", "aarch64-darwin"), ("builders", "aarch64-linux"),
             ("fabro", "aarch64-darwin"), ("fabro", "aarch64-linux"),
             ("fabro-vm", "aarch64-darwin"), ("fabro-vm", "aarch64-linux"),
             ("fly", "aarch64-linux"),
             ("home-base", "aarch64-darwin"), ("home-base", "aarch64-linux"),
             ("litellm", "aarch64-darwin"), ("litellm", "aarch64-linux"),
             ("macos-desktop", "aarch64-darwin"), ("macos-desktop", "aarch64-linux"),
             ("nixvim", "aarch64-darwin"), ("nixvim", "aarch64-linux"),
             ("mcp", "aarch64-darwin"), ("mcp", "aarch64-linux"),
             ("opencode", "aarch64-darwin"), ("opencode", "aarch64-linux"),
             ("packages", "aarch64-darwin"), ("packages", "aarch64-linux"),
             ("pi", "aarch64-darwin"), ("pi", "aarch64-linux"),
             ("rex", "aarch64-darwin"), ("rex", "aarch64-linux"),
             ("sdd", "aarch64-darwin"), ("sdd", "aarch64-linux"),
             ("sqlite-backup", "aarch64-darwin"), ("sqlite-backup", "aarch64-linux")},
        )
        self.assertEqual(rows[("agents", "aarch64-linux")]["checks"], AGENTS_CHECKS)
        self.assertEqual(rows[("agents", "aarch64-linux")]["runner"], "ubuntu-24.04-arm")
        fly = rows[("fly", "aarch64-linux")]
        self.assertEqual(fly["runner"], "ubuntu-24.04-arm")
        self.assertEqual(fly["checks"], FLY_CHECKS)
        self.assertEqual(
            rows[("builders", "aarch64-darwin")]["checks"], BUILDERS_CHECKS
        )
        self.assertEqual(
            rows[("builders", "aarch64-linux")]["checks"], BUILDERS_CHECKS
        )
        self.assertEqual(
            rows[("fabro", "aarch64-darwin")]["checks"], FABRO_CHECKS
        )
        self.assertEqual(
            rows[("fabro", "aarch64-linux")]["checks"], FABRO_CHECKS
        )
        self.assertEqual(
            rows[("fabro-vm", "aarch64-darwin")]["checks"], FABRO_VM_CHECKS
        )
        self.assertEqual(
            rows[("fabro-vm", "aarch64-linux")]["checks"], FABRO_VM_CHECKS
        )
        self.assertEqual(
            rows[("opencode", "aarch64-darwin")]["checks"], OPENCODE_DARWIN_CHECKS
        )
        self.assertEqual(
            rows[("opencode", "aarch64-linux")]["checks"], OPENCODE_LINUX_CHECKS
        )
        self.assertEqual(rows[("builders", "aarch64-linux")]["runner"], "ubuntu-24.04-arm")
        self.assertEqual(
            rows[("agentmemory", "aarch64-darwin")]["checks"], AGENTMEMORY_CHECKS
        )
        self.assertEqual(rows[("home-base", "aarch64-darwin")]["checks"], HOME_BASE_CHECKS)
        self.assertEqual(rows[("home-base", "aarch64-linux")]["runner"], "ubuntu-24.04-arm")
        self.assertEqual(rows[("packages", "aarch64-darwin")]["runner"], "macos-latest")
        self.assertEqual(rows[("packages", "aarch64-linux")]["runner"], "ubuntu-24.04-arm")
        self.assertEqual(rows[("packages", "aarch64-linux")]["checks"], PACKAGES_CHECKS)
        self.assertEqual(rows[("nixvim", "aarch64-darwin")]["checks"], NIXVIM_CHECKS)
        self.assertEqual(rows[("nixvim", "aarch64-linux")]["runner"], "ubuntu-24.04-arm")
        self.assertEqual(
            rows[("macos-desktop", "aarch64-darwin")]["checks"], MACOS_DESKTOP_DARWIN_CHECKS
        )
        self.assertEqual(
            rows[("macos-desktop", "aarch64-linux")]["checks"], MACOS_DESKTOP_LINUX_CHECKS
        )
        self.assertEqual(
            rows[("sqlite-backup", "aarch64-darwin")]["checks"], SQLITE_BACKUP_DARWIN_CHECKS
        )
        self.assertEqual(
            rows[("sqlite-backup", "aarch64-linux")]["checks"], SQLITE_BACKUP_LINUX_CHECKS
        )
        self.assertEqual(
            rows[("mcp", "aarch64-darwin")]["checks"], sorted(MCP_DARWIN_CHECKS)
        )
        self.assertEqual(
            rows[("mcp", "aarch64-linux")]["checks"], sorted(MCP_LINUX_CHECKS)
        )
        self.assertEqual(rows[("sdd", "aarch64-darwin")]["checks"], SDD_CHECKS)
        self.assertEqual(rows[("sdd", "aarch64-linux")]["checks"], SDD_CHECKS)
        self.assertEqual(rows[("pi", "aarch64-darwin")]["checks"], PI_CHECKS)
        self.assertEqual(rows[("pi", "aarch64-linux")]["checks"], PI_CHECKS)
        self.assertEqual(rows[("litellm", "aarch64-darwin")]["checks"], LITELLM_DARWIN_CHECKS)
        self.assertEqual(rows[("litellm", "aarch64-linux")]["checks"], sorted(LITELLM_LINUX_CHECKS))

    def test_cli_invalid_inventory_is_nonzero_and_not_a_green_row(self):
        checks = json.loads(json.dumps(self.checks))
        del checks["home-base"]["aarch64-linux"]
        with tempfile.TemporaryDirectory() as workdir:
            checks_path = pathlib.Path(workdir) / "checks.json"
            save(checks_path, checks)
            result = subprocess.run(
                [sys.executable, str(SCRIPT), "matrix", "--root", str(self.repo),
                 "--checks", str(checks_path), "--dag", str(FIXTURES / "dag.json")],
                capture_output=True, text=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no eligible shards", result.stderr)
        self.assertEqual(json.loads(result.stdout), {"include": []})

    def test_cli_missing_inventory_is_a_named_failure_without_traceback(self):
        with tempfile.TemporaryDirectory() as workdir:
            result = subprocess.run(
                [sys.executable, str(SCRIPT), "matrix", "--root", str(self.repo),
                 "--checks", str(pathlib.Path(workdir) / "missing.json"),
                 "--dag", str(FIXTURES / "dag.json")],
                capture_output=True, text=True)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("cannot load inventory", result.stderr)
        self.assertIn("--checks", result.stderr)
        self.assertNotIn("Traceback", result.stderr)
        self.assertEqual(json.loads(result.stdout), {"include": []})

    def test_cli_invalid_inventory_json_is_a_named_failure_without_traceback(self):
        with tempfile.TemporaryDirectory() as workdir:
            checks = pathlib.Path(workdir) / "checks.json"
            checks.write_text("{not json\n")
            result = subprocess.run(
                [sys.executable, str(SCRIPT), "matrix", "--root", str(self.repo),
                 "--checks", str(checks), "--dag", str(FIXTURES / "dag.json")],
                capture_output=True, text=True)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("cannot load inventory", result.stderr)
        self.assertIn("invalid JSON", result.stderr)
        self.assertNotIn("Traceback", result.stderr)
        self.assertEqual(json.loads(result.stdout), {"include": []})


class InventoryCrossCheckTests(unittest.TestCase):
    def test_workflow_inventory_covers_all_areas(self):
        checks, dag = workflow_area_inventory(CI.read_text())
        areas = area_directories()
        self.assertEqual(sorted(checks), areas)
        self.assertEqual(sorted(dag), areas)
        for area in areas:
            with self.subTest(area=area):
                manifest = load(REPO / "flakes" / area / "area.json")
                self.assertEqual(sorted(manifest["systems"]), sorted(checks[area]))
                self.assertEqual(manifest["id"], area)
                for system, names in checks[area].items():
                    self.assertTrue(names, "%s %s" % (area, system))

    def test_root_check_inventory_records_every_lane_and_filtered_name(self):
        inventory = load(ROOT_CHECKS)
        self.assertEqual(inventory["schemaVersion"], 1)
        self.assertEqual(inventory["system"], "aarch64-darwin")
        self.assertTrue(inventory["fullTriggers"])
        self.assertIn("flake.lock", inventory["fullTriggers"])
        self.assertIn(".github/**", inventory["fullTriggers"])
        self.assertTrue(inventory["nixIgnored"]["AGENTS.md"])
        for lane in ("lima-config", "fly-shell"):
            self.assertTrue(inventory["lanes"][lane]["triggers"])
        pattern = re.compile(inventory["buildFilter"])
        root = {}
        for name, entry in inventory["selectors"].items():
            self.assertTrue(entry["owner"], name)
            if entry["lane"] == "root":
                root[name] = entry.get("system", "aarch64-darwin")
                self.assertFalse(pattern.match(name), name)
                self.assertTrue(entry["triggers"], name)
            else:
                self.assertTrue(entry["reason"], name)
                self.assertTrue(pattern.match(name), name)
        # Deliberate pin: adding or removing a root selector is a reviewed
        # routing change, so this count must be updated in the same slice.
        self.assertEqual(len(root), 69)
        self.assertEqual(sum(1 for system in root.values()
                             if system == "aarch64-darwin"), 63)
        self.assertEqual(sum(1 for system in root.values()
                             if system == "aarch64-linux"), 6)
        self.assertIn("dependency-cooldown", root)
        self.assertEqual(root["dependency-cooldown"], "aarch64-linux")
        self.assertEqual(root["nixvim-config"], "aarch64-darwin")
        self.assertIn("fly-app-generator", inventory["linuxIgnored"])
        self.assertIn("sqlite-backup-verify-wiring", root)
        self.assertIn("nixvim-config", root)
        self.assertEqual(root["nixtest-root-agentmemory-matrix"], "aarch64-darwin")
        self.assertEqual(root["nixtest-root-ast-grep"], "aarch64-darwin")
        self.assertEqual(root["nixtest-root-fly-source"], "aarch64-darwin")
        self.assertEqual(root["nixtest-root-gh-stack"], "aarch64-darwin")
        self.assertEqual(root["nixtest-root-grep-app"], "aarch64-darwin")
        self.assertEqual(root["nixtest-root-litellm-catalog"], "aarch64-darwin")
        self.assertEqual(root["nixtest-root-git-mcp-signing"], "aarch64-darwin")
        self.assertEqual(root["nixtest-root-git-mcp-source"], "aarch64-darwin")
        self.assertEqual(root["nixtest-root-pi"], "aarch64-darwin")
        self.assertEqual(root["nixtest-root-rtk"], "aarch64-darwin")
        for name in (
            "nixtest-root-personal-tailscale",
            "nixtest-root-lima",
        ):
            with self.subTest(check=name):
                self.assertEqual(root[name], "aarch64-darwin")
        self.assertIn("sops-single-file-per-config", root)
        self.assertIn("sops-store-closure", root)
        self.assertNotIn("lima-vm-config-validate", root)
        # The full build uses the inventory-filtered selector list instead of
        # a second regex, so a migrated check cannot reappear on macOS.
        self.assertIn("root-selectors", CI.read_text())

    def test_lockfile_hash_inventory_maps_reviewed_dependency_outputs(self):
        inventory = load(LOCKFILE_HASHES)
        self.assertEqual(inventory["schemaVersion"], 1)
        self.assertEqual(CI_PLAN.validate_lockfile_inventory(inventory), [])
        entries = {entry["id"]: entry for entry in inventory["entries"]}
        self.assertEqual(sorted(entries), [
            "gh-stack-mcp", "mcpproxy-purge-tool-calls", "pi-lens",
            "pi-mcpproxy-go", "rpiv-ask-user-question", "rpiv-todo",
        ])
        expected = {
            "gh-stack-mcp": ("flakes/mcp", "goModules",
                             "flakes/mcp/pkgs/mcp-servers.nix", "vendorHash"),
            "mcpproxy-purge-tool-calls": (
                "flakes/mcp", "goModules", "flakes/mcp/pkgs/mcp-servers.nix",
                "vendorHash"),
            "pi-lens": ("flakes/pi", "npmDeps", "flakes/pi/pkgs/pi-lens.nix",
                        "npmDepsHash"),
            "pi-mcpproxy-go": (
                "flakes/pi", "npmDeps", "flakes/pi/pkgs/pi-mcpproxy-go.nix",
                "npmDepsHash"),
            "rpiv-ask-user-question": (
                "flakes/pi", "npmDeps",
                "flakes/pi/pkgs/rpiv-ask-user-question.nix", "npmDepsHash"),
            "rpiv-todo": ("flakes/pi", "npmDeps", "flakes/pi/pkgs/rpiv-todo.nix",
                          "npmDepsHash"),
        }
        for package_id, fields in expected.items():
            entry = entries[package_id]
            self.assertEqual(
                (entry["flake"], entry["output"], entry["hashFile"],
                 entry["hashField"]), fields, package_id)
            hash_file = REPO / entry["hashFile"]
            self.assertTrue(hash_file.is_file(), package_id)
            self.assertIn(entry["hashField"], hash_file.read_text(), package_id)
        self.assertEqual(entries["gh-stack-mcp"]["paths"], [
            "flakes/mcp/pkgs/gh-stack-mcp/go.mod",
            "flakes/mcp/pkgs/gh-stack-mcp/go.sum",
        ])
        for entry in inventory["entries"]:
            self.assertTrue(entry["paths"], entry["id"])

    def test_check_inventory_fails_by_name_on_drift(self):
        inventory = load(ROOT_CHECKS)
        live = sorted(inventory["selectors"])
        with tempfile.TemporaryDirectory() as workdir:
            live_path = pathlib.Path(workdir) / "live.json"
            live_path.write_text(json.dumps(live))
            result = subprocess.run(
                [sys.executable, str(PLAN_SCRIPT), "check-inventory",
                 "--inventory", str(ROOT_CHECKS), "--live", str(live_path)],
                capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)

            live_path.write_text(json.dumps(live + ["ghost-check"]))
            missing = subprocess.run(
                [sys.executable, str(PLAN_SCRIPT), "check-inventory",
                 "--inventory", str(ROOT_CHECKS), "--live", str(live_path)],
                capture_output=True, text=True)
            self.assertNotEqual(missing.returncode, 0)
            self.assertIn("ghost-check", missing.stderr)

            missing_darwin = [name for name in live if name != "nixvim-config"]
            live_path.write_text(json.dumps(missing_darwin))
            extra = subprocess.run(
                [sys.executable, str(PLAN_SCRIPT), "check-inventory",
                 "--inventory", str(ROOT_CHECKS), "--live", str(live_path)],
                capture_output=True, text=True)
            self.assertNotEqual(extra.returncode, 0)
            self.assertIn("nixvim-config", extra.stderr)

            live_linux = sorted(set(live) | set(inventory["linuxIgnored"]))
            missing_linux = [name for name in live_linux if name != "dependency-cooldown"]
            live_path.write_text(json.dumps(missing_linux))
            live_path.with_name("darwin.json").write_text(json.dumps(
                [name for name in live if name != "dependency-cooldown"]))
            darwin_view = subprocess.run(
                [sys.executable, str(PLAN_SCRIPT), "check-inventory",
                 "--inventory", str(ROOT_CHECKS), "--live",
                 str(live_path.with_name("darwin.json"))],
                capture_output=True, text=True)
            self.assertEqual(darwin_view.returncode, 0, darwin_view.stderr)
            linux_view = subprocess.run(
                [sys.executable, str(PLAN_SCRIPT), "check-inventory",
                 "--inventory", str(ROOT_CHECKS), "--system", "aarch64-linux",
                 "--live", str(live_path)],
                capture_output=True, text=True)
            self.assertNotEqual(linux_view.returncode, 0)
            self.assertIn("dependency-cooldown", linux_view.stderr)

            live_path.with_name("linux.json").write_text(json.dumps(live_linux))
            complete_linux = subprocess.run(
                [sys.executable, str(PLAN_SCRIPT), "check-inventory",
                 "--inventory", str(ROOT_CHECKS), "--system", "aarch64-linux",
                 "--live", str(live_path.with_name("linux.json"))],
                capture_output=True, text=True)
            self.assertEqual(complete_linux.returncode, 0, complete_linux.stderr)

    def test_check_inventory_fails_when_a_declared_companion_app_is_missing(self):
        inventory = load(ROOT_CHECKS)
        live_checks = sorted(inventory["selectors"])
        live_apps = sorted({companion for entry in inventory["selectors"].values()
                            for companion in entry.get("companions", [])})
        self.assertIn("nixtest-eval-root-litellm-catalog", live_apps)
        with tempfile.TemporaryDirectory() as workdir:
            work = pathlib.Path(workdir)
            (work / "checks.json").write_text(json.dumps(live_checks))
            (work / "apps.json").write_text(json.dumps(live_apps))
            command = [
                sys.executable, str(PLAN_SCRIPT), "check-inventory",
                "--inventory", str(ROOT_CHECKS),
                "--live", str(work / "checks.json"),
                "--live-apps", str(work / "apps.json"),
            ]
            complete = subprocess.run(command, capture_output=True, text=True,
                                      check=False)
            self.assertEqual(complete.returncode, 0, complete.stderr)
            (work / "apps.json").write_text(json.dumps([
                name for name in live_apps
                if name != "nixtest-eval-root-litellm-catalog"]))
            missing = subprocess.run(command, capture_output=True, text=True,
                                     check=False)
            self.assertNotEqual(missing.returncode, 0)
            self.assertIn("nixtest-eval-root-litellm-catalog", missing.stderr)
            self.assertIn("nixtest-root-litellm-catalog", missing.stderr)

    def test_area_inventories_match_workflow_and_root_scope(self):
        checks, dag = workflow_area_inventory(CI.read_text())
        self.assertEqual(checks["fly"]["aarch64-linux"], FLY_CHECKS)
        self.assertEqual(checks["audiomxd-governor"], {"aarch64-darwin": ["audiomxd-governor"]})
        self.assertEqual(checks["builders"], {
            system: BUILDERS_CHECKS for system in BUILDERS_SYSTEMS
        })
        self.assertEqual(checks["fabro"], {
            system: FABRO_CHECKS for system in FABRO_SYSTEMS
        })
        self.assertEqual(checks["fabro-vm"], {
            system: FABRO_VM_CHECKS for system in FABRO_VM_SYSTEMS
        })
        self.assertEqual(checks["opencode"], OPENCODE_CHECKS)
        self.assertEqual(checks["agentmemory"], {
            system: AGENTMEMORY_CHECKS for system in AGENTMEMORY_SYSTEMS
        })
        self.assertEqual(checks["home-base"], {
            system: HOME_BASE_CHECKS for system in HOME_BASE_SYSTEMS
        })
        self.assertEqual(checks["packages"], {system: PACKAGES_CHECKS for system in PACKAGES_SYSTEMS})
        self.assertEqual(checks["nixvim"], {system: NIXVIM_CHECKS for system in NIXVIM_SYSTEMS})
        self.assertEqual(checks["macos-desktop"], {
            "aarch64-darwin": MACOS_DESKTOP_DARWIN_CHECKS,
            "x86_64-darwin": MACOS_DESKTOP_X86_CHECKS,
            "aarch64-linux": MACOS_DESKTOP_LINUX_CHECKS,
        })
        self.assertEqual(checks["sqlite-backup"], {
            "aarch64-darwin": SQLITE_BACKUP_DARWIN_CHECKS,
            "x86_64-darwin": SQLITE_BACKUP_X86_CHECKS,
            "aarch64-linux": SQLITE_BACKUP_LINUX_CHECKS,
        })
        self.assertEqual(checks["mcp"], MCP_CHECKS)
        self.assertEqual(checks["sdd"], {system: SDD_CHECKS for system in SDD_SYSTEMS})
        self.assertEqual(checks["pi"], {system: PI_CHECKS for system in PI_SYSTEMS})
        self.assertEqual(checks["litellm"], LITELLM_CHECKS)
        self.assertEqual(checks["rex"], REX_CHECKS)
        self.assertEqual(dag, {
            "agents": [],
            "agentmemory": ["packages"],
            "audiomxd-governor": [],
            "builders": ["packages"],
            "fabro": ["packages"],
            "fabro-vm": ["packages"],
            "fly": [],
            "home-base": ["packages"],
            "litellm": ["packages"],
            "macos-desktop": [],
            "nixvim": ["packages"],
            "mcp": ["packages"],
            "opencode": ["packages", "agents"],
            "packages": [],
            "pi": ["packages", "agents"],
            "rex": [],
            "sdd": ["packages"],
            "sqlite-backup": ["packages"],
        })
        self.assertEqual(flake_scope_inventory("fly"), {"aarch64-linux": FLY_CHECKS})
        self.assertEqual(
            flake_scope_inventory("builders"),
            {system: BUILDERS_CHECKS for system in BUILDERS_SYSTEMS},
        )
        self.assertEqual(
            flake_scope_inventory("fabro"),
            {system: FABRO_CHECKS for system in FABRO_SYSTEMS},
        )
        self.assertEqual(
            flake_scope_inventory("fabro-vm"),
            {system: FABRO_VM_CHECKS for system in FABRO_VM_SYSTEMS},
        )
        self.assertEqual(flake_scope_inventory("opencode"), OPENCODE_CHECKS)
        self.assertEqual(
            flake_scope_inventory("agentmemory"),
            {system: AGENTMEMORY_CHECKS for system in AGENTMEMORY_SYSTEMS},
        )
        self.assertEqual(
            flake_scope_inventory("home-base"),
            {system: HOME_BASE_CHECKS for system in HOME_BASE_SYSTEMS},
        )
        self.assertEqual(
            flake_scope_inventory("packages"),
            {system: PACKAGES_CHECKS for system in PACKAGES_SYSTEMS},
        )
        self.assertEqual(
            flake_scope_inventory("nixvim"),
            {system: NIXVIM_CHECKS for system in NIXVIM_SYSTEMS},
        )
        self.assertEqual(
            flake_scope_inventory("macos-desktop"),
            {
                "aarch64-darwin": MACOS_DESKTOP_DARWIN_CHECKS,
                "x86_64-darwin": MACOS_DESKTOP_X86_CHECKS,
                "aarch64-linux": MACOS_DESKTOP_LINUX_CHECKS,
            },
        )
        self.assertEqual(
            flake_scope_inventory("sqlite-backup"),
            {
                "aarch64-darwin": SQLITE_BACKUP_DARWIN_CHECKS,
                "x86_64-darwin": SQLITE_BACKUP_X86_CHECKS,
                "aarch64-linux": SQLITE_BACKUP_LINUX_CHECKS,
            },
        )
        self.assertEqual(flake_scope_inventory("mcp"), MCP_CHECKS)
        self.assertEqual(
            flake_scope_inventory("sdd"), {system: SDD_CHECKS for system in SDD_SYSTEMS}
        )
        self.assertEqual(
            flake_scope_inventory("pi"), {system: PI_CHECKS for system in PI_SYSTEMS}
        )
        self.assertEqual(
            flake_scope_inventory("agents"), {system: AGENTS_CHECKS for system in AGENTS_SYSTEMS}
        )
        self.assertEqual(flake_scope_inventory("litellm"), LITELLM_CHECKS)
        fly = load(REPO / "flakes" / "fly" / "area.json")
        self.assertEqual(fly["systems"], ["aarch64-linux"])
        builders = load(REPO / "flakes" / "builders" / "area.json")
        self.assertEqual(builders["systems"], BUILDERS_SYSTEMS)
        fabro = load(REPO / "flakes" / "fabro" / "area.json")
        self.assertEqual(fabro["systems"], FABRO_SYSTEMS)
        fabro_vm = load(REPO / "flakes" / "fabro-vm" / "area.json")
        self.assertEqual(fabro_vm["systems"], FABRO_VM_SYSTEMS)
        opencode = load(REPO / "flakes" / "opencode" / "area.json")
        self.assertEqual(opencode["systems"], OPENCODE_SYSTEMS)
        agentmemory = load(REPO / "flakes" / "agentmemory" / "area.json")
        self.assertEqual(agentmemory["systems"], AGENTMEMORY_SYSTEMS)
        home_base = load(REPO / "flakes" / "home-base" / "area.json")
        self.assertEqual(home_base["systems"], HOME_BASE_SYSTEMS)
        packages = load(REPO / "flakes" / "packages" / "area.json")
        self.assertEqual(packages["systems"], PACKAGES_SYSTEMS)
        nixvim = load(REPO / "flakes" / "nixvim" / "area.json")
        self.assertEqual(nixvim["systems"], NIXVIM_SYSTEMS)
        macos_desktop = load(REPO / "flakes" / "macos-desktop" / "area.json")
        self.assertEqual(macos_desktop["systems"], MACOS_DESKTOP_SYSTEMS)
        sqlite_backup = load(REPO / "flakes" / "sqlite-backup" / "area.json")
        self.assertEqual(sqlite_backup["systems"], SQLITE_BACKUP_SYSTEMS)
        mcp = load(REPO / "flakes" / "mcp" / "area.json")
        self.assertEqual(mcp["systems"], MCP_SYSTEMS)
        sdd = load(REPO / "flakes" / "sdd" / "area.json")
        self.assertEqual(sdd["systems"], SDD_SYSTEMS)
        pi = load(REPO / "flakes" / "pi" / "area.json")
        self.assertEqual(pi["systems"], PI_SYSTEMS)
        litellm = load(REPO / "flakes" / "litellm" / "area.json")
        self.assertEqual(litellm["systems"], LITELLM_SYSTEMS)


class RootCompanionCatalogTests(unittest.TestCase):
    def setUp(self):
        self.inventory = load(ROOT_CHECKS)

    def failures(self, inventory):
        return "\n".join(CI_PLAN.validate_inventory(inventory))

    def mutated(self):
        return json.loads(json.dumps(self.inventory))

    def test_catalog_declares_each_evaluator_companion_once(self):
        declared = {}
        for name, entry in self.inventory["selectors"].items():
            for companion in entry.get("companions", []):
                self.assertNotIn(companion, declared, companion)
                declared[companion] = name
        self.assertEqual(declared, {
            "nixtest-eval-root-registration": "nixtest-conformance",
            "nixtest-eval-root-git-mcp-signing": "nixtest-root-git-mcp-signing",
            "nixtest-eval-root-litellm-catalog": "nixtest-root-litellm-catalog",
        })
        self.assertEqual(CI_PLAN.validate_inventory(self.inventory), [])

    def test_catalog_rejects_malformed_companion_lists(self):
        for companions, needle in (
            ("nixtest-eval-root-litellm-catalog", "nonempty list"),
            ([], "nonempty list"),
            (["root-litellm-catalog"], "must start with"),
            (["nixtest-eval-root-litellm-catalog",
              "nixtest-eval-root-litellm-catalog"], "repeats"),
            ([42], "empty or non-string"),
        ):
            with self.subTest(companions=companions):
                inventory = self.mutated()
                inventory["selectors"]["nixtest-root-litellm-catalog"][
                    "companions"] = companions
                result = self.failures(inventory)
                self.assertIn("nixtest-root-litellm-catalog", result)
                self.assertIn(needle, result)

    def test_catalog_rejects_a_companion_outside_the_root_lane(self):
        inventory = self.mutated()
        inventory["selectors"]["agentmemory-opencode-matrix"]["companions"] = [
            "nixtest-eval-root-registration"]
        result = self.failures(inventory)
        self.assertIn("agentmemory-opencode-matrix", result)
        self.assertIn("lane", result)

    def test_catalog_rejects_a_companion_shared_by_two_selectors(self):
        inventory = self.mutated()
        inventory["selectors"]["nixtest-root-git-mcp-signing"]["companions"] = [
            "nixtest-eval-root-litellm-catalog"]
        result = self.failures(inventory)
        self.assertIn("nixtest-eval-root-litellm-catalog", result)
        self.assertIn("both", result)


class WorkflowContractTests(unittest.TestCase):
    def setUp(self):
        self.text = CI.read_text()
        self.shell = ShellStep(self)

    def dispatch(self, **env):
        base = {
            "EVENT_NAME": "pull_request",
            "ACTION": "opened",
            "LABELS": "",
            "PR_AUTHOR": "someone",
            "STACK_POSITION": "",
            "STACK_SIZE": "",
            "STACK_PRESENT": "",
            "BASE_SHA": "base",
            "HEAD_SHA": "head",
            "FAKE_GIT_DIFF": "flake/outputs.nix",
        }
        base.update(env)
        result, outputs = self.shell.run(step_run(self.text, "Plan jobs"), base)
        self.assertEqual(result.returncode, 0, result.stderr)
        return outputs

    def test_dispatch_events_still_plan_the_legacy_jobs_and_area_lane(self):
        expected = {
            "commit-count": "true",
            "size": "true",
            "codeql": "true",
            "prek": "true",
            "gitleaks": "true",
            "flake-check": "true",
            "lima-config": "true",
            "area": "true",
            "nix-mode": "full",
        }
        opened = self.dispatch()
        for key, value in expected.items():
            self.assertEqual(opened[key], value, key)

        labeled = self.dispatch(ACTION="labeled")
        for key, value in expected.items():
            self.assertEqual(labeled[key], value, key)

        overridden = self.dispatch(LABELS="Override: PR Size Check")
        self.assertEqual(overridden["size"], "false")
        self.assertEqual(overridden["flake-check"], "true")
        self.assertEqual(overridden["nix-mode"], "full")

        stacked = self.dispatch(STACK_POSITION="3", STACK_SIZE="4")
        self.assertEqual(stacked["codeql"], "true")
        self.assertEqual(stacked["prek"], "true")
        self.assertEqual(stacked["gitleaks"], "true")
        self.assertEqual(stacked["nix-mode"], "off")
        for key in ("flake-check", "lima-config", "area"):
            self.assertEqual(stacked[key], "false", key)

        stacked_tip = self.dispatch(STACK_POSITION="4", STACK_SIZE="4",
                                    FAKE_GIT_DIFF=".kiro/specs/example/tasks.md")
        self.assertEqual(stacked_tip["nix-mode"], "full")

        pushed = self.dispatch(EVENT_NAME="push", BASE_SHA="a" * 40)
        self.assertEqual(pushed["commit-count"], "false")
        self.assertEqual(pushed["size"], "false")
        for key in ("codeql", "prek", "gitleaks", "flake-check", "lima-config", "area"):
            self.assertEqual(pushed[key], "true", key)
        self.assertEqual(pushed["nix-mode"], "full")

        scheduled = self.dispatch(EVENT_NAME="schedule")
        self.assertEqual(scheduled["codeql"], "true")
        for key in ("commit-count", "size", "prek", "gitleaks", "flake-check",
                    "lima-config", "area"):
            self.assertEqual(scheduled[key], "false", key)
        self.assertEqual(scheduled["nix-mode"], "off")
        self.assertEqual(scheduled["lockfile-hashes"], "[]")

    def test_kiro_only_skip_still_disables_codeql_and_area_lanes(self):
        outputs = self.dispatch(FAKE_GIT_DIFF=".kiro/specs/example/tasks.md")
        self.assertEqual(outputs["prek"], "true")
        for key in ("codeql", "gitleaks", "flake-check", "lima-config", "area"):
            self.assertEqual(outputs[key], "false", key)
        self.assertEqual(outputs["nix-mode"], "off")

    def test_agents_markdown_is_classified_without_nix_ci(self):
        outputs = self.dispatch(FAKE_GIT_DIFF="AGENTS.md")
        self.assertEqual(outputs["nix-mode"], "off")
        for key in ("flake-check", "lima-config", "area"):
            self.assertEqual(outputs[key], "false", key)
        self.assertEqual(outputs["prek"], "true")

        mixed = self.dispatch(
            FAKE_GIT_DIFF="AGENTS.md flakes/nixvim/plugins/example.nix")
        self.assertEqual(mixed["nix-mode"], "scoped")
        self.assertNotIn("fallback", json.loads(mixed["plan"]))

    def test_dispatch_classifies_scoped_and_unknown_paths(self):
        nixvim = self.dispatch(FAKE_GIT_DIFF="flakes/nixvim/plugins/example.nix")
        self.assertEqual(nixvim["nix-mode"], "scoped")
        self.assertEqual(json.loads(nixvim["plan"])["paths"],
                         ["flakes/nixvim/plugins/example.nix"])

        unknown = self.dispatch(FAKE_GIT_DIFF="untracked-mystery.bin")
        self.assertEqual(unknown["nix-mode"], "full")
        self.assertIn("not classified", json.loads(unknown["plan"])["reason"])

        labeled = self.dispatch(ACTION="labeled",
                                FAKE_GIT_DIFF="flakes/nixvim/plugins/example.nix")
        self.assertEqual(labeled["nix-mode"], "scoped")
        for key in ("codeql", "prek", "gitleaks", "flake-check", "area"):
            self.assertEqual(labeled[key], "true", key)

    def test_dispatch_rejects_unreliable_stack_and_diff(self):
        for position, size in (("0", "4"), ("5", "4"), ("x", "4"), ("3", "")):
            outputs = self.dispatch(STACK_POSITION=position, STACK_SIZE=size)
            self.assertEqual(outputs["nix-mode"], "full", (position, size))
        incomplete = self.dispatch(STACK_PRESENT="true")
        self.assertEqual(incomplete["nix-mode"], "full")

        missing = self.dispatch(FAKE_GIT_MERGE_FAIL="1")
        self.assertEqual(missing["nix-mode"], "full")
        self.assertIn("merge base", json.loads(missing["plan"])["reason"])

    def lockfile_plan(self, outputs):
        return (json.loads(outputs["lockfile-hashes"]),
                json.loads(outputs["lockfile-hashes-triggers"]))

    def test_lockfile_hash_plan_selects_watched_npm_and_go_owners(self):
        outputs = self.dispatch(
            FAKE_GIT_DIFF="flakes/pi/pkgs/pi-lens/package-lock.json")
        packages, triggers = self.lockfile_plan(outputs)
        self.assertEqual(packages, ["pi-lens"])
        self.assertEqual(triggers, {
            "pi-lens": ["flakes/pi/pkgs/pi-lens/package-lock.json"]})

        outputs = self.dispatch(
            FAKE_GIT_DIFF="flakes/pi/extensions/pi-mcpproxy-go/package-lock.json")
        self.assertEqual(self.lockfile_plan(outputs)[0], ["pi-mcpproxy-go"])

        outputs = self.dispatch(
            FAKE_GIT_DIFF="flakes/mcp/pkgs/gh-stack-mcp/go.mod "
                          "flakes/mcp/pkgs/gh-stack-mcp/go.sum")
        packages, triggers = self.lockfile_plan(outputs)
        self.assertEqual(packages, ["gh-stack-mcp"])
        self.assertEqual(triggers, {"gh-stack-mcp": [
            "flakes/mcp/pkgs/gh-stack-mcp/go.mod",
            "flakes/mcp/pkgs/gh-stack-mcp/go.sum",
        ]})

        outputs = self.dispatch(
            FAKE_GIT_DIFF="flakes/mcp/scripts/mcpproxy-purge-tool-calls/go.sum")
        self.assertEqual(self.lockfile_plan(outputs)[0],
                         ["mcpproxy-purge-tool-calls"])

    def test_lockfile_hash_plan_ignores_unregistered_paths(self):
        for path in (
            "docs/flake-layout.md",
            "flakes/pi/flake.lock",
            "flakes/mcp/flake.nix",
            "flakes/mcp/pkgs/storage-mcp/package-lock.json",
            "scripts/ci-plan.py",
        ):
            outputs = self.dispatch(FAKE_GIT_DIFF=path)
            self.assertEqual(self.lockfile_plan(outputs), ([], {}), path)

    def test_lockfile_hash_plan_survives_skips_authors_labels_and_plan_bounds(self):
        watched = "flakes/pi/pkgs/pi-lens/package-lock.json"
        stacked = self.dispatch(
            STACK_POSITION="3", STACK_SIZE="4", FAKE_GIT_DIFF=watched)
        self.assertEqual(stacked["nix-mode"], "off")
        self.assertEqual(self.lockfile_plan(stacked)[0], ["pi-lens"])

        dependabot = self.dispatch(
            PR_AUTHOR="dependabot[bot]", FAKE_GIT_DIFF=watched)
        self.assertEqual(self.lockfile_plan(dependabot)[0], ["pi-lens"])

        labeled = self.dispatch(
            LABELS="Override: PR Size Check", FAKE_GIT_DIFF=watched)
        self.assertEqual(self.lockfile_plan(labeled)[0], ["pi-lens"])

        with tempfile.TemporaryDirectory() as workdir:
            paths = pathlib.Path(workdir) / "paths"
            filler = [".kiro/specs/filler-%05d.md" % index for index in range(5000)]
            payload = "\0".join(filler + [watched]).encode()
            paths.write_bytes(payload + b"\0")
            bounded = self.dispatch(FAKE_GIT_DIFF="", FAKE_GIT_DIFF_FILE=str(paths))
        plan = json.loads(bounded["plan"])
        self.assertEqual(bounded["nix-mode"], "full")
        self.assertEqual(plan["paths"], [])
        self.assertIn("plan bound", plan["reason"])
        self.assertEqual(self.lockfile_plan(bounded)[0], ["pi-lens"])

    def test_uncomputable_diff_verifies_every_mapped_package(self):
        outputs = self.dispatch(FAKE_GIT_MERGE_FAIL="1",
                                FAKE_GIT_DIFF="flakes/pi/pkgs/pi-lens/package-lock.json")
        inventory = load(LOCKFILE_HASHES)
        packages, triggers = self.lockfile_plan(outputs)
        self.assertEqual(outputs["nix-mode"], "full")
        self.assertEqual(len(packages), len(inventory["entries"]))
        self.assertEqual(sorted(packages), sorted(entry["id"] for entry in inventory["entries"]))
        self.assertEqual(triggers, {package: [] for package in packages})

    def test_dispatch_keeps_nul_delimited_paths_with_spaces_and_newlines(self):
        with tempfile.TemporaryDirectory() as workdir:
            paths = pathlib.Path(workdir) / "paths"
            paths.write_bytes(b"flakes/nixvim/asset with space.md\0"
                              b"flakes/nixvim/line\nbreak.md\0")
            outputs = self.dispatch(FAKE_GIT_DIFF="", FAKE_GIT_DIFF_FILE=str(paths))
        plan = json.loads(outputs["plan"])
        self.assertEqual(plan["paths"],
                         ["flakes/nixvim/asset with space.md", "flakes/nixvim/line\nbreak.md"])
        self.assertEqual(outputs["nix-mode"], "scoped")

    def test_legacy_root_jobs_and_exclusions_remain(self):
        for job in ("dispatch:", "commit-count:", "size:", "prek:",
                    "gitleaks:", "flake-check:", "lima-config:", "analyze:"):
            self.assertRegex(self.text, r"(?m)^  " + re.escape(job))
        self.assertNotRegex(self.text, r"(?m)^  auto-merge:")
        self.assertIn("prek run --all-files", self.text)
        self.assertIn("gitleaks/gitleaks-action@v3.0.0", self.text)
        self.assertIn("github/codeql-action/analyze@v4.39.5", self.text)
        self.assertIn("if: github.event_name == 'push'", self.text)
        self.assertIn("nix flake check --no-build --show-trace --keep-going", self.text)
        self.assertIn("flake-check-linux:", self.text)
        self.assertIn("root-selectors-linux", self.text)
        self.assertIn("build-users-group =", self.text)
        lima = self.text.split("\n  lima-config:\n", 1)[1].split("\n  scope-matrix:\n", 1)[0]
        self.assertNotIn("build-users-group", lima)

    def runner(self, job):
        block = self.text.split(f"\n  {job}:\n", 1)[1]
        match = re.search(r"(?m)^    runs-on: (.+)$", block)
        self.assertIsNotNone(match, job)
        assert match is not None
        return match.group(1).strip()

    def test_prek_keeps_the_devshell_command_on_arm_linux(self):
        self.assertEqual(self.runner("prek"), "ubuntu-24.04-arm")
        prek = self.text.split("\n  prek:\n", 1)[1].split("\n  gitleaks:\n", 1)[0]
        self.assertIn("nix develop --command prek run --all-files", prek)
        self.assertIn("if: failure()", prek)
        self.assertIn("git --no-pager diff", prek)

    def test_kiro_only_pr_plans_no_macos_job(self):
        outputs = self.dispatch(FAKE_GIT_DIFF=".kiro/specs/example/tasks.md")
        self.assertEqual(outputs["nix-mode"], "off")
        self.assertEqual(outputs["prek"], "true")
        for key in ("codeql", "gitleaks", "flake-check", "lima-config", "area"):
            self.assertEqual(outputs[key], "false", key)
        for job in ("commit-count", "size", "prek"):
            self.assertNotEqual(self.runner(job), "macos-latest", job)

    def test_area_jobs_use_the_matrix_and_native_platform_guard(self):
        matrix = self.text.split("\n  scope-matrix:\n", 1)[1].split("\n  area-checks:\n", 1)[0]
        self.assertIn("python3 scripts/flake-scope.py matrix", matrix)
        self.assertIn("--policy .github/ci-area-policy.json", matrix)
        checks, _ = workflow_area_inventory(self.text)
        self.assertEqual(sorted(checks), area_directories())
        for area in checks:
            self.assertIn('"%s": {' % area, matrix)
        area = self.text.split("\n  area-checks:\n", 1)[1].split("\n  fly-shell:\n", 1)[0]
        self.assertIn("matrix: ${{ fromJSON(needs.scope-matrix.outputs.matrix) }}", area)
        self.assertIn("runs-on: ${{ matrix.runner }}", area)
        self.assertIn("Run builds as the runner user", area)
        self.assertIn('if [[ "${{ runner.os }}" == "macOS" ]]', area)
        self.assertIn("build-users-group =", area)
        self.assertIn("launchctl kickstart -k system/org.nixos.nix-daemon", area)
        self.assertIn("systemctl restart nix-daemon", area)
        self.assertIn('nix build --no-link "path:.?dir=flakes/${AREA}#checks.${SYSTEM}.${check}"', area)
        self.assertIn("nix eval --raw --impure --expr builtins.currentSystem", area)
        self.assertIn("lane` and `flake` matrix fields are informational", area)
        self.assertNotIn("needs: [dispatch, flake-check]", area)
        shell = self.text.split("\n  fly-shell:\n", 1)[1].split("\n  result:\n", 1)[0]
        self.assertIn("needs: [dispatch, scope-matrix]", shell)
        self.assertIn("runs-on: ubuntu-24.04-arm", shell)
        self.assertIn('"$(uname -s)" != "Linux"', shell)
        self.assertIn('"$(uname -m)" != "aarch64"', shell)
        self.assertIn("node --test tests/fly-app/deploy.test.js", shell)
        for harness in ("publish.test.py", "reconcile.test.py", "deploy-credentials.test.py"):
            self.assertIn(harness, shell)
        self.assertIn("fly-python-harness-fixture-fetch", shell)

    def test_home_base_row_stages_test_inputs_before_the_build_loop(self):
        area = self.text.split("\n  area-checks:\n", 1)[1].split("\n  fly-shell:\n", 1)[0]
        stage = workflow_step_block(self.text, "Stage test inputs")
        preflight = workflow_step_block(self.text, "Preflight staged test inputs")
        for block in (stage, preflight):
            self.assertIn("if: matrix.area == 'home-base'", block)
            self.assertNotIn("continue-on-error", block)
        self.assertIn(
            'python3 scripts/nixtest-stage-inputs.py stage --root . --system "$SYSTEM" '
            '--cache-dir "$RUNNER_TEMP/nixtest-stage"',
            stage,
        )
        self.assertIn(
            'python3 scripts/nixtest-stage-inputs.py check --root . --system "$SYSTEM" '
            '--cache-dir "$RUNNER_TEMP/nixtest-stage"',
            preflight,
        )
        self.assertLess(area.index("Stage test inputs"),
                        area.index("Preflight staged test inputs"))
        self.assertLess(area.index("Preflight staged test inputs"),
                        area.index("Build area checks"))
        checks, _ = workflow_area_inventory(self.text)
        self.assertIn("nixtest-tailscale-serve",
                      checks["home-base"]["aarch64-darwin"])

        self.shell.stub(
            "python3",
            "#!/usr/bin/env bash\n"
            "set -euo pipefail\n"
            "printf '%s\\n' \"$*\" >> \"$PYTHON_LOG\"\n"
            "exit \"${FAKE_PYTHON_STATUS:-0}\"\n",
        )
        log = self.shell.root / "python-args"
        env = {
            "SYSTEM": "aarch64-darwin",
            "RUNNER_TEMP": str(self.shell.root / "tmp"),
            "PYTHON_LOG": str(log),
            "FAKE_PYTHON_STATUS": "1",
        }
        script = step_run(self.text, "Stage test inputs")
        failed, _ = self.shell.run(script, env)
        self.assertNotEqual(failed.returncode, 0)
        self.assertIn("nixtest-stage-inputs.py stage", log.read_text())
        passed, _ = self.shell.run(script, dict(env, FAKE_PYTHON_STATUS="0"))
        self.assertEqual(passed.returncode, 0, passed.stderr)

    def test_home_base_row_runs_the_gated_isolated_staging_proof(self):
        area = self.text.split("\n  area-checks:\n", 1)[1].split("\n  fly-shell:\n", 1)[0]
        proof = workflow_step_block(self.text, "Prove isolated test staging")
        self.assertIn("if: matrix.area == 'home-base'", proof)
        self.assertNotIn("continue-on-error", proof)
        self.assertIn('NIXTEST_STAGING_INTEGRATION: "1"', proof)
        self.assertIn("NIXTEST_STAGING_SYSTEM: ${{ matrix.system }}", proof)
        self.assertIn("python3 tests/nixtest-migration/staging.test.py", proof)
        self.assertLess(area.index("Preflight staged test inputs"),
                        area.index("Prove isolated test staging"))
        self.assertLess(area.index("Prove isolated test staging"),
                        area.index("Build area checks"))

        self.shell.stub(
            "python3",
            "#!/usr/bin/env bash\n"
            "set -euo pipefail\n"
            "printf '%s\\n' \"$*\" >> \"$PYTHON_LOG\"\n"
            "exit \"${FAKE_PYTHON_STATUS:-0}\"\n",
        )
        log = self.shell.root / "proof-python-args"
        env = {
            "SYSTEM": "aarch64-linux",
            "RUNNER_TEMP": str(self.shell.root / "tmp"),
            "PYTHON_LOG": str(log),
            "FAKE_PYTHON_STATUS": "1",
        }
        script = step_run(self.text, "Prove isolated test staging")
        failed, _ = self.shell.run(script, env)
        self.assertNotEqual(failed.returncode, 0)
        self.assertIn("tests/nixtest-migration/staging.test.py", log.read_text())
        passed, _ = self.shell.run(script, dict(env, FAKE_PYTHON_STATUS="0"))
        self.assertEqual(passed.returncode, 0, passed.stderr)

    def test_home_base_lane_routes_the_focused_check_and_evaluator_app(self):
        area = self.text.split("\n  area-checks:\n", 1)[1].split("\n  fly-shell:\n", 1)[0]
        checks, _ = workflow_area_inventory(self.text)
        for system in ("aarch64-darwin", "aarch64-linux"):
            self.assertIn("nixtest-tailscale-serve", checks["home-base"][system])
        with tempfile.TemporaryDirectory() as workdir:
            report, _ = full_matrix_report(workdir)
        rows = {(row["area"], row["system"]): row for row in report["include"]}
        self.assertIn("nixtest-tailscale-serve",
                      rows[("home-base", "aarch64-linux")]["checks"])
        # The reviewed area execution policy omits the standalone Home Base
        # Darwin row; root clone-isolation and personal Tailscale selectors
        # cover the composed Darwin wiring. The pilot check and app run on the
        # native ARM Linux row.
        self.assertNotIn(("home-base", "aarch64-darwin"), rows)
        self.assertNotIn(("home-base", "x86_64-darwin"), rows)

        app = workflow_step_block(self.text, "Run the Home Base evaluator app")
        self.assertIn("if: matrix.area == 'home-base'", app)
        self.assertNotIn("continue-on-error", app)
        self.assertNotIn("|| true", app)
        self.assertIn(
            "nix run 'path:.?dir=flakes/home-base#nixtest-eval-tailscale-serve'",
            app,
        )
        self.assertIn('--output "$RUNNER_TEMP/nixtest-eval-observation.json"', app)
        for earlier in (
            "Stage test inputs",
            "Preflight staged test inputs",
            "Prove isolated test staging",
            "Build area checks",
        ):
            self.assertLess(area.index(earlier),
                            area.index("Run the Home Base evaluator app"), earlier)

        self.shell.stub(
            "nix",
            "#!/usr/bin/env bash\n"
            "set -euo pipefail\n"
            "printf '%s\\n' \"$*\" >> \"$NIX_LOG\"\n"
            "exit \"${FAKE_NIX_STATUS:-0}\"\n",
        )
        log = self.shell.root / "app-nix-args"
        env = {
            "RUNNER_TEMP": str(self.shell.root / "tmp"),
            "NIX_LOG": str(log),
            "FAKE_NIX_STATUS": "1",
        }
        script = step_run(self.text, "Run the Home Base evaluator app")
        failed, _ = self.shell.run(script, env)
        self.assertNotEqual(failed.returncode, 0)
        self.assertIn("nixtest-eval-tailscale-serve", log.read_text())
        self.assertIn("--output", log.read_text())
        passed, _ = self.shell.run(script, dict(env, FAKE_NIX_STATUS="0"))
        self.assertEqual(passed.returncode, 0, passed.stderr)

    def test_platform_guard_executes_with_impure_current_system(self):
        script = step_run(self.text, "Verify the mapped platform")
        self.assertIn("--impure", script)
        self.shell.stub("nix", (
            "#!/usr/bin/env bash\n"
            "set -euo pipefail\n"
            "printf '%s\\n' \"$*\" > \"$NIX_ARGS_LOG\"\n"
            "if [[ \" $* \" != *\" --impure \"* ]]; then\n"
            "  echo \"error: attribute 'currentSystem' missing\" >&2\n"
            "  exit 1\n"
            "fi\n"
            "printf '%s\\n' \"$FAKE_NIX_SYSTEM\"\n"
        ))
        log = self.shell.root / "nix-args"
        env = {
            "AREA": "fly",
            "SYSTEM": "aarch64-linux",
            "FAKE_NIX_SYSTEM": "aarch64-linux",
            "NIX_ARGS_LOG": str(log),
        }
        result, _ = self.shell.run(script, env)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("--impure", log.read_text())
        mismatch, _ = self.shell.run(script, dict(env, FAKE_NIX_SYSTEM="aarch64-darwin"))
        self.assertNotEqual(mismatch.returncode, 0)
        self.assertIn("requires aarch64-linux", mismatch.stdout + mismatch.stderr)

    def test_required_result_is_the_branch_protection_check(self):
        result = self.text.split("\n  result:\n", 1)[1]
        self.assertIn("branch-protection required check", result)
        self.assertIn("name: Required result", result)

    def test_lockfile_hashes_job_checks_the_merge_ref_read_only_on_apple_silicon(self):
        job = self.text.split("\n  lockfile-hashes:\n", 1)[1].split("\n  result:\n", 1)[0]
        self.assertIn("needs: dispatch", job)
        self.assertIn("if: needs.dispatch.outputs.lockfile-hashes != '[]'", job)
        self.assertIn("runs-on: macos-latest", job)
        self.assertIn("contents: read", job)
        self.assertIn("ref: ${{ github.sha }}", job)
        self.assertIn("persist-credentials: false", job)
        self.assertIn("python3 scripts/ci-plan.py verify-lockfile-hashes", job)
        self.assertIn('--run-id "${GITHUB_RUN_ID}-${GITHUB_RUN_ATTEMPT}"', job)

    def test_lockfile_hash_verifier_forces_the_fetcher_to_run(self):
        script = PLAN_SCRIPT.read_text()
        self.assertIn('"build", "--no-link", "-L", "--no-update-lock-file"', script)
        self.assertIn("dependency.overrideAttrs", script)
        self.assertIn("old.name +", script)

    def test_auto_merge_is_separate_and_never_checks_out_pull_request_code(self):
        self.assertNotIn("pull_request_target", self.text)
        workflow = AUTO_MERGE.read_text()
        self.assertIn("pull_request_target:", workflow)
        self.assertNotIn("actions/checkout", workflow)

    def aggregate(self, needs):
        result, _ = self.shell.run(
            step_run(self.text, "Evaluate required results"),
            {"NEEDS": json.dumps(needs)},
        )
        return result

    @staticmethod
    def planned(mode="full"):
        nix = str(mode != "off").lower()
        return {
            "commit-count": "true",
            "size": "true",
            "codeql": "true",
            "prek": "true",
            "gitleaks": "true",
            "flake-check": nix,
            "lima-config": nix,
            "area": nix,
            "nix-mode": mode,
            "lockfile-hashes": "[]",
            "lockfile-hashes-triggers": "{}",
        }

    @staticmethod
    def all_success():
        return dict.fromkeys(
            ("commit-count", "size", "analyze", "prek", "gitleaks", "flake-check",
             "flake-check-linux", "lima-config", "scope-matrix", "area-checks",
             "fly-shell", "lockfile-hashes"), "success")

    def scope(self, root_mode="full", area=True, lima=True, fly=True,
              root_selectors=("nixvim-config",), linux_selectors=(),
              root_companions=(), linux_companions=()):
        include = [{"area": "nixvim", "system": "aarch64-darwin"}] if area else []
        return {
            "matrix": json.dumps({"include": include}),
            "area-checks": str(area).lower(),
            "root-mode": root_mode,
            "root-selectors": json.dumps(list(root_selectors)),
            "root-selectors-linux": json.dumps(list(linux_selectors)),
            "darwin-companions": json.dumps(list(root_companions)),
            "linux-companions": json.dumps(list(linux_companions)),
            "root-darwin": str(bool(root_selectors)).lower(),
            "root-linux": str(bool(linux_selectors)).lower(),
            "lima-config": str(lima).lower(),
            "fly-shell": str(fly).lower(),
        }

    def needs(self, results, planned=None, scope=None):
        plan = planned or self.planned()
        needs = {"dispatch": {"result": "success", "outputs": plan}}
        for job in ("commit-count", "size", "analyze", "prek", "gitleaks",
                    "flake-check", "flake-check-linux", "lima-config",
                    "scope-matrix", "area-checks", "fly-shell", "lockfile-hashes"):
            needs[job] = {"result": results.get(job, "skipped"), "outputs": {}}
        if plan.get("nix-mode") in ("scoped", "full"):
            needs["scope-matrix"]["outputs"] = scope or self.scope()
        return needs

    def test_shard_failure_propagates_to_the_required_result(self):
        results = {job: "success" for job in (
            "commit-count", "size", "analyze", "prek", "gitleaks", "flake-check",
            "flake-check-linux", "lima-config", "scope-matrix", "area-checks",
            "fly-shell", "lockfile-hashes")}
        self.assertEqual(self.aggregate(self.needs(results)).returncode, 0)
        for job in ("scope-matrix", "area-checks", "fly-shell", "flake-check",
                    "flake-check-linux"):
            result = self.aggregate(self.needs(dict(results, **{job: "failure"})))
            self.assertNotEqual(result.returncode, 0, job)
            self.assertIn(job, result.stdout + result.stderr)

    def test_unavailable_shard_cannot_be_skipped_green(self):
        results = {job: "success" for job in (
            "commit-count", "size", "analyze", "prek", "gitleaks", "flake-check",
            "flake-check-linux", "lima-config", "scope-matrix", "area-checks",
            "fly-shell", "lockfile-hashes")}
        for missing in ("scope-matrix", "area-checks", "fly-shell", "flake-check",
                        "lima-config"):
            result = self.aggregate(self.needs(dict(results, **{missing: "skipped"})))
            self.assertNotEqual(result.returncode, 0, missing)
            self.assertIn(missing, result.stdout + result.stderr)

    def test_missing_or_invalid_planner_output_fails_the_required_result(self):
        results = {job: "success" for job in (
            "commit-count", "size", "analyze", "prek", "gitleaks", "flake-check",
            "flake-check-linux", "lima-config", "scope-matrix", "area-checks",
            "fly-shell", "lockfile-hashes")}
        for key in ("matrix", "area-checks", "root-mode", "root-selectors",
                    "root-selectors-linux", "darwin-companions",
                    "linux-companions", "root-darwin", "root-linux",
                    "lima-config", "fly-shell"):
            scope = self.scope()
            del scope[key]
            result = self.aggregate(self.needs(results, scope=scope))
            self.assertNotEqual(result.returncode, 0, key)
            self.assertIn(key, result.stdout + result.stderr)
        broken = self.scope()
        broken["matrix"] = "{not json"
        self.assertNotEqual(
            self.aggregate(self.needs(results, scope=broken)).returncode, 0)

    def test_planned_lockfile_hash_job_must_succeed(self):
        results = {job: "success" for job in (
            "commit-count", "size", "analyze", "prek", "gitleaks", "flake-check",
            "flake-check-linux", "lima-config", "scope-matrix", "area-checks",
            "fly-shell", "lockfile-hashes")}
        plan = self.planned()
        plan["lockfile-hashes"] = '["pi-lens"]'
        plan["lockfile-hashes-triggers"] = (
            '{"pi-lens":["flakes/pi/pkgs/pi-lens/package-lock.json"]}')
        self.assertEqual(
            self.aggregate(self.needs(results, planned=plan)).returncode, 0)
        for bad in ("failure", "cancelled", "skipped"):
            result = self.aggregate(self.needs(
                dict(results, **{"lockfile-hashes": bad}), planned=plan))
            self.assertNotEqual(result.returncode, 0, bad)
            self.assertIn("lockfile-hashes", result.stdout + result.stderr)

        mode_off = self.planned("off")
        mode_off["lockfile-hashes"] = '["gh-stack-mcp"]'
        mode_off["lockfile-hashes-triggers"] = (
            '{"gh-stack-mcp":["flakes/mcp/pkgs/gh-stack-mcp/go.mod"]}')
        off_skipped = dict(results, **{
            "flake-check": "skipped", "flake-check-linux": "skipped",
            "lima-config": "skipped", "scope-matrix": "skipped",
            "area-checks": "skipped", "fly-shell": "skipped",
        })
        self.assertNotEqual(
            self.aggregate(self.needs(dict(off_skipped, **{
                "lockfile-hashes": "skipped"}), planned=mode_off)).returncode, 0)
        self.assertEqual(
            self.aggregate(self.needs(off_skipped, planned=mode_off)).returncode, 0)

    def test_missing_or_invalid_lockfile_hash_plan_fails_the_required_result(self):
        results = {job: "success" for job in (
            "commit-count", "size", "analyze", "prek", "gitleaks", "flake-check",
            "flake-check-linux", "lima-config", "scope-matrix", "area-checks",
            "fly-shell", "lockfile-hashes")}
        cases = {
            "missing list": (None, None),
            "broken list": ("{not json", "{}"),
            "wrong type": ('"pi-lens"', "{}"),
            "duplicate id": ('["pi-lens","pi-lens"]',
                             '{"pi-lens":["flakes/pi/pkgs/pi-lens/package-lock.json"]}'),
            "missing triggers": ('["pi-lens"]', None),
            "broken triggers": ('["pi-lens"]', "{not json"),
            "trigger mismatch": ('["pi-lens"]', '{"gh-stack-mcp":[]}'),
            "bad trigger paths": ('["pi-lens"]', '{"pi-lens":"not-a-list"}'),
        }
        for label, (packages, triggers) in cases.items():
            plan = self.planned()
            if packages is None:
                del plan["lockfile-hashes"]
            else:
                plan["lockfile-hashes"] = packages
            if triggers is None:
                plan.pop("lockfile-hashes-triggers", None)
            else:
                plan["lockfile-hashes-triggers"] = triggers
            with self.subTest(label=label):
                result = self.aggregate(self.needs(results, planned=plan))
                self.assertNotEqual(result.returncode, 0, label)
                self.assertIn("lockfile-hashes", result.stdout + result.stderr)

    def test_unplanned_lockfile_hash_job_may_skip_but_not_fail(self):
        results = {job: "success" for job in (
            "commit-count", "size", "analyze", "prek", "gitleaks", "flake-check",
            "flake-check-linux", "lima-config", "scope-matrix", "area-checks",
            "fly-shell", "lockfile-hashes")}
        self.assertEqual(self.aggregate(self.needs(results)).returncode, 0)
        self.assertNotEqual(
            self.aggregate(self.needs(dict(results, **{
                "lockfile-hashes": "failure"}))).returncode, 0)

    def test_linux_only_root_selector_requires_the_linux_job(self):
        results = {job: "success" for job in (
            "commit-count", "size", "analyze", "prek", "gitleaks", "flake-check",
            "flake-check-linux", "lima-config", "scope-matrix", "area-checks",
            "fly-shell", "lockfile-hashes")}
        results["flake-check"] = "skipped"
        scope = self.scope(root_mode="scoped", area=False, lima=False, fly=False,
                           root_selectors=(), linux_selectors=("dependency-cooldown",))
        self.assertEqual(self.aggregate(self.needs(results, scope=scope)).returncode, 0)
        results["flake-check-linux"] = "skipped"
        self.assertNotEqual(
            self.aggregate(self.needs(results, scope=scope)).returncode, 0)

    def test_unplanned_jobs_may_skip_and_unplanned_failures_still_fail(self):
        skipped = {job: "skipped" for job in (
            "flake-check", "flake-check-linux", "lima-config", "scope-matrix",
            "area-checks", "fly-shell")}
        skipped.update({job: "success" for job in (
            "commit-count", "size", "analyze", "prek", "gitleaks")})
        result = self.aggregate(self.needs(skipped, planned=self.planned("off")))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        scoped_none = self.needs(
            dict(skipped, **{"scope-matrix": "success"}), planned=self.planned("scoped"),
            scope=self.scope(root_mode="none", area=False, lima=False, fly=False,
                             root_selectors=()))
        self.assertEqual(self.aggregate(scoped_none).returncode, 0)
        failed = dict(skipped, **{"gitleaks": "failure"})
        self.assertNotEqual(
            self.aggregate(self.needs(failed, planned=self.planned("off"))).returncode, 0)

    def test_planned_root_companions_require_their_owning_job(self):
        results = self.all_success()
        scope = self.scope(
            root_mode="scoped", area=False, lima=False, fly=False,
            root_selectors=("nixtest-root-litellm-catalog",),
            root_companions=("nixtest-eval-root-litellm-catalog",))
        self.assertEqual(self.aggregate(self.needs(results, scope=scope)).returncode, 0)
        self.assertNotEqual(
            self.aggregate(self.needs(dict(results, **{"flake-check": "failure"}),
                                      scope=scope)).returncode, 0)

    def test_companions_without_a_planned_selector_fail_the_required_result(self):
        results = self.all_success()
        for scope in (
            self.scope(root_mode="none", area=False, lima=False, fly=False,
                       root_selectors=(),
                       root_companions=("nixtest-eval-root-litellm-catalog",)),
            self.scope(root_selectors=("nixvim-config",),
                       linux_companions=("nixtest-eval-root-litellm-service",)),
        ):
            result = self.aggregate(self.needs(results, scope=scope))
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("companion", result.stdout + result.stderr)

    def test_malformed_companion_output_fails_the_required_result(self):
        results = self.all_success()
        base = self.scope(
            root_mode="scoped", area=False, lima=False, fly=False,
            root_selectors=("nixtest-root-litellm-catalog",),
            root_companions=("nixtest-eval-root-litellm-catalog",))
        for broken in (
            dict(base, **{"darwin-companions": "{not json"}),
            dict(base, **{"darwin-companions": json.dumps({"name": "x"})}),
            dict(base, **{"darwin-companions": json.dumps([""])}),
            dict(base, **{"darwin-companions": json.dumps([
                "nixtest-eval-root-litellm-catalog",
                "nixtest-eval-root-litellm-catalog"])}),
        ):
            self.assertNotEqual(
                self.aggregate(self.needs(results, scope=broken)).returncode, 0)

    def test_root_jobs_run_the_companions_of_their_planned_selectors(self):
        self.assertIn(
            "darwin-companions: ${{ steps.matrix.outputs.darwin-companions }}",
            self.text)
        self.assertIn(
            "linux-companions: ${{ steps.matrix.outputs.linux-companions }}",
            self.text)
        for job, step, output, system in (
            ("flake-check", "Run root evaluator companions",
             "darwin-companions", "aarch64-darwin"),
            ("flake-check-linux", "Run Linux root evaluator companions",
             "linux-companions", "aarch64-linux"),
        ):
            if job == "flake-check":
                block = self.text.split("\n  flake-check:\n", 1)[1]
                block = block.split("\n  flake-check-linux:\n", 1)[0]
            else:
                block = self.text.split("\n  flake-check-linux:\n", 1)[1]
                block = block.split("\n  lima-config:\n", 1)[0]
            self.assertIn(step, block)
            self.assertIn(
                f"${{{{ needs.scope-matrix.outputs.{output} }}}}", block)
            self.assertIn(f'run ".#apps.{system}.${{companion}}"', block)
            self.assertNotIn("continue-on-error", block)
            self.assertNotIn("|| true", block)
            self.assertLess(block.index("Run flake checks"), block.index(step))

    def test_root_companion_step_runs_each_name_and_fails_nonzero(self):
        self.shell.stub(
            "nix",
            "#!/usr/bin/env bash\n"
            "set -euo pipefail\n"
            "printf '%s\\n' \"$*\" >> \"$NIX_LOG\"\n"
            "exit \"${FAKE_NIX_STATUS:-0}\"\n",
        )
        temp = self.shell.root / "tmp"
        temp.mkdir()
        log = self.shell.root / "companion-nix-args"
        env = {
            "RUNNER_TEMP": str(temp),
            "NIX_LOG": str(log),
            "ROOT_COMPANIONS": json.dumps([
                "nixtest-eval-root-registration",
                "nixtest-eval-root-git-mcp-signing",
            ]),
            "FAKE_NIX_STATUS": "1",
        }
        script = step_run(self.text, "Run root evaluator companions")
        failed, _ = self.shell.run(script, env)
        self.assertNotEqual(failed.returncode, 0)
        failed_calls = log.read_text()
        self.assertIn("nixtest-eval-root-registration", failed_calls)
        self.assertIn("--output", failed_calls)
        log.unlink()
        passed, _ = self.shell.run(script, dict(env, FAKE_NIX_STATUS="0"))
        self.assertEqual(passed.returncode, 0, passed.stderr)
        calls = log.read_text()
        self.assertIn(".#apps.aarch64-darwin.nixtest-eval-root-git-mcp-signing", calls)
        self.assertEqual(
            calls.count(".#apps.aarch64-darwin.nixtest-eval-root-registration"), 1)
        log.unlink()
        empty, _ = self.shell.run(script, dict(env, ROOT_COMPANIONS="[]"))
        self.assertEqual(empty.returncode, 0, empty.stderr)
        self.assertFalse(log.exists())
        malformed, _ = self.shell.run(script, dict(env, ROOT_COMPANIONS="{not json"))
        self.assertNotEqual(malformed.returncode, 0)

    def test_root_jobs_fail_by_name_when_a_declared_companion_app_is_missing(self):
        inventory = load(ROOT_CHECKS)
        live_checks = sorted(inventory["selectors"])
        live_apps = sorted({companion for entry in inventory["selectors"].values()
                            for companion in entry.get("companions", [])})
        checks_path = self.shell.root / "live-checks.json"
        apps_path = self.shell.root / "live-apps.json"
        checks_path.write_text(json.dumps(live_checks))
        apps_path.write_text(json.dumps([
            name for name in live_apps
            if name != "nixtest-eval-root-litellm-catalog"]))
        self.shell.stub(
            "nix",
            "#!/usr/bin/env bash\n"
            "set -euo pipefail\n"
            "case \"$*\" in\n"
            "  *'.\u0023checks.'*) cat \"$FAKE_LIVE_CHECKS\" ;;\n"
            "  *'.\u0023apps.'*) cat \"$FAKE_LIVE_APPS\" ;;\n"
            "  *) echo '[]' ;;\n"
            "esac\n",
        )
        env = {
            "RUNNER_TEMP": str(self.shell.root / "tmp"),
            "FAKE_LIVE_CHECKS": str(checks_path),
            "FAKE_LIVE_APPS": str(apps_path),
        }
        (self.shell.root / "tmp").mkdir()
        script = step_run(self.text, "Check root check inventory")
        result, _ = self.shell.run(script, env)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("nixtest-eval-root-litellm-catalog", result.stderr)
        self.assertIn("nixtest-root-litellm-catalog", result.stderr)
        apps_path.write_text(json.dumps(live_apps))
        complete, _ = self.shell.run(script, env)
        self.assertEqual(complete.returncode, 0, complete.stderr)

    def test_fly_shell_lane_runs_the_runtime_gates(self):
        # A contract or fixture change must select the lane for the loopback and
        # credential gates. The migrated Nix contract is a Darwin root selector,
        # so the planner routes it to the root job; the lane must not build it,
        # because the root check forces the pinned `nixtest` flake input and
        # nix on aarch64-linux crashes while unpacking that gitlab source.
        lane = load(ROOT_CHECKS)["lanes"]["fly-shell"]["triggers"]
        for path in ("flakes/fly/**", "tests/fly-app/**",
                     "checks/integration/root-fly-source.nix",
                     "tests/nixtest-migration/root/fly-source.nix"):
            self.assertIn(path, lane)
        self.assertEqual(
            load(ROOT_CHECKS)["selectors"]["nixtest-root-fly-source"]["system"],
            "aarch64-darwin")
        shell = self.text.split("\n  fly-shell:\n", 1)[1]
        shell = shell.split("\n  lockfile-hashes:\n", 1)[0]
        self.assertNotIn(
            "nix build --no-link '.#checks.aarch64-linux.nixtest-root-fly-source'",
            shell)
        for retained in (
            "node --test tests/fly-app/deploy.test.js",
            "python3 tests/fly-app/publish.test.py",
            "python3 tests/fly-app/reconcile.test.py",
            "python3 tests/fly-app/deploy-credentials.test.py",
        ):
            self.assertIn(retained, shell)

    def test_fabro_area_row_runs_its_evaluator_app(self):
        app = workflow_step_block(self.text, "Run the fabro evaluator app")
        self.assertIn("if: matrix.area == 'fabro'", app)
        self.assertNotIn("continue-on-error", app)
        self.assertNotIn("|| true", app)
        self.assertIn(
            "nix run 'path:.?dir=flakes/fabro#nixtest-eval-fabro-service'", app)
        self.assertIn("--output \"$RUNNER_TEMP/nixtest-eval-fabro-service.json\"", app)
        self.shell.stub(
            "nix",
            "#!/usr/bin/env bash\n"
            "set -euo pipefail\n"
            "printf '%s\\n' \"$*\" >> \"$NIX_LOG\"\n"
            "exit \"${FAKE_NIX_STATUS:-0}\"\n",
        )
        temp = self.shell.root / "tmp"
        temp.mkdir()
        log = self.shell.root / "fabro-app-nix-args"
        env = {"RUNNER_TEMP": str(temp), "NIX_LOG": str(log),
               "FAKE_NIX_STATUS": "1"}
        script = step_run(self.text, "Run the fabro evaluator app")
        failed, _ = self.shell.run(script, env)
        self.assertNotEqual(failed.returncode, 0)
        self.assertIn("nixtest-eval-fabro-service", log.read_text())
        passed, _ = self.shell.run(script, dict(env, FAKE_NIX_STATUS="0"))
        self.assertEqual(passed.returncode, 0, passed.stderr)


    def inventory_step(self, live_checks, live_apps):
        checks_path = self.shell.root / "live-checks.json"
        apps_path = self.shell.root / "live-apps.json"
        checks_path.write_text(json.dumps(live_checks))
        apps_path.write_text(json.dumps(live_apps))
        self.shell.stub(
            "nix",
            "#!/usr/bin/env bash\n"
            "set -euo pipefail\n"
            "case \"$*\" in\n"
            "  *'.\u0023checks.'*) cat \"$FAKE_LIVE_CHECKS\" ;;\n"
            "  *'.\u0023apps.'*) cat \"$FAKE_LIVE_APPS\" ;;\n"
            "  *) echo '[]' ;;\n"
            "esac\n",
        )
        temp = self.shell.root / "tmp"
        temp.mkdir(exist_ok=True)
        return step_run(self.text, "Check root check inventory"), {
            "RUNNER_TEMP": str(temp),
            "FAKE_LIVE_CHECKS": str(checks_path),
            "FAKE_LIVE_APPS": str(apps_path),
        }

    def test_missing_planned_check_fails_the_inventory_step_and_required_result(self):
        inventory = load(ROOT_CHECKS)
        live_checks = sorted(inventory["selectors"])
        live_checks.remove("nixtest-root-litellm-catalog")
        live_apps = sorted({companion for entry in inventory["selectors"].values()
                            for companion in entry.get("companions", [])})
        script, env = self.inventory_step(live_checks, live_apps)
        result, _ = self.shell.run(script, env)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("nixtest-root-litellm-catalog",
                      result.stdout + result.stderr)
        self.assertIn("inventory", result.stdout + result.stderr)

        results = self.all_success()
        scope = self.scope(
            root_mode="scoped", area=False, lima=False, fly=False,
            root_selectors=("nixtest-root-litellm-catalog",),
            root_companions=("nixtest-eval-root-litellm-catalog",))
        self.assertEqual(self.aggregate(self.needs(results, scope=scope)).returncode, 0)
        failed = self.aggregate(self.needs(
            dict(results, **{"flake-check": "failure"}), scope=scope))
        self.assertNotEqual(failed.returncode, 0)
        self.assertIn("flake-check", failed.stdout + failed.stderr)

    def test_failing_migrated_check_build_fails_the_required_result(self):
        self.shell.stub(
            "nix",
            "#!/usr/bin/env bash\n"
            "set -euo pipefail\n"
            "printf '%s\\n' \"$*\" >> \"$NIX_LOG\"\n"
            "exit \"${FAKE_NIX_STATUS:-0}\"\n",
        )
        log = self.shell.root / "check-nix-args"
        env = {
            "ROOT_SELECTORS": json.dumps(["nixtest-root-litellm-service"]),
            "NIX_LOG": str(log),
            "FAKE_NIX_STATUS": "1",
        }
        script = step_run(self.text, "Run flake checks")
        failed, _ = self.shell.run(script, env)
        self.assertNotEqual(failed.returncode, 0)
        self.assertIn("nixtest-root-litellm-service", log.read_text())
        passed, _ = self.shell.run(script, dict(env, FAKE_NIX_STATUS="0"))
        self.assertEqual(passed.returncode, 0, passed.stderr)

        results = self.all_success()
        scope = self.scope(root_mode="scoped", area=False, lima=False, fly=False,
                           root_selectors=("nixtest-root-litellm-service",))
        failed = self.aggregate(self.needs(
            dict(results, **{"flake-check": "failure"}), scope=scope))
        self.assertNotEqual(failed.returncode, 0)
        self.assertIn("flake-check", failed.stdout + failed.stderr)

    def test_failing_companion_fails_the_required_result_through_its_job(self):
        self.shell.stub(
            "nix",
            "#!/usr/bin/env bash\n"
            "set -euo pipefail\n"
            "printf '%s\\n' \"$*\" >> \"$NIX_LOG\"\n"
            "exit \"${FAKE_NIX_STATUS:-0}\"\n",
        )
        temp = self.shell.root / "tmp"
        temp.mkdir(exist_ok=True)
        log = self.shell.root / "failing-companion-nix-args"
        env = {
            "RUNNER_TEMP": str(temp),
            "NIX_LOG": str(log),
            "ROOT_COMPANIONS": json.dumps(["nixtest-eval-root-litellm-service"]),
            "FAKE_NIX_STATUS": "1",
        }
        script = step_run(self.text, "Run root evaluator companions")
        failed, _ = self.shell.run(script, env)
        self.assertNotEqual(failed.returncode, 0)
        self.assertIn("nixtest-eval-root-litellm-service", log.read_text())

        # The companion rides inside the required root job, so its failure is a
        # planned job failure at the shared required result.
        results = self.all_success()
        scope = self.scope(
            root_mode="scoped", area=False, lima=False, fly=False,
            root_selectors=("nixtest-root-litellm-service",),
            root_companions=("nixtest-eval-root-litellm-service",))
        self.assertEqual(self.aggregate(self.needs(results, scope=scope)).returncode, 0)
        result = self.aggregate(self.needs(
            dict(results, **{"flake-check": "failure"}), scope=scope))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("flake-check", result.stdout + result.stderr)


def full_matrix_report(workdir, root=REPO, allow_fail=False, policy=None):
    checks, dag = workflow_area_inventory(CI.read_text())
    checks_path = pathlib.Path(workdir) / "checks.json"
    dag_path = pathlib.Path(workdir) / "dag.json"
    report_path = pathlib.Path(workdir) / "matrix.json"
    checks_path.write_text(json.dumps(checks))
    dag_path.write_text(json.dumps(dag))
    command = [sys.executable, str(SCRIPT), "matrix", "--root", str(root),
               "--checks", str(checks_path), "--dag", str(dag_path),
               "--json", "--output", str(report_path)]
    if policy is None:
        candidate = pathlib.Path(root) / ".github" / "ci-area-policy.json"
        policy = candidate if candidate.is_file() else None
    if policy is not None:
        command.extend(["--policy", str(policy)])
    result = subprocess.run(command, capture_output=True, text=True)
    if result.returncode != 0 and not allow_fail:
        raise AssertionError(result.stderr)
    return load(report_path), dag_path


class PlanTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.dir = pathlib.Path(self.temp.name)
        self.report, self.dag = full_matrix_report(self.dir)

    def plan(self, paths, mode="scoped", report=None):
        plan_path = self.dir / "dispatch-plan.json"
        report_path = self.dir / "plan-matrix.json"
        plan_path.write_text(json.dumps({
            "schemaVersion": 1, "mode": mode, "reason": "fixture",
            "paths": paths,
        }))
        report_path.write_text(json.dumps(report or self.report))
        command = [sys.executable, str(PLAN_SCRIPT), "plan",
                   "--root-checks", str(ROOT_CHECKS), "--plan", str(plan_path),
                   "--matrix", str(report_path), "--dag", str(self.dag)]
        result = subprocess.run(command, capture_output=True, text=True)
        return result, json.loads(result.stdout) if result.stdout.strip() else {}

    def plan_with_outputs(self, paths, mode="scoped", inventory=None):
        """Plan with ``--github-output`` and return ``(result, plan, outputs)``."""
        plan_path = self.dir / "dispatch-plan.json"
        report_path = self.dir / "plan-matrix.json"
        output_path = self.dir / "github-output"
        plan_path.write_text(json.dumps({
            "schemaVersion": 1, "mode": mode, "reason": "fixture",
            "paths": paths,
        }))
        report_path.write_text(json.dumps(self.report))
        if output_path.exists():
            output_path.unlink()
        result = subprocess.run(
            [sys.executable, str(PLAN_SCRIPT), "plan",
             "--root-checks", str(inventory or ROOT_CHECKS), "--plan", str(plan_path),
             "--matrix", str(report_path), "--dag", str(self.dag),
             "--github-output", str(output_path)],
            capture_output=True, text=True, check=False)
        outputs = {}
        if output_path.is_file():
            for line in output_path.read_text().splitlines():
                key, _, value = line.partition("=")
                outputs[key] = value
        plan = json.loads(result.stdout) if result.stdout.strip() else {}
        return result, plan, outputs

    def test_full_plan_publishes_each_declared_companion_once(self):
        result, plan, outputs = self.plan_with_outputs([], mode="full")
        self.assertEqual(result.returncode, 0, result.stderr)
        expected = [
            "nixtest-eval-root-registration",
            "nixtest-eval-root-git-mcp-signing",
            "nixtest-eval-root-litellm-catalog",
        ]
        self.assertEqual(plan["rootCompanions"], expected)
        self.assertEqual(plan["rootCompanionsLinux"], [])
        self.assertEqual(json.loads(outputs["darwin-companions"]), expected)
        self.assertEqual(json.loads(outputs["linux-companions"]), [])

    def test_linux_selector_companion_routes_to_the_linux_job_only(self):
        inventory = json.loads(ROOT_CHECKS.read_text())
        linux_selector = next(
            name for name, entry in inventory["selectors"].items()
            if entry.get("lane") == "root"
            and entry.get("system") == "aarch64-linux")
        inventory["selectors"][linux_selector]["companions"] = [
            "nixtest-eval-fixture-linux"]
        path = self.dir / "linux-companion-catalog.json"
        path.write_text(json.dumps(inventory))
        result, plan, outputs = self.plan_with_outputs(
            [], mode="full", inventory=path)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(linux_selector, plan["rootSelectorsLinux"])
        self.assertEqual(json.loads(outputs["linux-companions"]),
                         ["nixtest-eval-fixture-linux"])
        self.assertNotIn("nixtest-eval-fixture-linux", plan["rootCompanions"])
        self.assertIn("nixtest-eval-root-registration", plan["rootCompanions"])

    def test_scoped_plan_selects_only_the_changed_selectors_companions(self):
        result, plan, outputs = self.plan_with_outputs(
            ["checks/integration/root-litellm-catalog.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(plan["rootSelectors"], ["nixtest-root-litellm-catalog"])
        self.assertEqual(plan["rootCompanions"],
                         ["nixtest-eval-root-litellm-catalog"])
        self.assertEqual(json.loads(outputs["darwin-companions"]),
                         ["nixtest-eval-root-litellm-catalog"])
        result, unrelated = self.plan(["flakes/nixvim/plugins/example.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(unrelated["rootCompanions"], [])
        self.assertEqual(unrelated["rootCompanionsLinux"], [])

    def test_full_and_scoped_plans_agree_on_companions_for_one_input(self):
        path = "tests/nixtest-migration/root/litellm-service.nix"
        result, scoped = self.plan([path])
        self.assertEqual(result.returncode, 0, result.stderr)
        # The shared `tests/nixtest-migration/root/**` trigger selects the
        # conformance selector, whose evaluator companion joins the list.
        self.assertEqual(scoped["rootCompanions"], [
            "nixtest-eval-root-registration",
        ])
        result, full = self.plan([path], mode="full")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(full["rootCompanions"],
                         CI_PLAN.root_companions(
                             load(ROOT_CHECKS), full["rootSelectors"]))
        for companion in scoped["rootCompanions"]:
            self.assertIn(companion, full["rootCompanions"])

    def test_nixvim_only_keeps_one_area_row_four_root_checks_and_no_lanes(self):
        result, plan = self.plan(["flakes/nixvim/plugins/example.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(plan["rowCount"], 1)
        self.assertEqual({row["area"] for row in plan["matrix"]["include"]}, {"nixvim"})
        self.assertEqual(plan["rootSelectors"], [
            "nixvim-config", "nixvim-integration", "nixvim-smoke",
            "nixvim-textobjects-keymaps",
        ])
        self.assertFalse(plan["limaConfig"])
        self.assertFalse(plan["flyShell"])

    def test_agents_sdd_and_packages_select_their_dependents(self):
        # The agents area feeds OpenCode and Pi, so selecting it selects both
        # reverse-DAG consumers.
        result, plan = self.plan(["flakes/agents/instructions/pi.md"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(plan["areas"]["selected"], ["agents", "opencode", "pi"])
        self.assertEqual(
            {(row["area"], row["system"]) for row in plan["matrix"]["include"]},
            {
                ("agents", "aarch64-linux"),
                ("opencode", "aarch64-darwin"),
                ("opencode", "aarch64-linux"),
                ("pi", "aarch64-linux"),
            },
        )
        self.assertEqual(plan["rowCount"], 4)

        # SDD no longer feeds another area; its own Linux row is the whole plan.
        result, plan = self.plan(["flakes/sdd/scripts/kiro-spec/src/main.rs"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(plan["areas"]["selected"], ["sdd"])
        self.assertEqual(plan["rowCount"], 1)

        result, plan = self.plan(["flakes/packages/pkgs/example.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        selected = set(plan["areas"]["selected"])
        self.assertEqual(len(selected), 13)
        self.assertNotIn("fly", selected)
        self.assertNotIn("macos-desktop", selected)
        self.assertEqual(plan["rowCount"], 17)

    def test_dependency_cooldown_plans_only_the_linux_root_job(self):
        result, plan = self.plan(["tests/dependency-cooldown/cooldown.test.py"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(plan["rootMode"], "scoped")
        self.assertEqual(plan["rootSelectors"], [])
        self.assertIn("dependency-cooldown", plan["rootSelectorsLinux"])
        self.assertFalse(plan["rootDarwin"])
        self.assertTrue(plan["rootLinux"])

    def test_area_local_lock_edit_selects_the_area_closure(self):
        result, plan = self.plan(["flakes/nixvim/flake.lock"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual({row["area"] for row in plan["matrix"]["include"]}, {"nixvim"})
        self.assertEqual(plan["rowCount"], 1)
        self.assertIn("dependency-cooldown", plan["rootSelectorsLinux"])

    def test_sdd_omits_the_darwin_area_row_and_keeps_root_checks(self):
        result, plan = self.plan(["flakes/sdd/scripts/kiro-spec/src/main.rs"])
        self.assertEqual(result.returncode, 0, result.stderr)
        rows = {(row["area"], row["system"]) for row in plan["matrix"]["include"]}
        self.assertIn(("sdd", "aarch64-linux"), rows)
        self.assertNotIn(("sdd", "aarch64-darwin"), rows)
        self.assertEqual(plan["rowCount"], 1)
        for name in ("kiro-spec", "kiro-spec-corpus", "kiro-spec-wiring"):
            self.assertIn(name, plan["rootSelectors"])
        self.assertTrue(any(entry.get("area") == "sdd"
                            and entry.get("system") == "aarch64-darwin"
                            for entry in plan["omissions"]))

        result, full = self.plan([], mode="full")
        self.assertEqual(result.returncode, 0, result.stderr)
        rows = {(row["area"], row["system"]) for row in full["matrix"]["include"]}
        self.assertNotIn(("sdd", "aarch64-darwin"), rows)
        self.assertNotIn(("fabro", "aarch64-darwin"), rows)
        self.assertEqual(full["rowCount"], 24)

    def test_fabro_omits_the_darwin_area_row(self):
        result, plan = self.plan(["flakes/fabro/checks/default.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        rows = {(row["area"], row["system"]) for row in plan["matrix"]["include"]}
        self.assertIn(("fabro", "aarch64-linux"), rows)
        self.assertNotIn(("fabro", "aarch64-darwin"), rows)
        self.assertTrue(any(entry.get("area") == "fabro"
                            and entry.get("system") == "aarch64-darwin"
                            for entry in plan["omissions"]))

    def test_fabro_vm_omits_the_darwin_area_row(self):
        result, plan = self.plan(["flakes/fabro-vm/checks/default.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        rows = {(row["area"], row["system"]) for row in plan["matrix"]["include"]}
        self.assertIn(("fabro-vm", "aarch64-linux"), rows)
        self.assertNotIn(("fabro-vm", "aarch64-darwin"), rows)
        self.assertTrue(any(entry.get("area") == "fabro-vm"
                            and entry.get("system") == "aarch64-darwin"
                            for entry in plan["omissions"]))

    def test_litellm_omits_the_darwin_area_row(self):
        result, plan = self.plan(["flakes/litellm/catalog.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        rows = {(row["area"], row["system"]) for row in plan["matrix"]["include"]}
        self.assertIn(("litellm", "aarch64-linux"), rows)
        self.assertNotIn(("litellm", "aarch64-darwin"), rows)
        self.assertTrue(any(entry.get("area") == "litellm"
                            and entry.get("system") == "aarch64-darwin"
                            for entry in plan["omissions"]))

    def test_home_base_omits_the_darwin_area_row(self):
        result, plan = self.plan(["flakes/home-base/checks/shell-render.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        rows = {(row["area"], row["system"]) for row in plan["matrix"]["include"]}
        self.assertIn(("home-base", "aarch64-linux"), rows)
        self.assertNotIn(("home-base", "aarch64-darwin"), rows)
        self.assertTrue(any(entry.get("area") == "home-base"
                            and entry.get("system") == "aarch64-darwin"
                            for entry in plan["omissions"]))

    def test_nixvim_omits_the_darwin_area_row(self):
        result, plan = self.plan(["flakes/nixvim/checks/default.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        rows = {(row["area"], row["system"]) for row in plan["matrix"]["include"]}
        self.assertIn(("nixvim", "aarch64-linux"), rows)
        self.assertNotIn(("nixvim", "aarch64-darwin"), rows)
        self.assertTrue(any(entry.get("area") == "nixvim"
                            and entry.get("system") == "aarch64-darwin"
                            for entry in plan["omissions"]))

    def test_packages_omits_the_darwin_area_row(self):
        result, plan = self.plan(["flakes/packages/pkgs/example.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        rows = {(row["area"], row["system"]) for row in plan["matrix"]["include"]}
        self.assertIn(("packages", "aarch64-linux"), rows)
        self.assertNotIn(("packages", "aarch64-darwin"), rows)
        self.assertTrue(any(entry.get("area") == "packages"
                            and entry.get("system") == "aarch64-darwin"
                            for entry in plan["omissions"]))

    def test_pi_omits_the_darwin_area_row(self):
        result, plan = self.plan(["flakes/pi/checks/default.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        rows = {(row["area"], row["system"]) for row in plan["matrix"]["include"]}
        self.assertIn(("pi", "aarch64-linux"), rows)
        self.assertNotIn(("pi", "aarch64-darwin"), rows)
        self.assertTrue(any(entry.get("area") == "pi"
                            and entry.get("system") == "aarch64-darwin"
                            for entry in plan["omissions"]))

    def test_opencode_splits_portable_checks_from_native(self):
        def row(plan, system):
            return next(row for row in plan["matrix"]["include"]
                        if row["area"] == "opencode" and row["system"] == system)

        result, plan = self.plan(["flakes/opencode/tests/session-compaction/example.test.ts"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("session-compaction-tests", row(plan, "aarch64-linux")["checks"])
        self.assertIn("opencode-turn-timestamps-package", row(plan, "aarch64-linux")["checks"])
        self.assertEqual(row(plan, "aarch64-darwin")["checks"], [
            "nixtest-nono-module",
            "opencode-nono-audit-tests", "opencode-nono-fixture",
            "opencode-nono-validate-check",
        ])
        self.assertTrue(any(entry.get("area") == "opencode"
                            and entry.get("checks") == ["session-compaction-tests"]
                            for entry in plan["omissions"]))

        result, plan = self.plan(["flakes/opencode/overlays/opencode.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("opencode-turn-timestamps-package",
                      row(plan, "aarch64-darwin")["checks"])

        result, plan = self.plan(["flakes/opencode/nono/launchers/example.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        for name in ("opencode-nono-fixture", "opencode-nono-validate-check"):
            self.assertIn(name, row(plan, "aarch64-darwin")["checks"])

    def test_mcp_splits_portable_checks_from_native(self):
        def row(plan, area, system):
            return next(row for row in plan["matrix"]["include"]
                        if row["area"] == area and row["system"] == system)

        result, plan = self.plan(["flakes/mcp/pkgs/storage-mcp/package.json"])
        self.assertEqual(result.returncode, 0, result.stderr)
        rows = {(row["area"], row["system"]) for row in plan["matrix"]["include"]}
        self.assertIn(("mcp", "aarch64-linux"), rows)
        self.assertNotIn(("mcp", "aarch64-darwin"), rows)
        self.assertEqual(row(plan, "mcp", "aarch64-linux")["checks"], [
            "github-mcp-server", "nixtest-module-render", "nixtest-packages",
        ])

        result, plan = self.plan(["flakes/mcp/scripts/git-mcp-secure-enclave-signer/cmd/main.go"])
        self.assertEqual(result.returncode, 0, result.stderr)
        darwin = row(plan, "mcp", "aarch64-darwin")["checks"]
        self.assertIn("git-mcp-fixture", darwin)
        # The ported package-surface and renderer fixtures are retired, not
        # merely filtered, so no row can schedule them.
        for retired in ("mcp-packages", "grep-app-mcp-fixture",
                        "ast-grep-mcp-fixture", "mcp-sops-bridge-fixture"):
            self.assertNotIn(retired, darwin)

    def test_builders_runs_both_nixtest_checks_on_every_system(self):
        def row(plan, area, system):
            return next(row for row in plan["matrix"]["include"]
                        if row["area"] == area and row["system"] == system)

        result, plan = self.plan(["flakes/builders/modules/linux-builder.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        rows = {(row["area"], row["system"]) for row in plan["matrix"]["include"]}
        self.assertIn(("builders", "aarch64-linux"), rows)
        self.assertIn(("builders", "aarch64-darwin"), rows)
        for system in ("aarch64-linux", "aarch64-darwin"):
            self.assertEqual(row(plan, "builders", system)["checks"],
                             BUILDERS_CHECKS, system)

        result, plan = self.plan(["flakes/builders/modules/lima-vm.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(row(plan, "builders", "aarch64-darwin")["checks"],
                         BUILDERS_CHECKS)
        self.assertTrue(plan["limaConfig"])

    def test_sqlite_backup_splits_cli_from_native_pipeline(self):
        def row(plan, area, system):
            return next(row for row in plan["matrix"]["include"]
                        if row["area"] == area and row["system"] == system)

        result, plan = self.plan(["flakes/sqlite-backup/checks/sqlite-backup-cli.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("sqlite-backup-cli",
                      row(plan, "sqlite-backup", "aarch64-linux")["checks"])
        self.assertEqual(row(plan, "sqlite-backup", "aarch64-darwin")["checks"],
                         ["litestream-runtime-pin"])

        result, plan = self.plan(["flakes/sqlite-backup/modules/sqlite-backup.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("sqlite-backup-tests",
                      row(plan, "sqlite-backup", "aarch64-darwin")["checks"])

    def test_macos_desktop_splits_renderers_from_native_artifacts(self):
        def row(plan, area, system):
            return next(row for row in plan["matrix"]["include"]
                        if row["area"] == area and row["system"] == system)

        result, plan = self.plan([
            "flakes/macos-desktop/tests/hammerspoon-keybindings/validation.test.js",
        ])
        self.assertEqual(result.returncode, 0, result.stderr)
        rows = {(row["area"], row["system"]) for row in plan["matrix"]["include"]}
        self.assertIn(("macos-desktop", "aarch64-linux"), rows)
        self.assertNotIn(("macos-desktop", "aarch64-darwin"), rows)
        self.assertEqual(row(plan, "macos-desktop", "aarch64-linux")["checks"], [
            "deskflow-render", "hammerspoon-keybindings",
            "nixtest-hammerspoon-keybindings",
        ])

        result, plan = self.plan(["flakes/macos-desktop/pkgs/hammerspoon/default.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        darwin = row(plan, "macos-desktop", "aarch64-darwin")["checks"]
        self.assertIn("hammerspoon-package", darwin)
        self.assertIn("hammerspoon-annotations", darwin)
        self.assertNotIn("deskflow-render", darwin)

    def test_scoped_native_subset_uses_policy_triggers(self):
        with tempfile.TemporaryDirectory() as workdir:
            policy = pathlib.Path(workdir) / "policy.json"
            policy.write_text(json.dumps({
                "schemaVersion": 1,
                "areas": {
                    "opencode": {
                        "checks": {
                            "aarch64-darwin": {
                                "opencode-nono-audit-tests": {
                                    "run": False,
                                    "triggers": ["flakes/opencode/nono/**"],
                                    "coverage": "native dependency changes and full plans",
                                }
                            }
                        }
                    }
                },
            }))
            report, _ = full_matrix_report(workdir, policy=policy)

        def darwin_row(plan):
            return next(row for row in plan["matrix"]["include"]
                        if row["area"] == "opencode" and row["system"] == "aarch64-darwin")

        result, plan = self.plan(["flakes/opencode/web-fixture.test.ts"], report=report)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("opencode-nono-audit-tests", darwin_row(plan)["checks"])
        self.assertTrue(any(entry.get("checks") == ["opencode-nono-audit-tests"]
                            for entry in plan["omissions"]))

        result, plan = self.plan(["flakes/opencode/nono/example.nix"], report=report)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("opencode-nono-audit-tests", darwin_row(plan)["checks"])

        result, plan = self.plan(["flakes/opencode/nono/example.nix"], mode="full",
                                 report=report)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("opencode-nono-audit-tests", darwin_row(plan)["checks"])

    def test_bad_policy_for_an_unselected_area_fails_planning(self):
        with tempfile.TemporaryDirectory() as workdir:
            policy = pathlib.Path(workdir) / "policy.json"
            policy.write_text(json.dumps({
                "schemaVersion": 1,
                "areas": {"ghost": {"systems": {"aarch64-linux": {
                    "run": False, "reason": "unknown area"}}}},
            }))
            report, _ = full_matrix_report(workdir, policy=policy, allow_fail=True)
        self.assertEqual(report["status"], "fail")
        self.assertIn("ghost", "\n".join(report["failures"]))
        result, _ = self.plan(["flakes/nixvim/plugins/example.nix"], report=report)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("ghost", result.stderr)

    def test_policy_omission_appears_in_the_plan_summary(self):
        result, plan = self.plan(["flakes/sdd/scripts/kiro-spec/src/main.rs"])
        self.assertEqual(result.returncode, 0, result.stderr)
        lines = CI_PLAN.summary_lines(
            {"mode": "scoped", "paths": ["flakes/sdd/scripts/kiro-spec/src/main.rs"],
             "reason": "fixture"},
            plan, load(ROOT_CHECKS))
        text = "\n".join(lines)
        self.assertIn("Policy omissions", text)
        self.assertIn("sdd/aarch64-darwin", text)

    def test_root_lock_and_flake_edits_fall_back_to_full(self):
        for path in ("flake.lock", "flake.nix", "flake/outputs.nix"):
            result, plan = self.plan([path])
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(plan["rowCount"], 24, path)
            self.assertEqual(plan["rootMode"], "full", path)
            catalog = load(ROOT_CHECKS)["selectors"]
            darwin = [name for name, entry in catalog.items()
                      if entry.get("lane") == "root"
                      and entry.get("system", "aarch64-darwin")
                      == "aarch64-darwin"]
            linux = [name for name, entry in catalog.items()
                     if entry.get("lane") == "root"
                     and entry.get("system") == "aarch64-linux"]
            self.assertEqual(len(plan["rootSelectors"]), len(darwin), path)
            self.assertEqual(len(plan["rootSelectorsLinux"]), len(linux), path)
            self.assertIn("nixtest-root-rtk", plan["rootSelectors"], path)
            self.assertIn("nixtest-root-fly-source", plan["rootSelectors"], path)
            self.assertIn("nixtest-root-gh-stack", plan["rootSelectors"], path)
            self.assertIn("nixtest-root-grep-app", plan["rootSelectors"], path)
            self.assertIn("nixtest-root-ast-grep", plan["rootSelectors"], path)
            self.assertTrue(plan["limaConfig"])
            self.assertTrue(plan["flyShell"])

    def test_unknown_path_and_broken_matrix_are_explicit(self):
        result, plan = self.plan(["unclassified/blob.bin"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(plan["rowCount"], 24)
        self.assertEqual(plan["fallback"], "unclassified path")

        broken = json.loads(json.dumps(self.report))
        broken["status"] = "fail"
        broken["failures"] = ["area 'ghost': missing lock"]
        result, _ = self.plan(["flakes/nixvim/plugins/example.nix"], report=broken)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing lock", result.stderr)

    def test_fly_and_lima_lanes_do_not_select_area_rows(self):
        result, plan = self.plan(["tests/fly-app/deploy.test.js"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(plan["rowCount"], 0)
        self.assertTrue(plan["flyShell"])
        self.assertIn("fly-app-generator", plan["rootSelectors"])
        self.assertFalse(plan["limaConfig"])

        result, plan = self.plan(["checks/integration/lima.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(plan["rowCount"], 0)
        self.assertTrue(plan["limaConfig"])
        # `lima-vm-service` was retired with its ported config cases; the
        # native Lima lane is now the only owner of this input.
        self.assertEqual(plan["rootSelectors"], [])

        result, plan = self.plan(["flakes/fly/modules/fly-app.nix"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual({row["area"] for row in plan["matrix"]["include"]}, {"fly"})
        self.assertTrue(plan["flyShell"])

    def test_sops_store_closure_triggers_on_check_fixtures_and_secrets(self):
        for path in (
            "checks/integration/sops-store-closure.nix",
            "tests/sops-store-closure/scanner.py",
            "secrets/remote-builder.linux-builder.yaml",
        ):
            result, plan = self.plan([path])
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("sops-store-closure", plan["rootSelectors"], path)

    def test_sops_single_file_check_triggers_on_config_and_store_changes(self):
        for path in (
            "checks/integration/sops-single-file-per-config.nix",
            "flake/outputs.nix",
            ".sops.yaml",
            "configurations/personal/default.nix",
            "secrets/Brandons-MacBook-Pro.yaml",
        ):
            result, plan = self.plan([path])
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("sops-single-file-per-config", plan["rootSelectors"], path)

    def test_invalid_inventory_in_an_unselected_area_still_fails_planning(self):
        with tempfile.TemporaryDirectory() as workdir:
            repo = pathlib.Path(workdir) / "repo"
            shutil.copytree(FIXTURES / "repo", repo)
            (repo / "flakes" / "home-base" / "flake.lock").write_text("{not json\n")
            report, dag = full_matrix_report(workdir, root=repo, allow_fail=True)
        # The fixture only has two areas; force the failure to happen before
        # the selected packages closure is filtered.
        self.assertEqual(report["status"], "fail")
        result, _ = self.plan(["flakes/packages/example.nix"], report=report)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("home-base", result.stderr)


    # Migrated input classes the cutover must route. Each case names the
    # owners the changed path belongs to, the migrated names that must survive,
    # and unrelated owners that must stay out of the scoped plan.
    PARITY_CASES = (
        (
            "area contract case input",
            "flakes/builders/checks/nixtest-builder-roles.nix",
            ("builders",),
            ("nixtest-builder-roles", "nixtest-lima-vm"),
            ("nixtest-root-lima",),
            ("nixtest-root-pi", "nixtest-root-rtk"),
        ),
        (
            "area lock",
            "flakes/pi/flake.lock",
            ("pi",),
            ("nixtest-module-render",),
            ("nixtest-root-pi",),
            ("nixtest-root-fly-source", "nixtest-root-rtk"),
        ),
        (
            "area flake",
            "flakes/pi/flake.nix",
            ("pi",),
            ("nixtest-module-render",),
            ("nixtest-root-pi",),
            ("nixtest-root-rtk",),
        ),
        (
            "root case module",
            "tests/nixtest-migration/root/litellm-service.nix",
            (),
            (),
            ("nixtest-conformance",),
            ("nixtest-root-rtk",),
        ),
        (
            "root fixture",
            "tests/nixtest-migration/root/fixtures/litellm-service/control.nix",
            (),
            (),
            ("nixtest-conformance",),
            ("nixtest-root-rtk",),
        ),
        (
            "root evaluator driver",
            "tests/nixtest-migration/root/litellm-service-app.test.py",
            (),
            (),
            ("nixtest-conformance",),
            ("nixtest-root-rtk",),
        ),
        (
            "Fly consumer fixture",
            "tests/fly-app/fixture/flake.lock",
            (),
            (),
            ("nixtest-root-fly-source",),
            ("nixtest-root-rtk", "nixtest-root-grep-app"),
        ),
    )

    def coverage(self, plan):
        """Return ``{(area, system): checks}`` and its migrated subset."""
        rows = {(row["area"], row["system"]): list(row["checks"])
                for row in plan["matrix"]["include"]}
        migrated = {(area, system): sorted(name for name in checks
                                           if name.startswith("nixtest"))
                    for (area, system), checks in rows.items()}
        return rows, migrated

    def test_full_and_scoped_plans_select_the_same_migrated_coverage(self):
        catalog = load(ROOT_CHECKS)["selectors"]
        for label, path, areas, checks, root_names, unrelated in self.PARITY_CASES:
            with self.subTest(label=label, path=path):
                result, scoped = self.plan([path])
                self.assertEqual(result.returncode, 0, result.stderr)
                result, full = self.plan([path], mode="full")
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIsNone(scoped["fallback"], label)

                scoped_rows, scoped_migrated = self.coverage(scoped)
                full_rows, full_migrated = self.coverage(full)

                # The full plan is the superset; the scoped plan keeps the same
                # check-for-check row for every owner it selects.
                for key, row_checks in scoped_rows.items():
                    self.assertIn(key, full_rows, label)
                    self.assertEqual(row_checks, full_rows[key], (label, key))
                # Scoped selection keeps every full row of every selected area;
                # a dropped row is a routed coverage gap, not a subset.
                self.assertEqual(set(scoped_rows), {
                    key for key in full_rows
                    if key[0] in scoped["areas"]["selected"]}, label)
                for area in areas:
                    self.assertIn(area, scoped["areas"]["selected"], label)
                    self.assertIn(area, full["areas"]["selected"], label)
                for name in checks:
                    self.assertIn(name,
                                  [n for names in scoped_migrated.values()
                                   for n in names], label)
                    self.assertIn(name,
                                  [n for names in full_migrated.values()
                                   for n in names], label)

                # Root selectors and companions are scoped subsets of full.
                for key in ("rootSelectors", "rootSelectorsLinux",
                            "rootCompanions", "rootCompanionsLinux"):
                    self.assertTrue(set(scoped[key]) <= set(full[key]),
                                    (label, key, scoped[key]))
                for name in root_names:
                    self.assertIn(name, scoped["rootSelectors"] +
                                  scoped["rootSelectorsLinux"], label)
                    self.assertIn(name, full["rootSelectors"] +
                                  full["rootSelectorsLinux"], label)
                for name in unrelated:
                    self.assertNotIn(name, scoped["rootSelectors"] +
                                     scoped["rootSelectorsLinux"], label)

                # The companions published for a scoped plan are exactly the
                # declared companions of its selected root selectors.
                expected = set()
                for name in scoped["rootSelectors"] + scoped["rootSelectorsLinux"]:
                    expected.update(catalog[name].get("companions", []))
                self.assertEqual(
                    set(scoped["rootCompanions"]) |
                    set(scoped["rootCompanionsLinux"]), expected, label)
                self.assertEqual(len(scoped["rootCompanions"]),
                                 len(set(scoped["rootCompanions"])), label)

                # The Fly fixture is a native ARM Linux lane trigger: the scoped
                # plan must route the lane, not only the Darwin root selector.
                if label == "Fly consumer fixture":
                    self.assertTrue(scoped["flyShell"], label)

    def test_full_suite_trigger_fallback_covers_every_migrated_owner(self):
        result, scoped = self.plan(["flake.lock"])
        self.assertEqual(result.returncode, 0, result.stderr)
        result, full = self.plan(["flake.lock"], mode="full")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(scoped["fallback"], "full-suite path")
        self.assertIn("full-suite trigger", scoped["reason"])
        self.assertIn("flake.lock", scoped["reason"])
        self.assertEqual(scoped["matrix"], full["matrix"])
        self.assertEqual(scoped["rootSelectors"], full["rootSelectors"])
        self.assertEqual(scoped["rootCompanions"], full["rootCompanions"])
        _, migrated = self.coverage(scoped)
        # Every module and application area keeps its migrated checks.
        for key in (("builders", "aarch64-linux"), ("fabro", "aarch64-linux"),
                    ("home-base", "aarch64-linux"), ("pi", "aarch64-linux"),
                    ("mcp", "aarch64-linux"), ("opencode", "aarch64-linux")):
            self.assertTrue(migrated.get(key), key)

    def test_excluded_and_blocked_evidence_is_never_planned_as_a_pass(self):
        catalog = load(ROOT_CHECKS)
        result, full = self.plan([], mode="full")
        self.assertEqual(result.returncode, 0, result.stderr)
        planned = set(full["rootSelectors"]) | set(full["rootSelectorsLinux"])
        for name, entry in catalog["selectors"].items():
            if entry.get("lane") in ("excluded", "lima-config", "fly-shell"):
                self.assertNotIn(name, planned, name)
                self.assertTrue(entry.get("reason"), name)
        for name, reason in catalog["linuxIgnored"].items():
            self.assertNotIn(name, full["rootSelectorsLinux"], name)
            self.assertTrue(reason, name)
        # A planned selector only counts on the system it declares.
        for name in full["rootSelectors"]:
            self.assertEqual(catalog["selectors"][name].get(
                "system", "aarch64-darwin"), "aarch64-darwin", name)
        for name in full["rootSelectorsLinux"]:
            self.assertEqual(catalog["selectors"][name]["system"],
                             "aarch64-linux", name)
        # The Intel builder exception is an exception, never an emitted row.
        self.assertNotIn("x86_64-darwin",
                         {row["system"] for row in full["matrix"]["include"]})
        # A reviewed omission must carry its destination or reason and must
        # never appear as a selected row.
        included = {(row["area"], row["system"]): list(row["checks"])
                    for row in full["matrix"]["include"]}
        for omission in full["omissions"]:
            self.assertTrue(omission.get("coverage") or omission.get("reason"),
                            omission)
            key = (omission["area"], omission["system"])
            if omission.get("kind") == "system":
                self.assertNotIn(key, included, omission)
                continue
            self.assertIn(key, included, omission)
            for name in omission.get("checks", []):
                self.assertNotIn(name, included[key], omission)

    def test_changed_path_without_an_applicable_suite_reports_its_reason(self):
        result, plan = self.plan(["docs/flake-layout.md"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(plan["fallback"], "unclassified path")
        self.assertIn("not classified", plan["reason"])
        # An empty scoped plan is explicit about having nothing to run.
        result, plan = self.plan([], mode="scoped")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(plan["rowCount"], 0)
        self.assertEqual(plan["rootMode"], "none")
        self.assertFalse(plan["areaChecks"])
        self.assertFalse(plan["flyShell"])
        self.assertFalse(plan["limaConfig"])


class GitHistoryTests(unittest.TestCase):
    def setUp(self):
        if shutil.which("git") is None:
            self.skipTest("git is unavailable")
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = pathlib.Path(self.temp.name)
        self.repo = self.root / "repo"
        self.repo.mkdir()
        self.git("init", "-q")
        self.git("config", "user.email", "ci@example.invalid")
        self.git("config", "user.name", "ci")
        for area in area_directories():
            directory = self.repo / "flakes" / area
            directory.mkdir(parents=True)
            (directory / "area.json").write_text('{"id": "%s"}\n' % area)
        (self.repo / "flake").mkdir()
        (self.repo / "flake" / "outputs.nix").write_text("{}\n")
        (self.repo / "flake.nix").write_text("{}\n")
        (self.repo / "flakes" / "nixvim" / "old.nix").write_text("{}\n")
        self.commit("base")
        self.base = self.rev("HEAD")
        self.main = self.git("rev-parse", "--abbrev-ref", "HEAD").stdout.strip()

        self.git("checkout", "-q", "-b", "feature")
        (self.repo / "flakes" / "nixvim" / "new.nix").write_text("{}\n")
        self.commit("nixvim")
        self.head = self.rev("HEAD")

        self.git("checkout", "-q", self.main)
        (self.repo / "flake" / "outputs.nix").write_text("{ root = true; }\n")
        self.commit("advance main")
        self.advanced = self.rev("HEAD")
        self.report, self.report_dag = full_matrix_report(self.root)

    def git(self, *args):
        env = dict(
            os.environ,
            GIT_CONFIG_NOSYSTEM="1",
            GIT_CONFIG_GLOBAL=os.devnull,
            GIT_AUTHOR_NAME="ci",
            GIT_AUTHOR_EMAIL="ci@example.invalid",
            GIT_COMMITTER_NAME="ci",
            GIT_COMMITTER_EMAIL="ci@example.invalid",
        )
        return subprocess.run(
            ["git", "-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false", *args],
            cwd=self.repo, check=True, capture_output=True, text=True, env=env)

    def rev(self, revision):
        return self.git("rev-parse", revision).stdout.strip()

    def commit(self, message):
        self.git("add", "-A")
        self.git("commit", "-q", "--no-verify", "-m", message)

    def dispatch(self, base, head, merge="", stack_position="", stack_size=""):
        output = self.root / "github-output"
        env = dict(os.environ, GITHUB_OUTPUT=str(output))
        command = [
            sys.executable, str(PLAN_SCRIPT), "dispatch",
            "--repo", str(self.repo), "--root-checks", str(ROOT_CHECKS),
            "--lockfile-hashes", str(LOCKFILE_HASHES),
            "--event", "pull_request", "--action", "opened",
            "--base-sha", base, "--head-sha", head, "--merge-sha", merge,
            "--github-output", str(output)]
        if stack_position:
            command += [
                "--stack-position", stack_position,
                "--stack-size", stack_size,
                "--stack-present"]
        result = subprocess.run(
            command, capture_output=True, text=True, env=env, cwd=self.repo)
        self.assertEqual(result.returncode, 0, result.stderr)
        outputs = {}
        for line in output.read_text().splitlines():
            key, _, value = line.partition("=")
            outputs[key] = value
        return json.loads(outputs["plan"])

    def test_merge_base_not_pr_base_is_diffed(self):
        payload = self.dispatch(self.advanced, self.head)
        self.assertEqual(payload["mode"], "scoped")
        self.assertEqual(payload["paths"], ["flakes/nixvim/new.nix"])
        plan_path = self.root / "dispatch-plan.json"
        matrix = self.root / "matrix.json"
        plan_path.write_text(json.dumps(payload))
        matrix.write_text(json.dumps(self.report))
        result = subprocess.run(
            [sys.executable, str(PLAN_SCRIPT), "plan",
             "--root-checks", str(ROOT_CHECKS), "--plan", str(plan_path),
             "--matrix", str(matrix), "--dag", str(self.report_dag)],
            capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        plan = json.loads(result.stdout)
        self.assertEqual(plan["rowCount"], 1)
        self.assertEqual({row["area"] for row in plan["matrix"]["include"]}, {"nixvim"})
        self.assertEqual(len(plan["rootSelectors"]), 4)
        self.assertFalse(plan["flyShell"])
        self.assertFalse(plan["limaConfig"])

    def test_rename_deletion_and_whitespace_paths_select_every_owner(self):
        self.git("checkout", "-q", "-b", "rename", self.base)
        self.git("mv", "flakes/nixvim/old.nix", "flakes/sdd/moved.nix")
        self.commit("rename")
        plan = self.dispatch(self.base, self.rev("HEAD"))
        self.assertEqual(sorted(plan["paths"]),
                         ["flakes/nixvim/old.nix", "flakes/sdd/moved.nix"])

        self.git("checkout", "-q", "-b", "odd", self.base)
        try:
            (self.repo / "flakes" / "nixvim" / "asset with space.md").write_text("x\n")
            (self.repo / "flakes" / "nixvim" / "line\nbreak.md").write_text("x\n")
        except OSError as error:
            self.skipTest("filesystem rejects the test filename: %s" % error)
        self.commit("odd names")
        plan = self.dispatch(self.base, self.rev("HEAD"))
        self.assertIn("flakes/nixvim/asset with space.md", plan["paths"])
        self.assertIn("flakes/nixvim/line\nbreak.md", plan["paths"])

    def test_synthetic_merge_only_change_is_included(self):
        self.git("checkout", "-q", self.main)
        self.git("merge", "--no-ff", "--no-commit", "feature")
        (self.repo / "flake" / "merge-only.nix").write_text("{}\n")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "merge")
        merge = self.rev("HEAD")
        plan = self.dispatch(self.advanced, self.head, merge)
        self.assertIn("flake/merge-only.nix", plan["paths"])
        self.assertEqual(plan["mode"], "full")

    def stack_merge(self):
        self.git("checkout", "-q", self.main)
        self.git("merge", "--no-ff", "--no-commit", "feature")
        (self.repo / "flakes" / "nixvim" / "merge-only.nix").write_text("{}\n")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "stack merge")
        return self.rev("HEAD")

    def test_stacked_synthetic_merge_uses_its_first_parent(self):
        merge = self.stack_merge()
        plan = self.dispatch(self.base, self.head, merge,
                             stack_position="2", stack_size="3")
        self.assertEqual(sorted(plan["paths"]),
                         ["flakes/nixvim/merge-only.nix",
                          "flakes/nixvim/new.nix"])
        self.assertEqual(plan["mode"], "scoped")

    def test_unstacked_synthetic_merge_requires_the_pr_base(self):
        merge = self.stack_merge()
        plan = self.dispatch(self.base, self.head, merge)
        self.assertEqual(plan["mode"], "full")
        self.assertEqual(plan["paths"], [])
        self.assertIn("synthetic merge base parent", plan["reason"])


if __name__ == "__main__":
    unittest.main()
