import functools
import json
import os
import pathlib
import re
import subprocess
import tomllib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
WORKFLOW_DIR = ROOT / ".fabro" / "workflows"
ONESHOT_REVIEW = WORKFLOW_DIR / "oneshot" / "prompts" / "review.md"


@functools.lru_cache(maxsize=1)
def load_catalog():
    catalog_file = os.environ.get("FABRO_MODEL_CATALOG_FILE")
    if catalog_file:
        return json.loads(pathlib.Path(catalog_file).read_text())
    expr = f'let f = builtins.getFlake "path:{ROOT}?dir=flakes/litellm"; in f.lib.catalog'
    output = subprocess.check_output(
        ["nix", "eval", "--json", "--impure", "--expr", expr],
        cwd=ROOT,
        text=True,
    )
    return json.loads(output)

# Every workflow whose agent nodes can use the runner's default
# deepseek-v4.1-flash model.
AGENT_WORKFLOWS = (
    "dependabot",
    "failure-triage",
    "kiro-feedback",
    "kiro-impl",
    "kiro-spec",
    "kiro-task",
    "oneshot",
    "security-remediation",
)


def load_workflow(name):
    with (WORKFLOW_DIR / name / "workflow.toml").open("rb") as handle:
        return tomllib.load(handle)


class ModelFallbackTests(unittest.TestCase):
    def test_default_model_is_resolvable_in_the_catalog(self):
        catalog = load_catalog()
        default_model = catalog["fabro"]["defaultModel"]
        self.assertEqual(default_model, "deepseek-v4.1-flash")
        self.assertIn(default_model, catalog["fabro"]["models"])

    def test_deepseek_default_routes_through_opencode_go(self):
        catalog = load_catalog()
        deployments = [
            deployment
            for deployment in catalog["modelList"]
            if deployment["model_name"] == "deepseek-v4.1-flash"
        ]
        self.assertEqual(len(deployments), 1)
        params = deployments[0]["litellm_params"]
        self.assertTrue((params.get("api_base") or "").startswith("https://opencode.ai/zen/go/v1"))
        self.assertEqual(params["api_key"], "os.environ/OPENCODE_API_KEY")

    def test_workflow_fallback_models_are_catalog_logical_ids(self):
        catalog = load_catalog()
        logical_ids = set(catalog["logicalIds"])
        for name in AGENT_WORKFLOWS:
            with self.subTest(workflow=name):
                fallbacks = load_workflow(name)["run"]["model"].get("fallbacks", {})
                for targets in fallbacks.values():
                    for target in targets:
                        self.assertTrue(target.startswith("litellm:"), target)
                        self.assertIn(target.split(":", 1)[1], logical_ids)

    def test_workflow_nodes_inherit_the_deepseek_default(self):
        for path in sorted(WORKFLOW_DIR.glob("*/workflow.fabro")):
            with self.subTest(workflow=path.parent.name):
                models = re.findall(r'\bmodel="([^"]+)"', path.read_text())
                self.assertEqual(models, [])

    def test_deepseek_falls_back_to_gpt_6_luna(self):
        catalog = load_catalog()
        self.assertIn("gpt-6-luna", catalog["logicalIds"])
        self.assertIn("gpt-6-luna", catalog["fabro"]["models"])
        for name in AGENT_WORKFLOWS:
            with self.subTest(workflow=name):
                model = load_workflow(name)["run"]["model"]
                self.assertEqual(
                    model["fallbacks"]["deepseek-v4.1-flash"],
                    ["litellm:gpt-6-luna"],
                )

    def test_no_run_level_controls_are_forced_on_the_fallback(self):
        for name in AGENT_WORKFLOWS:
            with self.subTest(workflow=name):
                model = load_workflow(name)["run"]["model"]
                self.assertNotIn("controls", model)

    def test_deepseek_deployment_uses_the_wire_default_effort(self):
        catalog = load_catalog()
        deployments = [
            deployment
            for deployment in catalog["modelList"]
            if deployment["model_name"] == "deepseek-v4.1-flash"
        ]
        self.assertTrue(deployments)
        for deployment in deployments:
            self.assertNotIn("reasoning_effort", deployment["litellm_params"])

    def test_deepseek_model_advertises_no_effort_levels(self):
        catalog = load_catalog()
        capabilities = catalog["fabro"]["models"]["deepseek-v4.1-flash"]["capabilities"]
        self.assertNotIn("reasoning_effort", capabilities)

    def test_gpt_6_luna_deployments_pin_xhigh_effort(self):
        catalog = load_catalog()
        deployments = [
            deployment
            for deployment in catalog["modelList"]
            if deployment["model_name"] == "gpt-6-luna"
        ]
        self.assertEqual(len(deployments), 2)
        for deployment in deployments:
            self.assertEqual(deployment["litellm_params"]["reasoning_effort"], "xhigh")
        self.assertEqual([d["litellm_params"]["order"] for d in deployments], [1, 2])

    def test_oneshot_reviewer_records_findings_for_salvage(self):
        review = ONESHOT_REVIEW.read_text()
        implement = (WORKFLOW_DIR / "oneshot" / "prompts" / "implement.md").read_text()

        self.assertIn("Include the complete review findings", review)
        self.assertIn('"stage_failure": "implement: <the same concrete blocker>"', implement)
        self.assertIn("failure_class` to `network`", review)
        self.assertIn("context_updates.stage_failure", review)

    def test_oneshot_reviewer_distinguishes_environment_and_baseline_failures(self):
        review = ONESHOT_REVIEW.read_text()

        self.assertIn("failure_class` to `network`", review)
        self.assertIn("context_updates.stage_failure", review)
        self.assertIn("temporary detached checkout", review)
        self.assertIn("explicitly non-blocking", review)

    def test_oneshot_reviewer_runs_preflight_only_for_workflow_diffs(self):
        review = " ".join(ONESHOT_REVIEW.read_text().split())

        self.assertIn("touches `.fabro/workflows/**` or any `workflow.toml`", review)
        self.assertIn(
            "Skip preflight entirely when the diff touches no workflow file", review)
        self.assertIn(
            "`fabro preflight .fabro/workflows/oneshot/workflow.toml`", review)
        self.assertIn("`server.auth.github.allowed_usernames`", review)
        self.assertIn("`failed to resolve manifest settings`", review)
        self.assertIn("set `failure_class` to `environment`", review)
        self.assertIn("never `REJECTED`", review)
        self.assertIn("reproduces on an untouched workflow", review)

    def test_oneshot_has_stage_timeouts_below_its_stall_watchdog(self):
        graph = (WORKFLOW_DIR / "oneshot" / "workflow.fabro").read_text()
        stall_match = re.search(r'stall_timeout="(\d+)m"', graph)
        self.assertIsNotNone(stall_match, "workflow must render a stall watchdog timeout")
        stall_timeout = int(stall_match.group(1))
        stages = re.findall(r'(?m)^    ([a-z_]+) \[\n(.*?)\n    \]', graph, re.S)
        checked = 0
        for stage, block in stages:
            timeout = re.search(r'(?<![a-z_])timeout="(\d+)m"', block)
            if timeout is None:
                continue
            checked += 1
            self.assertLess(int(timeout.group(1)), stall_timeout, stage)
            self.assertNotIn("goal_gate=true", block, stage)
        self.assertGreater(checked, 0, "no stage timeouts were rendered")


if __name__ == "__main__":
    unittest.main()
