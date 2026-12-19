import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
WORKFLOW_DOT = ROOT / ".fabro/workflows/dependabot/workflow.fabro"
EDGE = re.compile(r"\b([A-Za-z_][A-Za-z0-9_]*)\s*->\s*([A-Za-z_][A-Za-z0-9_]*)")
MARKER_NODE = re.compile(r"(?m)^\s*(mark_[A-Za-z0-9_]+)\s*\[")


class DependabotFailureRoutingTests(unittest.TestCase):
    def test_every_failure_reaches_fail_through_a_stage_marker(self):
        graph = WORKFLOW_DOT.read_text()
        edges = EDGE.findall(graph)
        marker_nodes = set(MARKER_NODE.findall(graph))
        incoming = {source for source, target in edges if target == "fail"}

        self.assertTrue(marker_nodes)
        self.assertEqual(incoming, marker_nodes)

    def test_each_stage_marker_records_its_stage(self):
        graph = WORKFLOW_DOT.read_text()
        for marker in MARKER_NODE.findall(graph):
            block = graph.split("%s [" % marker, 1)[1].split("]", 1)[0]
            self.assertIn(".git/dependabot-failed-stage", block, marker)

    def test_fail_node_reports_the_recorded_stage(self):
        graph = WORKFLOW_DOT.read_text()
        block = graph.split("    fail [", 1)[1].split("\n    ]", 1)[0]
        self.assertIn(".git/dependabot-failed-stage", block)
        self.assertIn("fabro-workflows dependabot fail", block)


if __name__ == "__main__":
    unittest.main()
