import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
CHILD_WORKFLOW = ROOT / ".fabro/workflows/kiro-feedback/workflow.fabro"
IMPL_WORKFLOW = ROOT / ".fabro/workflows/kiro-impl/workflow.fabro"


class KiroFeedbackWorkflowTests(unittest.TestCase):
    def test_workflow_waits_for_green_ci_and_bounds_rework(self):
        graph = CHILD_WORKFLOW.read_text()
        edges = {}
        for match in re.finditer(
            r'(?m)^\s*([A-Za-z_][\w-]*)\s*->\s*([A-Za-z_][\w-]*)(?:\s*\[condition="([^"]*)"[^\]]*\])?\s*$',
            graph,
        ):
            source, target, condition = match.groups()
            edges.setdefault(source, {}).setdefault(target, []).append(condition or "")

        await_ci = edges["await_ci"]
        self.assertTrue(any("ci_result=success" in c for c in await_ci["finish"]))
        self.assertTrue(any("ci_result=failed" in c for c in await_ci["rework"]))
        self.assertIn("fail", await_ci)
        self.assertTrue(any("fix_round" in c for c in edges["rework"]["fix"]))
        self.assertIn("fabro-workflows kiro-feedback await-ci", graph)
        self.assertIn("fabro-workflows kiro-feedback rework", graph)

    def test_kiro_impl_workflow_uses_the_rust_helper(self):
        graph = IMPL_WORKFLOW.read_text()
        self.assertNotIn('language="python"', graph)
        for command in (
            "kiro-impl prepare",
            "kiro-impl pick",
            "kiro-impl dispatch",
            "kiro-impl integrate",
            "kiro-impl publish",
            "kiro-impl feedback",
            "kiro-impl feedback-advance",
        ):
            self.assertIn(command, graph)


if __name__ == "__main__":
    unittest.main()
