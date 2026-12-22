#!/usr/bin/env python3
"""SOPS app-secret staging tests for the Fly app reconciler.

The suite builds the real reconciler with the pinned standalone
`sops-install-secrets`, a disposable age identity, real SOPS ciphertext, a stub
`flyctl`, and an in-process Machines API. No Fly account, token, or network
access is used.
"""

import http.server
import json
import os
from pathlib import Path
import re
import signal
import stat
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import urllib.parse

ROOT = Path(__file__).resolve().parents[2]
RECONCILE_SCRIPT = Path(
    os.environ.get(
        "FLY_APP_RECONCILE_NIX", ROOT / "flakes/fly/scripts/fly-app-reconcile.nix"
    )
)
TOKEN = "fly-app-sops-token-not-a-real-credential-52c1"
APP = "fly-alpha"
IMAGE = "registry.fly.io/fly-alpha:web"
MAX_LINE = 60 * 1024

APP_NAME = re.compile(r"^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$")

DEFAULT_VALUES = {
    "database_url": 'postgres://user:p@ss#frag?opts="quoted"',
    "api_token": 'token with "quotes" # not a comment',
    "spaced": "  leading and trailing  ",
    "multiline": 'first line\nsecond "quoted" # hash\nthird line\n',
    "empty": "",
}

DEFAULT_MAP = {
    "DATABASE_URL": "database_url",
    "API_TOKEN": "api_token",
    "SPACED": "spaced",
    "MULTILINE": "multiline",
    "EMPTY": "empty",
}

STUB_FLYCTL = r'''
import json
import os
from pathlib import Path
import sys
import time

APP = "fly-alpha"


def record(entry):
    with Path(os.environ["FLY_TEST_LOG"]).open("a", encoding="utf-8") as log:
        log.write(json.dumps(entry) + "\n")


token = os.environ.get("FLY_API_TOKEN", "")
args = sys.argv[1:]
common = {
    "args": args,
    "token_present": bool(token),
    "token_in_argv": any(token in argument for argument in args) if token else False,
}

if args[:2] == ["machine", "list"]:
    if "--app" not in args or args[args.index("--app") + 1] != APP:
        print("stub flyctl: unexpected machine list target", file=sys.stderr)
        raise SystemExit(64)
    record({"command": "machine-list", **common})
    sys.stdout.write(os.environ.get("FLY_TEST_MACHINES", "[]"))
    raise SystemExit(0)

if args[:2] == ["secrets", "import"]:
    rest = args[2:]
    if "--stage" not in rest or "--app" not in rest:
        print("stub flyctl: secrets import is missing --stage or --app", file=sys.stderr)
        raise SystemExit(64)
    if rest[rest.index("--app") + 1] != APP:
        print("stub flyctl: secrets import targeted the wrong app", file=sys.stderr)
        raise SystemExit(64)
    payload = sys.stdin.read()
    record({"command": "secrets-import", **common, "app": APP, "stdin": payload})
    gate = os.environ.get("FLY_TEST_IMPORT_GATE")
    if gate:
        Path(gate, "import.entered").write_text("", encoding="utf-8")
        release = Path(gate, "import.release")
        deadline = time.monotonic() + 30
        while not release.exists():
            if time.monotonic() > deadline:
                print("stub flyctl: import gate timed out", file=sys.stderr)
                raise SystemExit(70)
            time.sleep(0.02)
    if os.environ.get("FLY_TEST_STAGE_FAIL") == "1":
        print("simulated staging failure: " + payload, file=sys.stderr)
        raise SystemExit(int(os.environ.get("FLY_TEST_STAGE_STATUS", "9")))
    print("staged secrets")
    raise SystemExit(0)

if args[:1] == ["deploy"]:
    if "--app" not in args or args[args.index("--app") + 1] != APP:
        print("stub flyctl: deploy targeted the wrong app", file=sys.stderr)
        raise SystemExit(64)
    if "--config" not in args or "--image" not in args:
        print("stub flyctl: deploy is missing config or image", file=sys.stderr)
        raise SystemExit(64)
    config_path = args[args.index("--config") + 1]
    config = Path(config_path).read_text(encoding="utf-8")
    record(
        {
            "command": "deploy",
            **common,
            "app": APP,
            "config": config,
            "config_path": config_path,
            "config_mode": Path(config_path).stat().st_mode & 0o777,
            "image": args[args.index("--image") + 1],
        }
    )
    if os.environ.get("FLY_TEST_DEPLOY_FAIL") == "1":
        print("simulated deploy failure token=" + token)
        print("simulated deploy failure token=" + token, file=sys.stderr)
        raise SystemExit(int(os.environ.get("FLY_TEST_DEPLOY_STATUS", "7")))
    print("deploy accepted for " + APP)
    raise SystemExit(0)

print("stub flyctl: unexpected arguments " + repr(args), file=sys.stderr)
raise SystemExit(64)
'''


class StubMachinesAPI:
    def __init__(self):
        self.machines = {}
        self.requests = []
        self.lock = threading.Lock()
        api = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(self, format, *args):
                pass

            def reply(self, status, payload=None):
                body = b"" if payload is None else json.dumps(payload).encode("utf-8")
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def read_body(self):
                length = int(self.headers.get("Content-Length") or 0)
                return json.loads(self.rfile.read(length)) if length else None

            def do_GET(self):
                api.handle(self, "GET", None)

            def do_POST(self):
                api.handle(self, "POST", self.read_body())

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = "http://127.0.0.1:{}".format(self.server.server_port)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    def reset(self, machines):
        with self.lock:
            self.machines = {
                entry["id"]: {
                    "id": entry["id"],
                    "region": entry.get("region", "ord"),
                    "config": entry["config"],
                }
                for entry in machines
            }
            self.requests = []

    def close(self):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(timeout=5)

    def handle(self, handler, method, body):
        with self.lock:
            path = urllib.parse.urlparse(handler.path).path
            parts = [part for part in path.split("/") if part]
            machine_id = parts[4] if len(parts) > 4 else None
            self.requests.append(
                {"method": method, "path": path, "machine_id": machine_id, "body": body}
            )
            if parts[:4] != ["v1", "apps", APP, "machines"]:
                handler.reply(404, {"error": "unexpected path"})
                return
            if method == "GET" and machine_id is None:
                handler.reply(200, {"machines": list(self.machines.values())})
                return
            if method == "GET":
                machine = self.machines.get(machine_id)
                handler.reply(200 if machine else 404, machine or {"error": "missing"})
                return
            if method == "POST" and machine_id is None:
                created = "machine-created-{}".format(len(self.machines) + 1)
                machine = {
                    "id": created,
                    "region": (body or {}).get("region", "ord"),
                    "config": (body or {})["config"],
                }
                self.machines[created] = machine
                handler.reply(200, machine)
                return
            if method == "POST":
                machine = self.machines.get(machine_id)
                if machine is None:
                    handler.reply(404, {"error": "missing"})
                    return
                machine["config"] = (body or {})["config"]
                handler.reply(200, machine)
                return
            handler.reply(405, {"error": "method not allowed"})


def parse_secret_payload(payload):
    secrets = {}
    multiline = False
    parsed_key = ""
    parsed_value = []
    lines = payload.split("\n")
    if lines and lines[-1] == "":
        lines.pop()
    for line in lines:
        if line.endswith("\r"):
            line = line[:-1]
        if not multiline:
            if line.startswith("#") or not line.strip():
                continue
            key, separator, value = line.partition("=")
            if not separator:
                return None
            key = key.strip()
            value = value.lstrip(" ")
            before_comment, comment, _ = value.partition("#")
            if comment and before_comment.count('"') % 2 == 0:
                value = before_comment.rstrip(" ")
            if value.startswith('"""') and value.endswith('"""') and len(value) >= 6:
                secrets[key] = value[3:-3]
            elif value.startswith('"""'):
                multiline = True
                parsed_key = key
                parsed_value = [value[3:], "\n"]
            else:
                if len(value) >= 2 and value.startswith('"') and value.endswith('"'):
                    value = value[1:-1]
                elif len(value) >= 2 and value.startswith("'") and value.endswith("'"):
                    value = value[1:-1]
                secrets[key] = value
        elif line.endswith('"""'):
            parsed_value.append(line[:-3])
            secrets[parsed_key] = "".join(parsed_value)
            parsed_value = []
            parsed_key = ""
            multiline = False
        else:
            parsed_value.append(line + "\n")
    if multiline:
        return None
    return secrets


def seed_machine():
    return {
        "id": "machine-web",
        "region": "ord",
        "config": {
            "metadata": {"fly_app_module_key": "web"},
            "env": {"MACHINE_ROLE": "web"},
            "image": IMAGE,
        },
    }


@unittest.skipUnless(
    sys.platform.startswith("linux"),
    "sops-install-secrets honors the private XDG_RUNTIME_DIR only on Linux",
)
class FlySopsSecretsTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.temp = tempfile.TemporaryDirectory(prefix="fly-sops-test-")
        cls.root = Path(cls.temp.name)
        cls.package = cls._build_package()
        cls.interrupt_package = cls._build_interrupt_package()
        cls.tools = cls._build_tools()

    @classmethod
    def tearDownClass(cls):
        cls.temp.cleanup()

    @staticmethod
    def _run_nix(expression):
        result = subprocess.run(
            [
                "nix",
                "build",
                "--impure",
                "--no-link",
                "--print-out-paths",
                "--expr",
                expression,
            ],
            cwd=ROOT,
            capture_output=True,
            text=True,
        )
        if result.returncode != 0:
            raise AssertionError("nix build failed:\n" + result.stderr)
        return result.stdout.strip().splitlines()[-1]

    @classmethod
    def _build_package(cls):
        expression = f"""
          let
            flake = builtins.getFlake "path:{ROOT}";
            pkgs = import flake.inputs.nixpkgs {{ system = builtins.currentSystem; }};
            stubPy = pkgs.writeText "stub-flyctl.py" {json.dumps(STUB_FLYCTL)};
            stub = pkgs.writeShellScriptBin "flyctl" ''
              exec ${{pkgs.python3}}/bin/python3 "${{stubPy}}" "$@"
            '';
            sopsInstallSecrets =
              flake.inputs.sops-nix.packages.${{builtins.currentSystem}}.sops-install-secrets;
          in
          import {RECONCILE_SCRIPT} {{
            inherit pkgs sopsInstallSecrets;
            flyctl = stub;
          }}
        """
        return Path(cls._run_nix(expression)) / "bin/fly-app-reconcile"

    @classmethod
    def _build_interrupt_package(cls):
        installer = '''import json, os, pathlib, sys, time
manifest = json.loads(pathlib.Path(sys.argv[1]).read_text())
root = pathlib.Path(os.environ["XDG_RUNTIME_DIR"]) / "fly-secrets"
root.mkdir(mode=0o700)
for secret in manifest["secrets"]:
    path = root / secret["name"]
    path.write_text("mock-secret")
    path.chmod(0o400)
time.sleep(30)
'''
        expression = f"""
          let
            flake = builtins.getFlake "path:{ROOT}";
            pkgs = import flake.inputs.nixpkgs {{ system = builtins.currentSystem; }};
            stubPy = pkgs.writeText "stub-flyctl.py" {json.dumps(STUB_FLYCTL)};
            stub = pkgs.writeShellScriptBin "flyctl" ''
              exec ${{pkgs.python3}}/bin/python3 "${{stubPy}}" "$@"
            '';
            installerPy = pkgs.writeText "mock-sops-installer.py" {json.dumps(installer)};
            installer = pkgs.writeShellScriptBin "sops-install-secrets" ''
              exec ${{pkgs.python3}}/bin/python3 "${{installerPy}}" "$@"
            '';
          in
          import {RECONCILE_SCRIPT} {{ inherit pkgs; flyctl = stub; sopsInstallSecrets = installer; }}
        """
        return Path(cls._run_nix(expression)) / "bin/fly-app-reconcile"

    @classmethod
    def _build_tools(cls):
        expression = f"""
          let
            flake = builtins.getFlake "path:{ROOT}";
            pkgs = import flake.inputs.nixpkgs {{ system = builtins.currentSystem; }};
          in
          pkgs.buildEnv {{
            name = "fly-sops-test-tools";
            paths = [ pkgs.sops pkgs.age ];
          }}
        """
        return Path(cls._run_nix(expression))

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="fly-sops-runtime-")
        self.root = Path(self.temp.name)
        self.tmpdir = self.root / "tmp"
        self.tmpdir.mkdir()
        self.log = self.root / "flyctl.jsonl"
        self.spec = self.root / "spec.json"
        self.images = self.root / "images.json"
        self.age_key = self.root / "age-key.txt"
        result = subprocess.run(
            [str(self.tools / "bin/age-keygen"), "-o", str(self.age_key)],
            capture_output=True,
            text=True,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.age_key.chmod(0o600)
        self.recipient = subprocess.run(
            [str(self.tools / "bin/age-keygen"), "-y", str(self.age_key)],
            capture_output=True,
            text=True,
            check=True,
        ).stdout.strip()
        self.original = self._encrypt("original.yaml", DEFAULT_VALUES)
        rotated = dict(DEFAULT_VALUES)
        rotated["database_url"] = "postgres://user:rotated#frag"
        self.rotated = self._encrypt("rotated.yaml", rotated)
        self.machine = seed_machine()
        self.api = StubMachinesAPI()
        self.api.reset([self.machine])

    def tearDown(self):
        self.api.close()
        self.temp.cleanup()

    def _encrypt(self, name, values):
        plain = self.root / (name + ".plain.yaml")
        plain.write_text(
            "".join(
                "{}: {}\n".format(key, json.dumps(value))
                for key, value in sorted(values.items())
            ),
            encoding="utf-8",
        )
        result = subprocess.run(
            [
                str(self.tools / "bin/sops"),
                "--encrypt",
                "--age",
                self.recipient,
                "--input-type",
                "yaml",
                "--output-type",
                "yaml",
                str(plain),
            ],
            cwd=self.root,
            capture_output=True,
            env={
                key: value
                for key, value in os.environ.items()
                if key != "SOPS_AGE_KEY_FILE"
            },
        )
        self.assertEqual(
            result.returncode,
            0,
            result.stderr.decode("utf-8", "replace"),
        )
        path = self.root / name
        path.write_bytes(result.stdout)
        return path

    def _spec(self, ciphertext, key_map=None, settings=None, machines=None):
        document = {
            "name": APP,
            "settings": settings or {"primary_region": "ord"},
            "machines": machines
            or {
                "web": {
                    "config": {
                        "metadata": {"fly_app_module_key": "web"},
                        "env": {"MACHINE_ROLE": "web"},
                    },
                    "image": {"existingImage": IMAGE},
                }
            },
            "sops": {
                "defaultSopsFile": str(ciphertext),
                "secrets": key_map or dict(DEFAULT_MAP),
            },
        }
        return document

    def _images_payload(self):
        return {
            "app": APP,
            "machines": {
                "web": {
                    "image": {
                        "kind": "existingImage",
                        "source": IMAGE,
                        "reference": IMAGE,
                        "digest": None,
                        "published": False,
                    }
                }
            },
        }

    def _environment(self, **overrides):
        env = os.environ.copy()
        env.pop("FLY_API_TOKEN", None)
        env.update(
            {
                "TMPDIR": str(self.tmpdir),
                "FLY_TEST_LOG": str(self.log),
                "FLY_TEST_MACHINES": json.dumps([self.machine]),
                "FLY_MACHINES_API": self.api.url,
                "FLY_API_TOKEN": TOKEN,
                "FLY_APP_SOPS_AGE_KEY_FILE": str(self.age_key),
            }
        )
        for key, value in overrides.items():
            if value is None:
                env.pop(key, None)
            else:
                env[key] = value
        return env

    def _invoke(self, spec, **overrides):
        self.spec.write_text(json.dumps(spec), encoding="utf-8")
        self.images.write_text(json.dumps(self._images_payload()), encoding="utf-8")
        return subprocess.run(
            [
                str(self.package),
                "--spec",
                str(self.spec),
                "--images",
                str(self.images),
            ],
            env=self._environment(**overrides),
            capture_output=True,
            text=True,
            check=False,
        )

    def _entries(self):
        if not self.log.exists():
            return []
        return [
            json.loads(line)
            for line in self.log.read_text(encoding="utf-8").splitlines()
            if line.strip()
        ]

    def _entries_for(self, command):
        return [entry for entry in self._entries() if entry["command"] == command]

    def _assert_no_plaintext(self, text, values, label):
        for name, value in values.items():
            if value:
                self.assertNotIn(value, text, label + " leaked " + name)

    def _assert_runtime_cleaned(self):
        self.assertEqual(list(self.tmpdir.iterdir()), [])
        self.assertEqual(list(self.tmpdir.glob("fly-app-reconcile.*")), [])

    def test_signal_during_sops_materialization_cleans_private_runtime(self):
        self.spec.write_text(json.dumps(self._spec(self.original)), encoding="utf-8")
        self.images.write_text(json.dumps(self._images_payload()), encoding="utf-8")
        process = subprocess.Popen(
            [str(self.interrupt_package), "--spec", str(self.spec), "--images", str(self.images)],
            env=self._environment(), stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
        )
        secret = None
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            matches = list(self.tmpdir.glob("fly-app-reconcile.*/sops-runtime/fly-secrets/*"))
            if matches:
                secret = matches[0]
                break
            if process.poll() is not None:
                break
            time.sleep(0.01)
        if secret is None:
            process.kill()
            self.fail("mock SOPS did not materialize a secret")
        process.send_signal(signal.SIGTERM)
        stdout, stderr = process.communicate(timeout=10)
        self.assertEqual(process.returncode, 143, stderr)
        self.assertFalse(secret.exists())
        self._assert_runtime_cleaned()

    def test_stages_every_declared_value_before_deploy_and_cleans_up(self):
        result = self._invoke(self._spec(self.original))
        self.assertEqual(result.returncode, 0, result.stderr)

        commands = [entry["command"] for entry in self._entries()]
        self.assertIn("secrets-import", commands)
        self.assertIn("deploy", commands)
        self.assertLess(commands.index("secrets-import"), commands.index("deploy"))

        imports = self._entries_for("secrets-import")
        self.assertEqual(len(imports), 1, imports)
        imported = imports[0]
        self.assertEqual(imported["app"], APP)
        self.assertTrue(imported["token_present"])
        self.assertFalse(imported["token_in_argv"])
        self.assertIn("--stage", imported["args"])
        parsed = parse_secret_payload(imported["stdin"])
        self.assertEqual(
            parsed,
            {name: DEFAULT_VALUES[key] for name, key in DEFAULT_MAP.items()},
        )
        self.assertNotIn(TOKEN, imported["stdin"])

        deploys = self._entries_for("deploy")
        self.assertEqual(len(deploys), 1, deploys)
        self.assertEqual(deploys[0]["app"], APP)
        self.assertEqual(deploys[0]["image"], IMAGE)
        self.assertFalse(deploys[0]["token_in_argv"])
        for value in DEFAULT_VALUES.values():
            if value:
                self.assertNotIn(value, deploys[0]["config"])
                self.assertNotIn(value, result.stdout)
                self.assertNotIn(value, result.stderr)

        self.assertNotIn(TOKEN, result.stdout + result.stderr)
        self._assert_no_plaintext(
            self.spec.read_text(encoding="utf-8"), DEFAULT_VALUES, "spec"
        )
        self.assertIn("staged 5 declared secrets", result.stderr)
        self._assert_runtime_cleaned()
        self.assertTrue(self.age_key.is_file())

    def test_rotation_stages_new_values_without_unsetting_other_names(self):
        first = self._invoke(self._spec(self.original))
        self.assertEqual(first.returncode, 0, first.stderr)
        second = self._invoke(self._spec(self.rotated))
        self.assertEqual(second.returncode, 0, second.stderr)

        imports = self._entries_for("secrets-import")
        self.assertEqual(len(imports), 2)
        rotated = parse_secret_payload(imports[1]["stdin"])
        self.assertIsNotNone(rotated)
        assert rotated is not None
        self.assertEqual(rotated["DATABASE_URL"], "postgres://user:rotated#frag")
        self.assertEqual(rotated["API_TOKEN"], DEFAULT_VALUES["api_token"])
        self.assertEqual(set(rotated), set(DEFAULT_MAP))
        self.assertNotIn("secrets-unset", [entry["command"] for entry in self._entries()])
        self.assertNotIn(DEFAULT_VALUES["database_url"], imports[1]["stdin"])
        self.assertEqual(len(self._entries_for("deploy")), 2)
        self._assert_runtime_cleaned()

    def test_missing_or_unprotected_age_key_stops_before_staging(self):
        spec = self._spec(self.original)
        missing = self._invoke(spec, FLY_APP_SOPS_AGE_KEY_FILE=None)
        self.assertNotEqual(missing.returncode, 0)
        self.assertIn("FLY_APP_SOPS_AGE_KEY_FILE is required", missing.stderr)

        self.age_key.chmod(0o644)
        try:
            unprotected = self._invoke(spec)
        finally:
            self.age_key.chmod(0o600)
        self.assertNotEqual(unprotected.returncode, 0)
        self.assertIn("must not be accessible by group or others", unprotected.stderr)

        symlink = self.root / "age-key-link.txt"
        symlink.symlink_to(self.age_key)
        linked = self._invoke(spec, FLY_APP_SOPS_AGE_KEY_FILE=str(symlink))
        self.assertNotEqual(linked.returncode, 0)
        self.assertIn("must be a regular file", linked.stderr)

        self.assertEqual(self._entries_for("secrets-import"), [])
        self.assertEqual(self._entries_for("deploy"), [])
        self._assert_runtime_cleaned()

    def test_staging_failure_stops_deploy_and_redacts_values(self):
        result = self._invoke(self._spec(self.original), FLY_TEST_STAGE_FAIL="1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Deployment stopped before flyctl deploy", result.stderr)
        self.assertIn("[REDACTED]", result.stderr)
        self.assertNotIn("fly-app-reconcile: deployed app", result.stderr)
        self.assertEqual(self._entries_for("deploy"), [])
        self._assert_no_plaintext(result.stdout + result.stderr, DEFAULT_VALUES, "staging")
        self._assert_runtime_cleaned()

    def test_later_deploy_failure_reports_incomplete_rollout_without_rollback(self):
        result = self._invoke(self._spec(self.original), FLY_TEST_DEPLOY_FAIL="1")
        self.assertEqual(result.returncode, 7, result.stderr)
        self.assertIn("staged 5 declared secrets", result.stderr)
        self.assertIn("rollout is incomplete", result.stderr)
        self.assertIn("no rollback was attempted", result.stderr)
        self.assertNotIn("fly-app-reconcile: deployed app", result.stderr)
        self.assertEqual(len(self._entries_for("secrets-import")), 1)
        self.assertEqual(len(self._entries_for("deploy")), 1)
        self._assert_no_plaintext(result.stdout + result.stderr, DEFAULT_VALUES, "deploy")
        self._assert_runtime_cleaned()

    def test_unsupported_or_oversized_values_stop_before_import(self):
        cases = {
            "carriage-return": "line\rreturn",
            "unsafe-hash": 'value with "quote# comment',
            "oversized": "x" * (MAX_LINE + 1),
        }
        for name, value in cases.items():
            with self.subTest(case=name):
                self.log.unlink(missing_ok=True)
                ciphertext = self._encrypt(
                    "unsupported-" + name + ".yaml", {"secret": value}
                )
                result = self._invoke(
                    self._spec(ciphertext, key_map={"SECRET": "secret"})
                )
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(self._entries_for("secrets-import"), [])
                self.assertEqual(self._entries_for("deploy"), [])
                self.assertNotIn(value, result.stdout + result.stderr)
                self._assert_runtime_cleaned()

    def test_runtime_plaintext_overlap_fails_before_fly_calls(self):
        spec = self._spec(
            self.original,
            settings={
                "primary_region": "ord",
                "env": {"DATABASE_URL": "plaintext-wins"},
            },
        )
        result = self._invoke(spec)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("overlaps the plaintext environment value at settings.env", result.stderr)
        self.assertEqual(self._entries(), [])
        self._assert_runtime_cleaned()

    def test_missing_key_or_file_fails_before_import(self):
        missing_key = self._invoke(
            self._spec(self.original, key_map={"MISSING": "missing"})
        )
        self.assertNotEqual(missing_key.returncode, 0)
        self.assertIn("SOPS secret materialization failed", missing_key.stderr)
        self.assertEqual(self._entries_for("secrets-import"), [])
        self.assertEqual(self._entries_for("deploy"), [])

        missing_file = self._invoke(
            self._spec(self.root / "absent.yaml")
        )
        self.assertNotEqual(missing_file.returncode, 0)
        self.assertIn("encrypted SOPS file is not readable", missing_file.stderr)
        self.assertEqual(self._entries_for("secrets-import"), [])
        self.assertEqual(self._entries_for("deploy"), [])
        self._assert_runtime_cleaned()

    def test_interruption_cleans_the_private_runtime_directory(self):
        gate = self.root / "gate"
        gate.mkdir()
        self.spec.write_text(json.dumps(self._spec(self.original)), encoding="utf-8")
        self.images.write_text(json.dumps(self._images_payload()), encoding="utf-8")
        process = subprocess.Popen(
            [
                str(self.package),
                "--spec",
                str(self.spec),
                "--images",
                str(self.images),
            ],
            env=self._environment(FLY_TEST_IMPORT_GATE=str(gate)),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        deadline = time.monotonic() + 60
        while not (gate / "import.entered").exists():
            if time.monotonic() > deadline:
                process.kill()
                self.fail("timed out waiting for the import gate")
            time.sleep(0.02)
        process.send_signal(signal.SIGTERM)
        stdout, stderr = process.communicate(timeout=30)
        self.assertEqual(process.returncode, 143, stderr)
        self.assertNotIn(TOKEN, stdout + stderr)
        self._assert_no_plaintext(stdout + stderr, DEFAULT_VALUES, "interruption")
        self._assert_runtime_cleaned()


if __name__ == "__main__":
    unittest.main()
