#!/usr/bin/env python3
"""Tests for the connected validation-worker Nixtest staging tool.

The unit tests drive ``scripts/nixtest-stage-inputs.py`` with synthetic locks
and a fake ``nix`` executable, so they are offline and store-free.

The integration class runs only when ``NIXTEST_STAGING_INTEGRATION=1``. It
builds a separate chroot store (``local?root=...``) that contains only the
task 2.3 deployment prewarm source list plus the realized focused check and
app outputs, and never the locked Nixtest source. Non-test metadata and a
NixOS host drvPath evaluation run there with a cold fetcher cache and network
denied; the focused check fails offline before the test source is staged and
passes after ``stage_source`` copies the locked source into that store. The
staged source narHash is compared with the lock, and the same offline check
proves the path is load-bearing: a no-op ``stage_source`` leaves the source
absent and the check evaluation cannot resolve its input.

Darwin cannot build derivations in a diverted chroot store ("building using a
diverted store is not supported on this platform"), so the isolated proof
stages the locked source with the real ``stage_source`` and copies the
already-realized check/app output closures from the connected store with
``nix copy``. The connected-store test still runs the pilot app and proves the
shared worker flow end to end.
"""

import contextlib
import importlib.util
import io
import json
import os
import pathlib
import platform
import re
import shutil
import subprocess
import tempfile
import unittest
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parents[1]
SCRIPT = REPO / "scripts" / "nixtest-stage-inputs.py"

SYSTEM = "aarch64-darwin"
AREA = "home-base"
CHECK = "nixtest-tailscale-serve"
APP = "nixtest-eval-tailscale-serve"

ROOT_IDENTITY = {
    "type": "gitlab",
    "owner": "TECHNOFAB",
    "repo": "nixtest",
    "rev": "1" * 40,
    "dir": "lib",
    "narHash": "sha256-" + "A" * 43 + "=",
}
UPDATED_IDENTITY = {
    "type": "gitlab",
    "owner": "TECHNOFAB",
    "repo": "nixtest",
    "rev": "2" * 40,
    "dir": "lib",
    "narHash": "sha256-" + "B" * 43 + "=",
}

FAKE_SOURCE = "/nix/store/" + "a" * 32 + "-source"
FAKE_CHECK = "/nix/store/" + "b" * 32 + "-nixtest-contract"
FAKE_APP = "/nix/store/" + "c" * 32 + "-nixtest-eval-tailscale-serve"
FAKE_REVISION = "sha256-" + "R" * 43 + "="

FAKE_NIX = """#!/usr/bin/env bash
set -euo pipefail
printf '%s\\n' "$*" >> "$FAKE_NIX_LOG"
if [[ "$1" == "--store" ]]; then
  shift 2
fi
case "$1" in
  flake)
    if [[ "$2" == "metadata" ]]; then
      printf '{"locked":{"narHash":"%s"}}\\n' "$FAKE_NIX_REVISION"
    else
      printf '{"path":"%s"}\\n' "$FAKE_NIX_SOURCE"
    fi
    ;;
  eval)
    printf '%s\\n' "$FAKE_NIX_APP_PROGRAM"
    ;;
  path-info)
    exit 0
    ;;
  build)
    if [[ "$*" == *"#checks."* ]]; then
      printf '%s\\n' "$FAKE_NIX_CHECK_OUTPUT"
    else
      printf '%s\\n' "$FAKE_NIX_APP_PROGRAM"
    fi
    ;;
  *)
    printf 'unexpected nix invocation: %s\\n' "$*" >&2
    exit 9
    ;;
esac
"""


def load_module():
    spec = importlib.util.spec_from_file_location("nixtest_stage_inputs", SCRIPT)
    if spec is None or spec.loader is None:
        raise AssertionError("cannot load %s" % SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def prewarm_expression(repo):
    """Nix expression for the deployment prewarm source list.

    Evaluates the fabro-vm area's recursive input walk against the repository's
    own input graph, which is the list the deployment target roots in its
    store. Reading it here keeps the proof independent of any host output.
    """
    return (
        f'let root = builtins.getFlake "path:{repo}"; '
        f"in (import {repo}/flakes/fabro-vm/scripts/fabro-flake-inputs.nix) "
        "{ inputs = root.inputs; rootOutPath = root.outPath; }"
    )


def host_expression(repo):
    """Nix expression for a NixOS host drvPath built from the retained module.

    The proof needs a full NixOS system evaluation that resolves offline from
    the deployment prewarm alone. It must not depend on which hosts the flake
    instantiates: the builder guest instantiations are being removed, and the
    personal Darwin host pulls import-from-derivation through its desktop
    modules, which cannot build in a diverted store. Evaluating the retained
    `configurations/linux-builder` module against the flake's own locked
    inputs keeps the same subject under test -- a real NixOS host derivation --
    while staying evaluable on both runners.
    """
    return (
        f'let flake = builtins.getFlake "path:{repo}"; inputs = flake.inputs; '
        "in (inputs.nixpkgs.lib.nixosSystem {"
        ' system = "aarch64-linux";'
        " specialArgs = { inherit inputs; };"
        " modules = ["
        " inputs.nixos-lima.nixosModules.lima"
        " inputs.sops-nix.nixosModules.default"
        f' "{repo}/configurations/linux-builder"'
        " ]; }).config.system.build.toplevel.drvPath"
    )


def write_lock(path, identity, node_name="nixtest"):
    path.parent.mkdir(parents=True, exist_ok=True)
    payload = {
        "nodes": {node_name: {"locked": identity}},
        "root": "root",
        "version": 7,
    }
    path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")


def snapshot(root):
    return {
        str(path.relative_to(root)): path.read_bytes()
        for path in sorted(root.rglob("*"))
        if path.is_file()
    }


class StagingTestBase(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.module = load_module()

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.base = pathlib.Path(self.temp.name)
        self.repo = self.base / "repo"
        self.repo.mkdir()
        self.cache = self.base / "cache"
        self.bin_dir = self.base / "bin"
        self.bin_dir.mkdir()
        self.fake_nix = self.bin_dir / "nix"
        self.fake_nix.write_text(FAKE_NIX, encoding="utf-8")
        self.fake_nix.chmod(0o755)
        self.log = self.base / "nix-args.log"
        environment = mock.patch.dict(
            os.environ,
            {
                "FAKE_NIX_LOG": str(self.log),
                "FAKE_NIX_SOURCE": FAKE_SOURCE,
                "FAKE_NIX_CHECK_OUTPUT": FAKE_CHECK,
                "FAKE_NIX_APP_PROGRAM": FAKE_APP,
                "FAKE_NIX_REVISION": FAKE_REVISION,
            },
        )
        environment.start()
        self.addCleanup(environment.stop)
        self.locks = {
            "root": self.repo / "flake.lock",
            "homeBase": self.repo / "flakes" / "home-base" / "flake.lock",
        }
        self.write_repo()

    def write_repo(self, root_identity=None, home_base_identity=None):
        write_lock(self.locks["root"], root_identity or ROOT_IDENTITY)
        write_lock(
            self.locks["homeBase"],
            home_base_identity or root_identity or ROOT_IDENTITY,
        )

    def stage(self, **kwargs):
        options = {
            "root": self.repo,
            "system": SYSTEM,
            "cache_dir": self.cache,
            "nix_bin": str(self.fake_nix),
        }
        options.update(kwargs)
        env = {
            "FAKE_NIX_LOG": str(self.log),
            "FAKE_NIX_SOURCE": FAKE_SOURCE,
            "FAKE_NIX_CHECK_OUTPUT": FAKE_CHECK,
            "FAKE_NIX_APP_PROGRAM": FAKE_APP,
            "FAKE_NIX_REVISION": FAKE_REVISION,
        }
        with mock.patch.dict(os.environ, env):
            with mock.patch.object(
                self.module, "path_exists", lambda path: path in self.existing()
            ):
                return self.module.stage(**options)

    def existing(self):
        return {FAKE_SOURCE, FAKE_CHECK, FAKE_APP}

    def nix_calls(self):
        return [
            line.strip()
            for line in self.log.read_text(encoding="utf-8").splitlines()
            if line.strip()
        ]

    def manifest_path(self, root_identity=None, home_base_identity=None):
        identity = root_identity or ROOT_IDENTITY
        home_base = home_base_identity or identity
        key = self.module.cache_key(SYSTEM, identity, home_base)
        return self.cache / key / "manifest.json"

    def cli(self, argv):
        stdout = io.StringIO()
        stderr = io.StringIO()
        with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
            status = self.module.main(argv)
        return status, stdout.getvalue(), stderr.getvalue()

    def check_cli(self, cache=None):
        return self.cli(
            [
                "check",
                "--root",
                str(self.repo),
                "--system",
                SYSTEM,
                "--cache-dir",
                str(cache or self.cache),
                "--nix-bin",
                str(self.fake_nix),
            ]
        )


class StageManifestTests(StagingTestBase):
    def test_stage_writes_the_exact_key_identity_and_paths(self):
        manifest = self.stage()
        path = self.manifest_path()
        self.assertTrue(path.is_file())
        payload = json.loads(path.read_text(encoding="utf-8"))
        self.assertEqual(manifest, payload)
        expected_key = self.module.cache_key(
            SYSTEM, ROOT_IDENTITY, ROOT_IDENTITY
        )
        self.assertEqual(payload["schemaVersion"], 2)
        self.assertEqual(payload["system"], SYSTEM)
        self.assertEqual(payload["area"], AREA)
        self.assertEqual(payload["check"], CHECK)
        self.assertEqual(payload["app"], APP)
        self.assertEqual(payload["sourceRevision"], FAKE_REVISION)
        self.assertEqual(payload["cacheKey"], expected_key)
        self.assertTrue(expected_key.startswith(SYSTEM + "-nixtest-"))
        self.assertIn(ROOT_IDENTITY["rev"][:12], expected_key)
        self.assertEqual(payload["rootIdentity"], ROOT_IDENTITY)
        self.assertEqual(payload["homeBaseIdentity"], ROOT_IDENTITY)
        self.assertEqual(payload["sourcePath"], FAKE_SOURCE)
        self.assertEqual(payload["checkOutputPath"], FAKE_CHECK)
        self.assertEqual(payload["appProgramPath"], FAKE_APP)
        self.assertEqual(
            sorted(payload["requiredPaths"]),
            sorted([FAKE_SOURCE, FAKE_CHECK, FAKE_APP]),
        )
        self.assertRegex(
            payload["timestamp"], r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$"
        )

    def test_cache_key_changes_with_system_and_both_lock_identities(self):
        same = self.module.cache_key(SYSTEM, ROOT_IDENTITY, ROOT_IDENTITY)
        other_system = self.module.cache_key(
            "aarch64-linux", ROOT_IDENTITY, ROOT_IDENTITY
        )
        other_home_base = self.module.cache_key(
            SYSTEM, ROOT_IDENTITY, UPDATED_IDENTITY
        )
        self.assertNotEqual(same, other_system)
        self.assertNotEqual(same, other_home_base)

    def test_stage_refuses_disagreeing_root_and_home_base_identities(self):
        self.write_repo(home_base_identity=UPDATED_IDENTITY)
        with self.assertRaises(self.module.StageError) as caught:
            self.stage()
        message = str(caught.exception)
        self.assertIn("disagree", message)
        self.assertIn(ROOT_IDENTITY["rev"], message)
        self.assertIn(UPDATED_IDENTITY["rev"], message)
        self.assertFalse(self.manifest_path().exists())

    def test_stage_refuses_a_missing_identity(self):
        self.locks["root"].write_text(
            json.dumps({"nodes": {}, "root": "root", "version": 7}) + "\n",
            encoding="utf-8",
        )
        with self.assertRaises(self.module.StageError) as caught:
            self.stage()
        self.assertIn("nixtest", str(caught.exception))
        self.assertIn("root", str(caught.exception))

    def test_stage_refuses_an_incomplete_identity(self):
        incomplete = dict(ROOT_IDENTITY)
        del incomplete["narHash"]
        self.write_repo(root_identity=incomplete)
        with self.assertRaises(self.module.StageError) as caught:
            self.stage()
        self.assertIn("narHash", str(caught.exception))

    def test_stage_refuses_a_path_typed_source(self):
        path_identity = dict(ROOT_IDENTITY, type="path")
        self.write_repo(root_identity=path_identity)
        with self.assertRaises(self.module.StageError) as caught:
            self.stage()
        self.assertIn("immutable", str(caught.exception))

    def test_stage_uses_no_write_lock_file_and_leaves_locks_unchanged(self):
        before = snapshot(self.repo)
        self.stage()
        calls = self.nix_calls()
        self.assertEqual(len(calls), 5, calls)
        for call in calls:
            self.assertIn("--no-write-lock-file", call)
        self.assertEqual(snapshot(self.repo), before)

    def test_stage_does_not_touch_the_checkout_cache_or_manifest(self):
        before = snapshot(self.repo)
        self.stage()
        self.assertEqual(snapshot(self.repo), before)
        self.assertFalse(str(self.manifest_path()).startswith(str(self.repo)))

    def test_offline_flag_propagates_to_every_nested_nix_command(self):
        self.stage(offline=True)
        calls = self.nix_calls()
        self.assertEqual(len(calls), 5, calls)
        for call in calls:
            self.assertIn("--offline", call)

    def test_store_flag_targets_every_write_command(self):
        store = "local?root=" + str(self.base / "store")
        with mock.patch.object(self.module, "path_exists", lambda path: True):
            self.stage(store=store)
        calls = self.nix_calls()
        archive_calls = [call for call in calls if call.startswith("flake archive")]
        build_calls = [
            call
            for call in calls
            if re.search(r" (build|eval) ", " " + call + " ")
        ]
        self.assertEqual(len(archive_calls), 1, calls)
        self.assertNotIn("--store", archive_calls[0])
        self.assertIn("--to " + store, archive_calls[0])
        self.assertEqual(len(build_calls), 3, calls)
        for call in build_calls:
            self.assertIn("--store " + store, call)

    def test_default_cache_dir_is_outside_the_repository(self):
        xdg = self.base / "xdg"
        with mock.patch.dict(os.environ, {"XDG_CACHE_HOME": str(xdg)}):
            manifest = self.stage(cache_dir=None)
        path = xdg / "nixtest-stage" / manifest["cacheKey"] / "manifest.json"
        self.assertTrue(path.is_file())
        self.assertFalse(str(path).startswith(str(self.repo)))

    def test_cache_dir_inside_the_repository_is_rejected(self):
        with self.assertRaises(self.module.StageError) as caught:
            self.stage(cache_dir=self.repo / "worker-cache")
        self.assertIn("inside the repository", str(caught.exception))
        self.assertFalse((self.repo / "worker-cache").exists())

    def test_stage_reports_a_named_failure_when_nix_fails(self):
        broken = self.bin_dir / "broken-nix"
        broken.write_text(
            "#!/usr/bin/env bash\nprintf 'nix exploded\\n' >&2\nexit 3\n",
            encoding="utf-8",
        )
        broken.chmod(0o755)
        with self.assertRaises(self.module.StageError) as caught:
            self.stage(nix_bin=str(broken))
        message = str(caught.exception)
        self.assertIn("nix flake metadata", message)
        self.assertIn("nix exploded", message)


class PreflightTests(StagingTestBase):
    def test_missing_manifest_fails_preflight_with_system_and_identity(self):
        status, _, stderr = self.check_cli()
        self.assertNotEqual(status, 0)
        self.assertIn("missing staged input", stderr)
        self.assertIn(SYSTEM, stderr)
        self.assertIn(ROOT_IDENTITY["rev"], stderr)
        self.assertIn(ROOT_IDENTITY["narHash"], stderr)
        self.assertNotIn("Traceback", stderr)

    def test_stale_lock_identity_fails_preflight(self):
        self.stage()
        self.write_repo(root_identity=UPDATED_IDENTITY)
        status, _, stderr = self.check_cli()
        self.assertNotEqual(status, 0)
        self.assertIn("stale staged input", stderr)
        self.assertIn(SYSTEM, stderr)
        self.assertIn(UPDATED_IDENTITY["rev"], stderr)
        self.assertIn(ROOT_IDENTITY["rev"], stderr)
        self.assertNotIn("Traceback", stderr)

    def test_manifest_at_expected_key_with_mismatched_identity_is_stale(self):
        manifest = self.stage()
        path = self.manifest_path()
        manifest["rootIdentity"] = UPDATED_IDENTITY
        path.write_text(json.dumps(manifest) + "\n", encoding="utf-8")
        status, _, stderr = self.check_cli()
        self.assertNotEqual(status, 0)
        self.assertIn("stale staged input", stderr)
        self.assertIn(SYSTEM, stderr)

    def test_manifest_from_another_area_check_or_app_is_stale(self):
        manifest = self.stage()
        path = self.manifest_path()
        for field, value in (
            ("area", "other-area"),
            ("check", "other-check"),
            ("app", "other-app"),
        ):
            with self.subTest(field=field):
                changed = dict(manifest)
                changed[field] = value
                path.write_text(json.dumps(changed) + "\n", encoding="utf-8")
                status, _, stderr = self.check_cli()
                self.assertNotEqual(status, 0)
                self.assertIn("stale staged input", stderr)
                self.assertIn(field, stderr)
                self.assertIn(value, stderr)

    def test_manifest_from_another_working_tree_is_stale(self):
        manifest = self.stage()
        path = self.manifest_path()
        manifest["sourceRevision"] = "sha256-" + "Z" * 43 + "="
        path.write_text(json.dumps(manifest) + "\n", encoding="utf-8")
        status, _, stderr = self.check_cli()
        self.assertNotEqual(status, 0)
        self.assertIn("stale staged input", stderr)
        self.assertIn("source revision", stderr)
        self.assertIn(FAKE_REVISION, stderr)

    def test_preflight_can_target_a_separate_store(self):
        self.stage()
        seen = []

        def fake_run(command, **kwargs):
            seen.append(command)
            stdout = json.dumps({"locked": {"narHash": FAKE_REVISION}})
            return subprocess.CompletedProcess(command, 0, stdout, "")

        with mock.patch.object(self.module.subprocess, "run", side_effect=fake_run):
            self.module.check(
                self.repo,
                SYSTEM,
                self.cache,
                nix_bin="nix",
                store="local?root=/tmp/isolated",
            )
        path_info = [command for command in seen if "path-info" in command]
        self.assertTrue(path_info)
        for command in path_info:
            self.assertIn("--store", command)
            self.assertIn("local?root=/tmp/isolated", command)

    def test_malformed_manifest_fails_preflight(self):
        path = self.manifest_path()
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("{not json\n", encoding="utf-8")
        status, _, stderr = self.check_cli()
        self.assertNotEqual(status, 0)
        self.assertIn("malformed staged input manifest", stderr)
        self.assertNotIn("Traceback", stderr)

    def test_manifest_with_a_missing_path_fails_preflight(self):
        self.stage()
        with mock.patch.object(
            self.module, "path_exists", lambda path: path != FAKE_CHECK
        ):
            status, _, stderr = self.check_cli()
        self.assertNotEqual(status, 0)
        self.assertIn("missing", stderr)
        self.assertIn(FAKE_CHECK, stderr)
        self.assertIn(SYSTEM, stderr)

    def test_valid_manifest_passes_preflight(self):
        self.stage()
        with mock.patch.object(
            self.module, "path_exists", lambda path: path in self.existing()
        ):
            status, stdout, stderr = self.check_cli()
        self.assertEqual(status, 0, stderr)
        self.assertIn("verified", stdout)
        self.assertIn(SYSTEM, stdout)

    def test_check_function_returns_the_staged_manifest(self):
        manifest = self.stage()
        with mock.patch.object(
            self.module, "path_exists", lambda path: path in self.existing()
        ):
            loaded = self.module.check(
                self.repo,
                SYSTEM,
                self.cache,
                nix_bin=str(self.fake_nix),
            )
        self.assertEqual(loaded, manifest)


class HelpersTests(StagingTestBase):
    def test_store_path_guard_requires_an_existing_store_leaf(self):
        self.assertTrue(self.module.is_store_path(FAKE_SOURCE))
        self.assertFalse(self.module.is_store_path("/tmp/not-a-store-path"))
        self.assertFalse(self.module.is_store_path("/nix/store/foo/bar"))
        self.assertFalse(self.module.is_store_path(None))

    def test_lock_identity_uses_the_locked_node_not_the_original(self):
        identity = self.module.lock_identity(
            self.repo, "flake.lock", "root"
        )
        self.assertEqual(identity, ROOT_IDENTITY)


def current_system(nix):
    result = subprocess.run(
        [nix, "eval", "--raw", "--impure", "--expr", "builtins.currentSystem"],
        capture_output=True,
        text=True,
        timeout=300,
    )
    if result.returncode != 0:
        raise unittest.SkipTest("cannot read builtins.currentSystem: %s" % result.stderr)
    return result.stdout.strip()


def host_system():
    machine = platform.machine()
    if platform.system() == "Darwin":
        return "aarch64-darwin" if machine in ("arm64", "aarch64") else "x86_64-darwin"
    if platform.system() == "Linux":
        return "aarch64-linux" if machine in ("aarch64", "arm64") else "x86_64-linux"
    return "unknown"


def network_isolation_prefix():
    """Return a command prefix that denies network access, or a fallback name."""
    if platform.system() == "Darwin" and shutil.which("sandbox-exec"):
        return (
            [
                "sandbox-exec",
                "-p",
                "(version 1)(allow default)(deny network*)",
            ],
            "sandbox-exec deny network",
        )
    unshare = shutil.which("unshare")
    if unshare:
        for flags in (["-n"], ["-Urn"]):
            probe = subprocess.run(
                [unshare] + flags + ["true"],
                capture_output=True,
                text=True,
            )
            if probe.returncode == 0:
                return ([unshare] + flags, "unshare %s" % " ".join(flags))
    return ([], "cold XDG_CACHE_HOME + --offline only")


def remove_store(path):
    """Best-effort removal of a chroot store with read-only path permissions."""
    def force(func, target, _error):
        for candidate in (os.path.dirname(target), target):
            try:
                os.chmod(candidate, 0o700)
            except OSError:
                pass
        try:
            func(target)
        except OSError:
            pass

    shutil.rmtree(path, onerror=force)


class IsolatedStore:
    """A chroot Nix store separate from the connected worker store."""

    def __init__(self, root, nix):
        self.root = pathlib.Path(root).resolve()
        self.root.mkdir(parents=True, exist_ok=True)
        self.uri = "local?root=%s" % self.root
        self.nix = nix
        self.fetch_cache = self.root / "fetch-cache"
        self.network_prefix = []

    def copy(self, paths, timeout=3600):
        result = subprocess.run(
            [self.nix, "copy", "--to", self.uri, "--no-check-sigs"]
            + list(paths),
            capture_output=True,
            text=True,
            timeout=timeout,
        )
        if result.returncode != 0:
            raise AssertionError("nix copy failed: %s" % result.stderr[-4000:])
        return result

    def run(
        self,
        args,
        timeout=1800,
        isolate_network=True,
        cold_cache=True,
        env=None,
    ):
        command = [self.nix, "--store", self.uri] + list(args)
        if isolate_network and self.network_prefix:
            command = self.network_prefix + command
        environment = dict(os.environ)
        environment.update(env or {})
        if cold_cache:
            self.fetch_cache.mkdir(parents=True, exist_ok=True)
            environment["XDG_CACHE_HOME"] = str(self.fetch_cache)
        return subprocess.run(
            command,
            capture_output=True,
            text=True,
            timeout=timeout,
            env=environment,
        )

    def path_exists(self, path):
        result = subprocess.run(
            [self.nix, "--store", self.uri, "path-info", path],
            capture_output=True,
            text=True,
        )
        return result.returncode == 0

    def path_info(self, path):
        result = subprocess.run(
            [self.nix, "--store", self.uri, "path-info", "--json", path],
            capture_output=True,
            text=True,
        )
        if result.returncode != 0:
            raise AssertionError("nix path-info failed: %s" % result.stderr[-4000:])
        return json.loads(result.stdout)

    def git_cache_entries(self):
        return [
            path
            for path in (self.fetch_cache / "nix").glob("gitv3/*")
            if path.is_dir()
        ]


@unittest.skipUnless(
    os.environ.get("NIXTEST_STAGING_INTEGRATION") == "1",
    "set NIXTEST_STAGING_INTEGRATION=1 to run the real worker staging proofs",
)
class RealStagingTests(unittest.TestCase):
    """The connected-worker and separated-store two-phase proofs.

    ``setUpClass`` reads the task 2.3 deployment prewarm source list from the
    connected store and copies only those sources into a chroot store. The
    locked Nixtest source is not copied. The metadata and retained NixOS host
    drvPath evaluations run in that store with a cold fetcher cache and
    network denied (``sandbox-exec`` on Darwin, ``unshare -n`` on Linux; a
    cold cache plus ``--offline`` and fetch assertions otherwise). The
    separated-store test then shows the focused check fails offline until
    ``stage_source`` copies the locked source there, the source narHash
    matches the lock, and the offline check and app evaluation consume the
    staged paths. On Darwin, diverted-store builds are not
    supported, so the connected staging realizes the check/app and their
    output closures are copied into the separated store; the source itself is
    staged by the real ``stage_source``.
    """

    @classmethod
    def setUpClass(cls):
        cls.module = load_module()
        cls.nix = shutil.which("nix")
        if cls.nix is None:
            raise unittest.SkipTest("nix is not available")
        cls.system = os.environ.get("NIXTEST_STAGING_SYSTEM") or current_system(
            cls.nix
        )
        cls.network_prefix, cls.network_description = network_isolation_prefix()

        cls.store_temp = pathlib.Path(
            tempfile.mkdtemp(prefix="nixtest-isolated-store-")
        ).resolve()
        cls.addClassCleanup(remove_store, cls.store_temp)
        cls.isolated = IsolatedStore(cls.store_temp / "store", cls.nix)
        cls.isolated.network_prefix = cls.network_prefix
        print(
            "isolated store: %s (network isolation: %s)"
            % (cls.isolated.uri, cls.network_description)
        )

        prewarm = subprocess.run(
            [
                cls.nix,
                "eval",
                "--json",
                "--impure",
                "--no-write-lock-file",
                "--expr",
                prewarm_expression(REPO),
            ],
            capture_output=True,
            text=True,
            timeout=3600,
        )
        if prewarm.returncode != 0:
            raise AssertionError(
                f"cannot read the deployment prewarm sources: {prewarm.stderr}"
            )
        cls.deployment_sources = json.loads(prewarm.stdout)
        if not isinstance(cls.deployment_sources, list) or not cls.deployment_sources:
            raise AssertionError("the deployment prewarm sources are empty")

        nixtest_out = subprocess.run(
            [
                cls.nix,
                "eval",
                "--raw",
                "--impure",
                "--no-write-lock-file",
                "--expr",
                '(builtins.getFlake "path:%s").inputs.nixtest.outPath' % REPO,
            ],
            capture_output=True,
            text=True,
            timeout=3600,
        )
        if nixtest_out.returncode != 0:
            raise AssertionError("cannot read nixtest outPath: %s" % nixtest_out.stderr)
        cls.nixtest_source = cls.store_source_root(nixtest_out.stdout.strip())
        if cls.nixtest_source in cls.deployment_sources:
            raise AssertionError(
                "deployment prewarm contains the Nixtest source %s"
                % cls.nixtest_source
            )
        leaked = [
            source
            for source in cls.deployment_sources
            if source.startswith(cls.nixtest_source + "/")
        ]
        if leaked:
            raise AssertionError("deployment prewarm contains Nixtest children: %s" % leaked)

        cls.isolated.copy(cls.deployment_sources)

    @staticmethod
    def store_source_root(path):
        return os.path.dirname(path) if os.path.basename(path) == "lib" else path

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.base = pathlib.Path(self.temp.name).resolve()
        self.cache = self.base / "cache"
        self.preflight_cache = self.base / "preflight-cache"

    def run_nix(self, args, timeout=1800, env=None):
        return subprocess.run(
            [self.nix] + args,
            capture_output=True,
            text=True,
            timeout=timeout,
            env=env,
        )

    def check_ref(self):
        return "path:%s?dir=flakes/%s#checks.%s.%s" % (
            REPO,
            AREA,
            self.system,
            CHECK,
        )

    def app_ref(self):
        return "path:%s?dir=flakes/%s#apps.%s.%s.program" % (
            REPO,
            AREA,
            self.system,
            APP,
        )

    def assert_no_fetch(self, result):
        stderr = result.stderr.lower()
        for needle in (
            "unable to download",
            "downloading",
            "fetching",
            "git clone",
            "remote: enumerating",
        ):
            self.assertNotIn(needle, stderr, result.stderr[-4000:])
        self.assertEqual(self.isolated.git_cache_entries(), [])

    def test_01_non_test_metadata_and_host_offline_in_prewarm_only_store(self):
        self.assertFalse(self.isolated.path_exists(self.nixtest_source))
        self.assertNotIn(self.nixtest_source, self.deployment_sources)

        metadata = self.isolated.run(
            [
                "flake",
                "metadata",
                "--offline",
                "--no-write-lock-file",
                "path:%s" % REPO,
            ],
            timeout=3600,
        )
        self.assertEqual(metadata.returncode, 0, metadata.stderr)
        self.assertIn("Resolved URL:", metadata.stdout)
        self.assertIn("--offline", metadata.args)
        self.assert_no_fetch(metadata)

        host = self.system.split("-")[0]
        drv = self.isolated.run(
            [
                "eval",
                "--offline",
                "--impure",
                "--raw",
                "--no-write-lock-file",
                "--expr",
                host_expression(REPO),
            ],
            timeout=7200,
        )
        self.assertEqual(drv.returncode, 0, drv.stderr)
        self.assertTrue(drv.stdout.strip().endswith(".drv"), drv.stdout)
        self.assertIn("--offline", drv.args)
        self.assert_no_fetch(drv)
        self.assertFalse(self.isolated.path_exists(self.nixtest_source))
        self.assertIn(host, ("aarch64", "x86_64"))
        print(
            "prewarm-only offline metadata and NixOS host drvPath passed; "
            "Nixtest source absent: %s" % self.nixtest_source
        )

    def test_02_separated_store_requires_staged_source_and_paths(self):
        manifest = self.module.stage(
            REPO,
            self.system,
            cache_dir=self.cache,
            nix_bin=self.nix,
        )
        self.assertEqual(
            manifest["sourceRevision"],
            self.module.source_revision(REPO, nix_bin=self.nix),
        )
        self.module.write_manifest(
            manifest, self.preflight_cache / manifest["cacheKey"] / "manifest.json"
        )

        # Preflight fails while the separated store has no staged paths even
        # though the manifest itself is present and valid.
        with self.assertRaises(self.module.StageError) as caught:
            self.module.check(
                REPO,
                self.system,
                cache_dir=self.preflight_cache,
                nix_bin=self.nix,
                store=self.isolated.uri,
                offline=True,
            )
        self.assertIn("missing from", str(caught.exception))

        # The focused offline check cannot resolve the excluded test input.
        before = self.isolated.run(
            [
                "build",
                "--offline",
                "--no-link",
                "--no-write-lock-file",
                "--print-out-paths",
                self.check_ref(),
            ],
            timeout=3600,
        )
        self.assertNotEqual(before.returncode, 0)
        self.assertIn("nixtest", before.stderr.lower())
        if self.isolated.network_prefix:
            self.assertRegex(
                before.stderr,
                "Could not resolve host|Temporary failure in name resolution|"
                "Network is unreachable|Operation not permitted",
            )
        self.assertFalse(self.isolated.path_exists(self.nixtest_source))

        # Realized outputs come from the connected worker, but the excluded test
        # source is still absent. The preflight below must still fail on the
        # missing staged source even though the check and app outputs are
        # present, so a no-op stage_source cannot satisfy the manifest.
        self.isolated.copy(
            [manifest["checkOutputPath"], manifest["appProgramPath"]]
        )
        self.assertTrue(self.isolated.path_exists(manifest["checkOutputPath"]))
        self.assertTrue(self.isolated.path_exists(manifest["appProgramPath"]))
        self.assertFalse(self.isolated.path_exists(self.nixtest_source))

        # Preflight still fails on the absent staged source even though the
        # check and app outputs are present, so a no-op stage_source cannot
        # satisfy the manifest either.
        with self.assertRaises(self.module.StageError) as caught:
            self.module.check(
                REPO,
                self.system,
                cache_dir=self.preflight_cache,
                nix_bin=self.nix,
                store=self.isolated.uri,
                offline=True,
            )
        self.assertIn(manifest["sourcePath"], str(caught.exception))

        identity, _ = self.module.read_lock_identities(REPO)
        source = self.module.stage_source(
            identity,
            offline=False,
            nix_bin=self.nix,
            cwd=REPO,
            store=self.isolated.uri,
        )
        self.assertEqual(source, manifest["sourcePath"])
        info = self.isolated.path_info(source)
        self.assertIn(source, info)
        self.assertEqual(info[source]["narHash"], identity["narHash"])
        self.assertTrue(self.isolated.path_exists(self.nixtest_source))
        print(
            "staged source %s narHash %s (lock identity match)"
            % (source, identity["narHash"])
        )

        loaded = self.module.check(
            REPO,
            self.system,
            cache_dir=self.preflight_cache,
            nix_bin=self.nix,
            store=self.isolated.uri,
            offline=True,
        )
        self.assertEqual(loaded, manifest)

        check = self.isolated.run(
            [
                "build",
                "--offline",
                "--no-link",
                "--no-write-lock-file",
                "--print-out-paths",
                self.check_ref(),
            ],
            timeout=7200,
        )
        self.assertEqual(check.returncode, 0, check.stderr)
        self.assertEqual(
            check.stdout.strip().splitlines()[-1], manifest["checkOutputPath"]
        )
        self.assert_no_fetch(check)

        app = self.isolated.run(
            [
                "eval",
                "--offline",
                "--raw",
                "--no-write-lock-file",
                self.app_ref(),
            ],
            timeout=3600,
        )
        self.assertEqual(app.returncode, 0, app.stderr)
        self.assertEqual(app.stdout.strip(), manifest["appProgramPath"])
        self.assert_no_fetch(app)

    def test_03_stage_preflight_and_pilot_offline(self):
        with self.assertRaises(self.module.StageError) as caught:
            self.module.check(
                REPO, self.system, self.cache, nix_bin=self.nix
            )
        self.assertIn("missing staged input", str(caught.exception))

        manifest = self.module.stage(
            REPO,
            self.system,
            cache_dir=self.cache,
            nix_bin=self.nix,
        )
        loaded = self.module.check(
            REPO, self.system, self.cache, nix_bin=self.nix
        )
        self.assertEqual(loaded, manifest)
        self.assertFalse(str(self.cache).startswith(str(REPO)))
        self.assertEqual(manifest["area"], AREA)
        self.assertEqual(manifest["check"], CHECK)
        self.assertEqual(manifest["app"], APP)

        check = self.run_nix(
            [
                "build",
                "--offline",
                "--no-link",
                "--print-out-paths",
                "path:%s?dir=flakes/%s#checks.%s.%s"
                % (REPO, AREA, self.system, CHECK),
            ]
        )
        self.assertEqual(check.returncode, 0, check.stderr)
        self.assertEqual(check.stdout.strip().splitlines()[-1], manifest["checkOutputPath"])

        prewarm = self.run_nix(
            [
                "eval",
                "--json",
                "--impure",
                "--no-write-lock-file",
                "--expr",
                prewarm_expression(REPO),
            ]
        )
        self.assertEqual(prewarm.returncode, 0, prewarm.stderr)
        sources = json.loads(prewarm.stdout)
        for path in manifest["requiredPaths"]:
            self.assertNotIn(path, sources)
        self.assertNotIn(manifest["sourcePath"], sources)

        if self.system != host_system():
            self.skipTest(
                "cannot execute the %s evaluator app on a %s host"
                % (self.system, host_system())
            )
        output = pathlib.Path(self.temp.name) / "observation.json"
        app_env = dict(os.environ, XDG_CACHE_HOME=str(self.base / "app-cache"))
        app = subprocess.run(
            [manifest["appProgramPath"], "--offline", "--output", str(output)],
            capture_output=True,
            text=True,
            timeout=1800,
            env=app_env,
        )
        self.assertEqual(app.returncode, 0, app.stderr)
        payload = json.loads(output.read_text(encoding="utf-8"))
        self.assertEqual(len(payload), 12)
        self.assertEqual(
            {entry["suite"] for entry in payload}, {"home-base/tailscale-serve"}
        )
        self.assertEqual(len({entry["case"] for entry in payload}), 12)
        self.assertIn(
            "TCP port from 1 through 65535", payload[0]["actual"]["diagnostic"]
        )


if __name__ == "__main__":
    unittest.main()
