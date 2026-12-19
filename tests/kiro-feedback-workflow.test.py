import contextlib
import http.server
import io
import json
import os
import pathlib
import re
import subprocess
import tempfile
import threading
import unittest
from typing import Any

ROOT = pathlib.Path(__file__).resolve().parents[1]
CHILD_WORKFLOW = ROOT / ".fabro/workflows/kiro-feedback/workflow.fabro"
IMPL_WORKFLOW = ROOT / ".fabro/workflows/kiro-impl/workflow.fabro"
GIT_ENV = dict(
    os.environ,
    GIT_AUTHOR_NAME="Test",
    GIT_AUTHOR_EMAIL="test@example.com",
    GIT_COMMITTER_NAME="Test",
    GIT_COMMITTER_EMAIL="test@example.com",
    GIT_CONFIG_GLOBAL=os.devnull,
    GIT_CONFIG_NOSYSTEM="1",
)


def read_script(label: str) -> str:
    text = IMPL_WORKFLOW.read_text()
    at = text.index(f'label="{label}"')
    start = text.index('script="', at) + len('script="')
    i, raw = start, []
    while True:
        if text[i] == "\\":
            raw.append(text[i : i + 2])
            i += 2
        elif text[i] == '"':
            break
        else:
            raw.append(text[i])
            i += 1
    return json.loads('"' + "".join(raw) + '"')


def run_stage(label: str, cwd: pathlib.Path, env: dict[str, str], **values: str) -> str:
    source = read_script(label)
    for name, value in values.items():
        source = source.replace(f"{{{{ {name} }}}}", json.dumps(value))
    stdout, stderr = io.StringIO(), io.StringIO()
    previous_cwd, previous_env = os.getcwd(), dict(os.environ)
    os.chdir(cwd)
    os.environ.update(env)
    try:
        with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
            try:
                exec(
                    compile(source, str(IMPL_WORKFLOW) + ":" + label, "exec"),
                    {"__name__": "__main__"},
                )  # noqa: S102
            except SystemExit as exc:
                if exc.code not in (0, None):
                    raise
    finally:
        os.chdir(previous_cwd)
        os.environ.clear()
        os.environ.update(previous_env)
    return stdout.getvalue()


def git(cwd: pathlib.Path, *args: str) -> str:
    result = subprocess.run(
        ["git", *args], cwd=cwd, capture_output=True, text=True, env=GIT_ENV
    )
    if result.returncode != 0:
        raise AssertionError(f"git {' '.join(args)} failed: {result.stderr}")
    return result.stdout.strip()


class FakeBridge:
    def __init__(self) -> None:
        self.calls: list[tuple[str, dict[str, Any]]] = []
        calls = self.calls

        class Handler(http.server.BaseHTTPRequestHandler):
            def reply(self, status: int, payload: dict[str, Any]) -> None:
                body = json.dumps(payload).encode()
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def do_GET(self) -> None:
                self.reply(200, getattr(self.server, "pr"))

            def do_POST(self) -> None:
                body = json.loads(
                    self.rfile.read(int(self.headers.get("Content-Length") or 0))
                    or b"{}"
                )
                calls.append((self.path, body))
                self.reply(
                    201 if self.path == "/api/v1/runs" else 200,
                    {"id": f"child-{len(calls)}"},
                )

            def log_message(self, format: str, *args: object) -> None:
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        setattr(self.server, "pr", {})
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    @property
    def base(self) -> str:
        return f"http://127.0.0.1:{self.server.server_address[1]}/api/v1"

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()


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


class KiroImplFeedbackDispatchTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.root = pathlib.Path(self.tmp.name)
        self.addCleanup(self.tmp.cleanup)
        self.bridge = FakeBridge()
        self.addCleanup(self.bridge.close)
        git(self.root, "init", "--initial-branch=main")
        git(self.root, "remote", "add", "origin", "https://github.com/acme/repo.git")
        self.env = {
            "KIRO_IMPL_API_BASE": self.bridge.base,
            "PATH": os.environ.get("PATH", ""),
        }
        self.values = {
            "inputs.spec": "example",
            "vars.kiro_feedback_workflow_version": "version-1",
        }

    def write_state(self, **overrides: Any) -> None:
        state = {
            "spec": "example",
            "trunk": "main",
            "feedback_needed": True,
            "pending": [],
            "current": None,
            "layers": [
                {
                    "layer": 1,
                    "task": "1",
                    "branch": "stack/example/1-one",
                    "sha": "a" * 40,
                    "pr": 11,
                },
                {
                    "layer": 2,
                    "task": "2",
                    "branch": "stack/example/2-two",
                    "sha": "b" * 40,
                    "pr": 12,
                },
            ],
        }
        state.update(overrides)
        (self.root / ".git" / "kiro-impl-state.json").write_text(json.dumps(state))

    def state(self) -> dict[str, Any]:
        return json.loads((self.root / ".git" / "kiro-impl-state.json").read_text())

    def queue(self) -> str:
        return run_stage("Queue stack feedback", self.root, self.env, **self.values)

    def test_feedback_is_dispatched_bottom_up_and_advances(self):
        self.write_state()
        self.assertIn('"has_feedback": "true"', self.queue())
        self.assertEqual(len(self.bridge.calls), 2)
        path, body = self.bridge.calls[0]
        self.assertEqual(path, "/api/v1/runs")
        self.assertEqual(body["workflow_version_id"], "version-1")
        self.assertEqual(body["target"]["branch"], "stack/example/1-one")
        self.assertEqual(
            body["args"]["inputs"],
            {
                "spec": "example",
                "pr": "11",
                "branch": "stack/example/1-one",
                "base": "main",
            },
        )
        self.assertEqual(self.state()["feedback"]["current"]["child_run_id"], "child-1")

        self.assertIn(
            '"has_next": "true"',
            run_stage("Advance feedback cursor", self.root, self.env),
        )
        state = self.state()
        self.assertIsNone(state["feedback"]["current"])
        self.assertEqual(state["feedback"]["index"], 1)

        self.assertIn('"has_feedback": "true"', self.queue())
        inputs = self.bridge.calls[2][1]["args"]["inputs"]
        self.assertEqual((inputs["pr"], inputs["base"]), ("12", "stack/example/1-one"))

    def test_no_stack_or_unpinned_version_does_not_dispatch(self):
        self.write_state(feedback_needed=False)
        self.assertIn('"has_feedback": "false"', self.queue())
        self.assertEqual(self.bridge.calls, [])

        self.write_state()
        with self.assertRaises(SystemExit):
            run_stage(
                "Queue stack feedback",
                self.root,
                self.env,
                **{"inputs.spec": "example", "vars.kiro_feedback_workflow_version": ""},
            )
        self.assertEqual(self.bridge.calls, [])


if __name__ == "__main__":
    unittest.main()
