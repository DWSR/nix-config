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
CI = REPO / ".github" / "workflows" / "ci.yml"
FIXTURES = REPO / "tests" / "flake-layout" / "fixtures" / "scope"
FLY_CHECKS = ["fly-app-consumer", "fly-app-image", "fly-app-module"]
BUILDERS_CHECKS = ["builder-roles-fixture", "lima-vm-fixture"]
BUILDERS_SYSTEMS = ["aarch64-darwin", "aarch64-linux"]
FABRO_CHECKS = ["fabro-service", "fabro-tailscale-reconcile"]
FABRO_SYSTEMS = ["aarch64-darwin", "x86_64-darwin", "aarch64-linux"]
FABRO_VM_CHECKS = [
    "boot-image-fixture",
    "fabro-service-fixture",
    "iii-packages",
    "sandbox-loader-fixture",
    "sandbox-pin-fixture",
    "sandbox-rules-fixture",
]
FABRO_VM_SYSTEMS = ["aarch64-darwin", "aarch64-linux"]
OPENCODE_DARWIN_CHECKS = [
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
    "agentmemory-module-fixture",
    "agentmemory-package-fixture",
]
AGENTMEMORY_SYSTEMS = ["aarch64-darwin", "x86_64-darwin"]
HOME_BASE_CHECKS = [
    "git-cache-clone",
    "git-cache-clone-package",
    "git-clone-isolation",
    "git-clone-isolation-package",
    "shell-render",
    "tailscale-serve-render",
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
]
MACOS_DESKTOP_X86_CHECKS = [
    "deskflow-render",
    "hammerspoon-annotations",
    "hammerspoon-keybindings",
    "hammerspoon-package",
]
MACOS_DESKTOP_LINUX_CHECKS = [
    "deskflow-render",
    "hammerspoon-keybindings",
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
OMLX_DARWIN_CHECKS = ["omlx-package", "omlx-service"]
OMLX_OTHER_CHECKS = ["omlx-service"]
OMLX_SYSTEMS = ["aarch64-darwin", "x86_64-darwin", "aarch64-linux"]
MCP_DARWIN_CHECKS = [
    "github-mcp-server",
    "mcp-packages",
    "git-mcp-fixture",
    "gh-stack-mcp-fixture",
    "grep-app-mcp-fixture",
    "ast-grep-mcp-fixture",
    "mcp-sops-bridge-fixture",
]
MCP_X86_CHECKS = [
    "github-mcp-server",
    "mcp-packages",
    "git-mcp-fixture",
    "grep-app-mcp-fixture",
    "ast-grep-mcp-fixture",
    "mcp-sops-bridge-fixture",
]
MCP_LINUX_CHECKS = [
    "github-mcp-server",
    "mcp-packages",
    "grep-app-mcp-fixture",
    "ast-grep-mcp-fixture",
]
MCP_CHECKS = {
    "aarch64-darwin": MCP_DARWIN_CHECKS,
    "x86_64-darwin": MCP_X86_CHECKS,
    "aarch64-linux": MCP_LINUX_CHECKS,
}
MCP_SYSTEMS = ["aarch64-darwin", "x86_64-darwin", "aarch64-linux"]
SDD_CHECKS = ["kiro-spec-cli", "sdd-packages"]
SDD_SYSTEMS = ["aarch64-darwin", "x86_64-darwin", "aarch64-linux"]
PI_CHECKS = ["pi-module-fixture", "pi-packages-fixture"]
PI_SYSTEMS = ["aarch64-darwin", "x86_64-darwin", "aarch64-linux"]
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
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


SCOPE = load_module()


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
        git = self.bin / "git"
        git.write_text(
            "#!/usr/bin/env bash\n"
            "if [[ ${1:-} == diff ]]; then\n"
            '  [[ -z ${FAKE_GIT_DIFF:-} ]] || printf "%s\\n" "$FAKE_GIT_DIFF"\n'
            "fi\n"
            "exit 0\n"
        )
        git.chmod(0o755)

    def stub(self, name, script):
        path = self.bin / name
        path.write_text(script)
        path.chmod(0o755)
        return path

    def run(self, script, env=None):
        output = self.root / "github-output"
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
                        "omlx": {
                            "aarch64-darwin": OMLX_DARWIN_CHECKS,
                            "x86_64-darwin": OMLX_OTHER_CHECKS,
                            "aarch64-linux": OMLX_OTHER_CHECKS,
                        },
                        "mcp": MCP_CHECKS,
                        "sdd": {system: SDD_CHECKS for system in SDD_SYSTEMS},
                        "pi": {system: PI_CHECKS for system in PI_SYSTEMS},
                        "litellm": LITELLM_CHECKS,
                    }
                )
            )
            dag.write_text(json.dumps({
                "agentmemory": ["packages"],
                "builders": ["packages"],
                "fabro": ["packages"],
                "fabro-vm": ["packages"],
                "fly": [],
                "home-base": ["packages"],
                "opencode": ["packages"],
                "litellm": ["packages"],
                "macos-desktop": [],
                "nixvim": ["packages"],
                "mcp": ["packages"],
                "omlx": ["packages"],
                "packages": [],
                "pi": ["packages", "sdd"],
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
            {("agentmemory", "aarch64-darwin"),
             ("builders", "aarch64-darwin"), ("builders", "aarch64-linux"),
             ("fabro", "aarch64-darwin"), ("fabro", "aarch64-linux"),
             ("fabro-vm", "aarch64-darwin"), ("fabro-vm", "aarch64-linux"),
             ("fly", "aarch64-linux"),
             ("home-base", "aarch64-darwin"), ("home-base", "aarch64-linux"),
             ("litellm", "aarch64-darwin"), ("litellm", "aarch64-linux"),
             ("macos-desktop", "aarch64-darwin"), ("macos-desktop", "aarch64-linux"),
             ("nixvim", "aarch64-darwin"), ("nixvim", "aarch64-linux"),
             ("mcp", "aarch64-darwin"), ("mcp", "aarch64-linux"),
             ("omlx", "aarch64-darwin"), ("omlx", "aarch64-linux"),
             ("opencode", "aarch64-darwin"), ("opencode", "aarch64-linux"),
             ("packages", "aarch64-darwin"), ("packages", "aarch64-linux"),
             ("pi", "aarch64-darwin"), ("pi", "aarch64-linux"),
             ("sdd", "aarch64-darwin"), ("sdd", "aarch64-linux"),
             ("sqlite-backup", "aarch64-darwin"), ("sqlite-backup", "aarch64-linux")},
        )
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
        self.assertEqual(
            rows[("omlx", "aarch64-darwin")]["checks"], OMLX_DARWIN_CHECKS
        )
        self.assertEqual(
            rows[("omlx", "aarch64-linux")]["checks"], OMLX_OTHER_CHECKS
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
    def test_workflow_inventory_covers_the_final_sixteen_areas(self):
        checks, dag = workflow_area_inventory(CI.read_text())
        areas = area_directories()
        self.assertEqual(len(areas), 16)
        self.assertEqual(sorted(checks), areas)
        self.assertEqual(sorted(dag), areas)
        for area in areas:
            with self.subTest(area=area):
                manifest = load(REPO / "flakes" / area / "area.json")
                self.assertEqual(sorted(manifest["systems"]), sorted(checks[area]))
                self.assertEqual(manifest["id"], area)
                for system, names in checks[area].items():
                    self.assertTrue(names, "%s %s" % (area, system))

    def test_area_inventories_match_workflow_and_root_scope(self):
        checks, dag = workflow_area_inventory(CI.read_text())
        self.assertEqual(checks["fly"]["aarch64-linux"], FLY_CHECKS)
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
        self.assertEqual(checks["omlx"], {
            "aarch64-darwin": OMLX_DARWIN_CHECKS,
            "x86_64-darwin": OMLX_OTHER_CHECKS,
            "aarch64-linux": OMLX_OTHER_CHECKS,
        })
        self.assertEqual(checks["mcp"], MCP_CHECKS)
        self.assertEqual(checks["sdd"], {system: SDD_CHECKS for system in SDD_SYSTEMS})
        self.assertEqual(checks["pi"], {system: PI_CHECKS for system in PI_SYSTEMS})
        self.assertEqual(checks["litellm"], LITELLM_CHECKS)
        self.assertEqual(dag, {
            "agentmemory": ["packages"],
            "builders": ["packages"],
            "fabro": ["packages"],
            "fabro-vm": ["packages"],
            "fly": [],
            "home-base": ["packages"],
            "litellm": ["packages"],
            "macos-desktop": [],
            "nixvim": ["packages"],
            "mcp": ["packages"],
            "omlx": ["packages"],
            "opencode": ["packages"],
            "packages": [],
            "pi": ["packages", "sdd"],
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
        self.assertEqual(
            flake_scope_inventory("omlx"),
            {
                "aarch64-darwin": OMLX_DARWIN_CHECKS,
                "x86_64-darwin": OMLX_OTHER_CHECKS,
                "aarch64-linux": OMLX_OTHER_CHECKS,
            },
        )
        self.assertEqual(flake_scope_inventory("mcp"), MCP_CHECKS)
        self.assertEqual(
            flake_scope_inventory("sdd"), {system: SDD_CHECKS for system in SDD_SYSTEMS}
        )
        self.assertEqual(
            flake_scope_inventory("pi"), {system: PI_CHECKS for system in PI_SYSTEMS}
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
        omlx = load(REPO / "flakes" / "omlx" / "area.json")
        self.assertEqual(omlx["systems"], OMLX_SYSTEMS)
        mcp = load(REPO / "flakes" / "mcp" / "area.json")
        self.assertEqual(mcp["systems"], MCP_SYSTEMS)
        sdd = load(REPO / "flakes" / "sdd" / "area.json")
        self.assertEqual(sdd["systems"], SDD_SYSTEMS)
        pi = load(REPO / "flakes" / "pi" / "area.json")
        self.assertEqual(pi["systems"], PI_SYSTEMS)
        litellm = load(REPO / "flakes" / "litellm" / "area.json")
        self.assertEqual(litellm["systems"], LITELLM_SYSTEMS)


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
            "STACK_POSITION": "1",
            "STACK_SIZE": "1",
            "BASE_SHA": "base",
            "HEAD_SHA": "head",
            "FAKE_GIT_DIFF": "",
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
            "auto-merge": "false",
            "prek": "true",
            "gitleaks": "true",
            "flake-check": "true",
            "lima-config": "true",
            "area": "true",
        }
        self.assertEqual(self.dispatch(), expected)

        labeled = self.dispatch(ACTION="labeled")
        self.assertEqual(labeled["commit-count"], "true")
        self.assertEqual(labeled["size"], "true")
        for key in ("codeql", "prek", "gitleaks", "flake-check", "lima-config", "area"):
            self.assertEqual(labeled[key], "false", key)

        overridden = self.dispatch(LABELS="Override: PR Size Check")
        self.assertEqual(overridden["size"], "false")
        self.assertEqual(overridden["flake-check"], "true")

        stacked = self.dispatch(STACK_POSITION="3", STACK_SIZE="4")
        self.assertEqual(stacked["codeql"], "true")
        for key in ("flake-check", "lima-config", "area"):
            self.assertEqual(stacked[key], "false", key)

        pushed = self.dispatch(EVENT_NAME="push", BASE_SHA="0" * 40)
        self.assertEqual(pushed["commit-count"], "false")
        self.assertEqual(pushed["size"], "false")
        for key in ("codeql", "prek", "gitleaks", "flake-check", "lima-config", "area"):
            self.assertEqual(pushed[key], "true", key)

        scheduled = self.dispatch(EVENT_NAME="schedule")
        self.assertEqual(scheduled["codeql"], "true")
        for key in ("commit-count", "size", "prek", "gitleaks", "flake-check",
                    "lima-config", "area", "auto-merge"):
            self.assertEqual(scheduled[key], "false", key)

        dependabot = self.dispatch(
            EVENT_NAME="pull_request_target", ACTION="", PR_AUTHOR="dependabot[bot]")
        self.assertEqual(dependabot["auto-merge"], "true")
        for key in ("codeql", "prek", "gitleaks", "flake-check", "lima-config", "area"):
            self.assertEqual(dependabot[key], "false", key)

    def test_kiro_only_skip_still_disables_codeql_and_area_lanes(self):
        outputs = self.dispatch(FAKE_GIT_DIFF=".kiro/specs/example/tasks.md")
        self.assertEqual(outputs["prek"], "true")
        for key in ("codeql", "gitleaks", "flake-check", "lima-config", "area"):
            self.assertEqual(outputs[key], "false", key)

    def test_legacy_root_jobs_and_exclusions_remain(self):
        for job in ("dispatch:", "commit-count:", "size:", "auto-merge:", "prek:",
                    "gitleaks:", "flake-check:", "lima-config:", "analyze:"):
            self.assertRegex(self.text, r"(?m)^  " + re.escape(job))
        self.assertIn("prek run --all-files", self.text)
        self.assertIn("gitleaks/gitleaks-action@v3.0.0", self.text)
        self.assertIn("github/codeql-action/analyze@v4.39.5", self.text)
        self.assertIn("if: github.event_name == 'push'", self.text)
        self.assertIn("nix flake check --no-build --show-trace --keep-going", self.text)
        self.assertIn(
            "^(opencode|agentmemory-opencode|lima-vm-config-validate|fabro-workflows-validate|formatting|pre-commit-check).*",
            self.text,
        )
        self.assertIn("build-users-group =", self.text)
        lima = self.text.split("\n  lima-config:\n", 1)[1].split("\n  scope-matrix:\n", 1)[0]
        self.assertNotIn("build-users-group", lima)

    def test_area_jobs_use_the_matrix_and_native_platform_guard(self):
        matrix = self.text.split("\n  scope-matrix:\n", 1)[1].split("\n  area-checks:\n", 1)[0]
        self.assertIn("python3 scripts/flake-scope.py matrix", matrix)
        checks, _ = workflow_area_inventory(self.text)
        self.assertEqual(len(checks), 16)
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
        self.assertIn("node --test tests/fly-app/stub-inputs.test.js tests/fly-app/deploy.test.js", shell)
        for harness in ("publish.test.py", "reconcile.test.py", "deploy-credentials.test.py"):
            self.assertIn(harness, shell)
        self.assertIn("fly-python-harness-fixture-fetch", shell)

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

    def aggregate(self, needs):
        result, _ = self.shell.run(
            step_run(self.text, "Evaluate required results"),
            {"NEEDS": json.dumps(needs)},
        )
        return result

    @staticmethod
    def planned(area=True):
        return {
            "commit-count": "true",
            "size": "true",
            "codeql": "true",
            "prek": "true",
            "gitleaks": "true",
            "flake-check": "true",
            "lima-config": "true",
            "area": "true" if area else "false",
        }

    def needs(self, results, planned=None):
        needs = {"dispatch": {"result": "success", "outputs": planned or self.planned()}}
        for job in ("commit-count", "size", "analyze", "prek", "gitleaks",
                    "flake-check", "lima-config", "scope-matrix", "area-checks",
                    "fly-shell"):
            needs[job] = {"result": results.get(job, "skipped"), "outputs": {}}
        return needs

    def test_shard_failure_propagates_to_the_required_result(self):
        results = {job: "success" for job in (
            "commit-count", "size", "analyze", "prek", "gitleaks", "flake-check",
            "lima-config", "scope-matrix", "area-checks", "fly-shell")}
        self.assertEqual(self.aggregate(self.needs(results)).returncode, 0)
        failed = dict(results, **{"area-checks": "failure"})
        result = self.aggregate(self.needs(failed))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("area-checks", result.stdout + result.stderr)

    def test_unavailable_shard_cannot_be_skipped_green(self):
        results = {job: "success" for job in (
            "commit-count", "size", "analyze", "prek", "gitleaks", "flake-check",
            "lima-config", "scope-matrix", "area-checks", "fly-shell")}
        for missing in ("scope-matrix", "area-checks", "fly-shell"):
            result = self.aggregate(self.needs(dict(results, **{missing: "skipped"})))
            self.assertNotEqual(result.returncode, 0, missing)
            self.assertIn(missing, result.stdout + result.stderr)

    def test_unplanned_jobs_may_skip_and_unplanned_failures_still_fail(self):
        skipped = {job: "skipped" for job in (
            "commit-count", "size", "analyze", "prek", "gitleaks", "flake-check",
            "lima-config", "scope-matrix", "area-checks", "fly-shell")}
        result = self.aggregate(self.needs(skipped, planned={"area": "false"}))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        failed = dict(skipped, **{"gitleaks": "failure"})
        self.assertNotEqual(
            self.aggregate(self.needs(failed, planned={"area": "false"})).returncode, 0)


if __name__ == "__main__":
    unittest.main()
