import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
DISPATCH = ROOT / ".fabro/workflows/dispatch/workflow.fabro"
TEST_PROMPT = ROOT / ".fabro/workflows/dependabot/prompts/test.md"
FIX_PROMPT = ROOT / ".fabro/workflows/dependabot/prompts/fix.md"


class DependabotDispatchWorkflowTests(unittest.TestCase):
    def test_dispatch_workflow_uses_the_rust_helpers(self):
        text = DISPATCH.read_text()
        self.assertNotIn('language="python"', text)
        self.assertNotIn("dispatch_stage.py", text)
        self.assertNotIn("dispatch-security-scan.py", text)
        for command in (
            "dispatch-scan",
            "dispatch-match",
            "dispatch-disable-remediation",
            "dispatch-stack-scan",
            "dispatch-normalize",
            "dispatch-dispatch",
            "dispatch-prune",
        ):
            self.assertIn(command, text)

    def test_dependabot_rule_claims_the_pull_request_before_creating_the_child(self):
        # The dispatcher, not the child, marks the PR running; behavior is
        # covered by the Rust dispatch integration tests.
        text = DISPATCH.read_text()
        self.assertIn("dispatch-dispatch", text)


class DependabotTestGateTests(unittest.TestCase):
    def test_test_prompt_excludes_darwin_only_checks(self):
        text = TEST_PROMPT.read_text()
        for needle in (
            "nix flake check --all-systems",
            "devShells.aarch64-linux",
            "platform mismatch",
            "Required system: 'aarch64-darwin'",
            "tests/lima-vm/",
            "tests/hammerspoon-",
        ):
            self.assertIn(needle, text)
        self.assertIn("excluded: <command> (<environment cause>)", text)
        self.assertIn("report `tests_passed=true`", text)

    def test_dependabot_workflow_refreshes_lockfile_hashes_before_testing(self):
        graph = (ROOT / ".fabro/workflows/dependabot/workflow.fabro").read_text()
        self.assertIn("refresh-hashes", graph)
        self.assertIn("refresh_hashes -> test", graph)
        self.assertIn("fix -> refresh_hashes", graph)
        self.assertIn("mark_refresh_hashes -> fail", graph)
        self.assertIn("packages.aarch64-linux.nix-config", graph)

    def test_fix_prompt_does_not_treat_environmental_failures_as_regressions(self):
        text = FIX_PROMPT.read_text()
        self.assertIn("platform mismatch", text)
        self.assertIn("aarch64-darwin", text)
        self.assertIn("fix_status=READY", text)


if __name__ == "__main__":
    unittest.main()
