#!/usr/bin/env python3
"""Stage the locked Nixtest source and focused pilot paths in a worker store.

The validation worker has two independent input phases. Deployment prewarm
supplies the non-test host and metadata closure and excludes the exact
test-only ``nixtest`` input (spec nixtest-foundation, task 2.3). This tool
supplies the test phase separately: it reads the root and Home Base locks,
requires one shared immutable ``nixtest`` identity, computes a cache key from
the system and the full identity, fetches the locked source, and realizes the
focused check and evaluator app in the worker's local store. A runner-local
manifest under the cache directory records the lock identity, the area,
check, and app names, the checkout revision, and every staged path; it is
never written inside the checkout.

``stage`` runs while connected. ``check`` is the missing-staging preflight: it
recomputes the key, reads the manifest, and fails with a named missing or
stale diagnostic when the current locks, system, names, checkout revision, or
staged paths do not match. Nested Nix commands accept an optional target store
so an isolated chroot store can be exercised instead of the connected worker
store. They never write a lock file, and ``--offline`` is propagated to every
command so an offline re-stage or preflight cannot fall back to the network.
"""

import argparse
import datetime
import hashlib
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile
import urllib.parse

SCHEMA_VERSION = 2
IDENTITY_FIELDS = ("type", "owner", "repo", "rev", "dir", "narHash")
REQUIRED_IDENTITY_FIELDS = IDENTITY_FIELDS
DEFAULT_AREA = "home-base"
DEFAULT_CHECK = "nixtest-tailscale-serve"
DEFAULT_APP = "nixtest-eval-tailscale-serve"
DEFAULT_CACHE_SUBDIR = "nixtest-stage"
STORE_PREFIX = "/nix/store/"


class StageError(Exception):
    """An expected staging or preflight failure without a traceback."""


def read_json(path, label):
    path = pathlib.Path(path)
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as error:
        raise StageError("cannot read %s %s: %s" % (label, path, error))
    try:
        return json.loads(text)
    except ValueError as error:
        raise StageError("%s %s is not valid JSON: %s" % (label, path, error))


def lock_identity(root, lock_rel, label):
    path = pathlib.Path(root) / lock_rel
    data = read_json(path, "%s lock" % label)
    nodes = data.get("nodes") if isinstance(data, dict) else None
    if not isinstance(nodes, dict):
        raise StageError("%s lock %s has no nodes object" % (label, path))
    node = nodes.get("nixtest")
    if not isinstance(node, dict):
        raise StageError(
            "%s lock %s is missing the test-only 'nixtest' input node"
            % (label, path)
        )
    locked = node.get("locked")
    if not isinstance(locked, dict):
        raise StageError(
            "%s lock %s has no locked 'nixtest' identity" % (label, path)
        )
    missing = [
        field
        for field in REQUIRED_IDENTITY_FIELDS
        if not isinstance(locked.get(field), str) or not locked.get(field)
    ]
    if missing:
        raise StageError(
            "%s lock %s nixtest identity is missing %s"
            % (label, path, ", ".join(missing))
        )
    identity = {field: locked[field] for field in IDENTITY_FIELDS}
    if identity["type"] == "path":
        raise StageError(
            "%s lock %s nixtest identity must be an immutable external source, "
            "not type 'path'" % (label, path)
        )
    return identity


def read_lock_identities(root):
    root_identity = lock_identity(root, "flake.lock", "root")
    home_base_identity = lock_identity(
        root, "flakes/home-base/flake.lock", "Home Base"
    )
    if root_identity != home_base_identity:
        raise StageError(
            "root and Home Base nixtest lock identities disagree: root %s "
            "(%s); Home Base %s (%s); make both locks record the same pin "
            "before staging"
            % (
                describe_identity(root_identity),
                pathlib.Path(root) / "flake.lock",
                describe_identity(home_base_identity),
                pathlib.Path(root) / "flakes/home-base/flake.lock",
            )
        )
    return root_identity, home_base_identity


def describe_identity(identity):
    if not isinstance(identity, dict):
        return "no recorded identity"
    source = identity.get("url") or "%s:%s/%s" % (
        identity.get("type"),
        identity.get("owner"),
        identity.get("repo"),
    )
    details = [source]
    if identity.get("rev"):
        details.append("rev=%s" % identity["rev"])
    if identity.get("dir"):
        details.append("dir=%s" % identity["dir"])
    if identity.get("narHash"):
        details.append("narHash=%s" % identity["narHash"])
    return " ".join(details)


def safe_component(value):
    return re.sub(r"[^A-Za-z0-9._-]+", "_", str(value)) or "unknown"


def cache_key(system, root_identity, home_base_identity):
    payload = {
        "system": system,
        "root": root_identity,
        "homeBase": home_base_identity,
    }
    canonical = json.dumps(payload, sort_keys=True, separators=(",", ":"))
    digest = hashlib.sha256(canonical.encode("utf-8")).hexdigest()
    rev = str(root_identity.get("rev", ""))
    return "%s-nixtest-%s-%s" % (
        safe_component(system),
        rev[:12] or "unknown",
        digest[:16],
    )


def default_cache_dir():
    xdg = os.environ.get("XDG_CACHE_HOME")
    if xdg:
        base = pathlib.Path(xdg)
    else:
        home = os.environ.get("HOME")
        base = pathlib.Path(home) / ".cache" if home else pathlib.Path(
            tempfile.gettempdir()
        )
    return base / DEFAULT_CACHE_SUBDIR


def resolve_cache_dir(root, cache_dir=None):
    root_path = pathlib.Path(root).resolve()
    candidate = (
        pathlib.Path(cache_dir).expanduser() if cache_dir else default_cache_dir()
    )
    try:
        resolved = candidate.resolve()
    except OSError as error:
        raise StageError("cannot resolve cache directory %s: %s" % (candidate, error))
    if resolved == root_path or root_path in resolved.parents:
        raise StageError(
            "cache directory %s is inside the repository %s; stage writes only "
            "to a runner-local path outside the checkout"
            % (resolved, root_path)
        )
    return resolved


def is_store_path(value):
    if not isinstance(value, str) or not value.startswith(STORE_PREFIX):
        return False
    leaf = value[len(STORE_PREFIX):]
    return bool(leaf) and "/" not in leaf


def path_exists(value):
    return os.path.exists(value)


def store_path_exists(value, nix_bin="nix", store=None):
    if not is_store_path(value):
        return False
    if store is None:
        return path_exists(value)
    result = subprocess.run(
        [nix_bin, "--store", store, "path-info", value],
        capture_output=True,
        text=True,
    )
    return result.returncode == 0


def verify_store_path(value, label, nix_bin="nix", store=None):
    if not is_store_path(value):
        raise StageError("%s is not a Nix store path: %r" % (label, value))
    if not store_path_exists(value, nix_bin=nix_bin, store=store):
        target = store or "the worker store"
        raise StageError("%s is missing from %s: %s" % (label, target, value))


def flake_ref(identity):
    source_type = identity.get("type")
    if source_type not in ("github", "gitlab"):
        raise StageError(
            "cannot archive locked nixtest source type %r; only github and "
            "gitlab sources are supported" % source_type
        )
    ref = "%s:%s/%s/%s" % (
        source_type,
        identity["owner"],
        identity["repo"],
        identity["rev"],
    )
    params = {}
    if identity.get("dir"):
        params["dir"] = identity["dir"]
    if identity.get("narHash"):
        params["narHash"] = identity["narHash"]
    if params:
        ref += "?" + urllib.parse.urlencode(params)
    return ref


def excerpt(value, limit=4000):
    text = (value or "").strip()
    if len(text) > limit:
        return "..." + text[-limit:]
    return text


def run_nix(argv, nix_bin="nix", cwd=None, store=None):
    command = [nix_bin]
    if store:
        command.extend(["--store", store])
    command.extend(argv)
    try:
        result = subprocess.run(
            command,
            capture_output=True,
            text=True,
            cwd=str(cwd) if cwd else None,
        )
    except OSError as error:
        raise StageError("cannot run nix (%s): %s" % (nix_bin, error))
    if result.returncode != 0:
        detail = excerpt(result.stderr) or excerpt(result.stdout) or "no output"
        command = " ".join(argv[:2])
        raise StageError(
            "nix %s failed (exit %d): %s" % (command, result.returncode, detail)
        )
    return result.stdout


def source_revision(root, nix_bin="nix", store=None, offline=False):
    root_path = pathlib.Path(root).resolve()
    argv = ["flake", "metadata", "--json", "--no-write-lock-file"]
    if offline:
        argv.append("--offline")
    argv.append("path:%s" % root_path)
    stdout = run_nix(argv, nix_bin=nix_bin, store=store)
    try:
        metadata = json.loads(stdout)
    except ValueError as error:
        raise StageError("nix flake metadata returned invalid JSON: %s" % error)
    locked = metadata.get("locked") if isinstance(metadata, dict) else None
    revision = locked.get("narHash") if isinstance(locked, dict) else None
    if not isinstance(revision, str) or not revision:
        raise StageError(
            "nix flake metadata for %s did not report a source narHash" % root_path
        )
    return revision


def nix_string(value):
    return json.dumps(value, ensure_ascii=True)


def last_line(value):
    lines = [line.strip() for line in value.splitlines() if line.strip()]
    if not lines:
        raise StageError("nix returned no output")
    return lines[-1]


def stage_source(identity, offline, nix_bin, cwd, store=None):
    argv = ["flake", "archive", "--json", "--no-write-lock-file"]
    if offline:
        argv.append("--offline")
    if store:
        argv.extend(["--to", store])
    argv.append(flake_ref(identity))
    stdout = run_nix(argv, nix_bin=nix_bin, cwd=cwd)
    try:
        archive = json.loads(stdout)
    except ValueError as error:
        raise StageError("nix flake archive returned invalid JSON: %s" % error)
    source = archive.get("path") if isinstance(archive, dict) else None
    verify_store_path(source, "locked source", nix_bin=nix_bin, store=store)
    return source


def stage(
    root,
    system,
    cache_dir=None,
    area=DEFAULT_AREA,
    check_name=DEFAULT_CHECK,
    app_name=DEFAULT_APP,
    offline=False,
    nix_bin="nix",
    store=None,
):
    root_path = pathlib.Path(root).resolve()
    root_identity, home_base_identity = read_lock_identities(root_path)
    key = cache_key(system, root_identity, home_base_identity)
    manifest_file = resolve_cache_dir(root_path, cache_dir) / key / "manifest.json"

    flake_source = "path:%s?dir=flakes/%s" % (root_path, area)
    offline_flag = ["--offline"] if offline else []

    revision = source_revision(
        root_path, nix_bin=nix_bin, store=store, offline=offline
    )

    source_path = stage_source(
        root_identity, offline, nix_bin, root_path, store=store
    )

    check_ref = "%s#checks.%s.%s" % (flake_source, system, check_name)
    check_output_path = last_line(
        run_nix(
            [
                "build",
                "--no-link",
                "--no-write-lock-file",
                "--print-out-paths",
            ]
            + offline_flag
            + [check_ref],
            nix_bin=nix_bin,
            cwd=root_path,
            store=store,
        )
    )
    verify_store_path(
        check_output_path,
        "check output for system %s" % system,
        nix_bin=nix_bin,
        store=store,
    )

    app_ref = "%s#apps.%s.%s.program" % (flake_source, system, app_name)
    app_program_path = last_line(
        run_nix(
            ["eval", "--raw", "--no-write-lock-file"] + offline_flag + [app_ref],
            nix_bin=nix_bin,
            cwd=root_path,
            store=store,
        )
    )

    app_expression = (
        "let flake = builtins.getFlake %s; in "
        "(builtins.getAttr %s (builtins.getAttr %s flake.apps)).program"
        % (nix_string(flake_source), nix_string(app_name), nix_string(system))
    )
    built_app = last_line(
        run_nix(
            [
                "build",
                "--no-link",
                "--no-write-lock-file",
                "--print-out-paths",
                "--impure",
            ]
            + offline_flag
            + ["--expr", app_expression],
            nix_bin=nix_bin,
            cwd=root_path,
            store=store,
        )
    )
    if built_app != app_program_path:
        raise StageError(
            "built app program %s does not match the app attribute program %s"
            % (built_app, app_program_path)
        )
    verify_store_path(
        app_program_path,
        "app program for system %s" % system,
        nix_bin=nix_bin,
        store=store,
    )

    manifest = {
        "schemaVersion": SCHEMA_VERSION,
        "system": system,
        "area": area,
        "check": check_name,
        "app": app_name,
        "cacheKey": key,
        "sourceRevision": revision,
        "rootLock": "flake.lock",
        "rootIdentity": root_identity,
        "homeBaseLock": "flakes/home-base/flake.lock",
        "homeBaseIdentity": home_base_identity,
        "sourcePath": source_path,
        "checkOutputPath": check_output_path,
        "appProgramPath": app_program_path,
        "requiredPaths": [source_path, check_output_path, app_program_path],
        "timestamp": datetime.datetime.now(datetime.timezone.utc).strftime(
            "%Y-%m-%dT%H:%M:%SZ"
        ),
    }
    write_manifest(manifest, manifest_file)
    return manifest


def write_manifest(manifest, manifest_file):
    manifest_file = pathlib.Path(manifest_file)
    try:
        manifest_file.parent.mkdir(parents=True, exist_ok=True)
        descriptor, temporary = tempfile.mkstemp(
            prefix=".manifest-", dir=str(manifest_file.parent)
        )
        try:
            with os.fdopen(descriptor, "w", encoding="utf-8") as handle:
                json.dump(manifest, handle, indent=2, sort_keys=True)
                handle.write("\n")
                handle.flush()
                os.fsync(handle.fileno())
            os.replace(temporary, manifest_file)
        except BaseException:
            try:
                os.unlink(temporary)
            except OSError:
                pass
            raise
    except OSError as error:
        raise StageError("cannot write staged manifest %s: %s" % (manifest_file, error))


def read_manifest(manifest_file, system):
    manifest_file = pathlib.Path(manifest_file)
    try:
        text = manifest_file.read_text(encoding="utf-8")
    except OSError as error:
        raise StageError(
            "cannot read staged manifest %s: %s" % (manifest_file, error)
        )
    try:
        manifest = json.loads(text)
    except ValueError as error:
        raise StageError(
            "malformed staged input manifest %s: %s" % (manifest_file, error)
        )
    if not isinstance(manifest, dict):
        raise StageError(
            "malformed staged input manifest %s: expected a JSON object"
            % manifest_file
        )
    if manifest.get("schemaVersion") != SCHEMA_VERSION:
        raise StageError(
            "malformed staged input manifest %s: unsupported schemaVersion %r"
            % (manifest_file, manifest.get("schemaVersion"))
        )
    return manifest


def find_stale_manifest(base, system, expected_key):
    if not base.is_dir():
        return None
    try:
        entries = sorted(base.iterdir())
    except OSError:
        return None
    for directory in entries:
        if not directory.is_dir():
            continue
        manifest_file = directory / "manifest.json"
        if not manifest_file.is_file():
            continue
        try:
            manifest = json.loads(manifest_file.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            continue
        if not isinstance(manifest, dict) or manifest.get("system") != system:
            continue
        if manifest.get("cacheKey") == expected_key:
            continue
        return manifest_file, manifest
    return None


def verify_paths(manifest, manifest_file, system, nix_bin="nix", store=None):
    required = manifest.get("requiredPaths")
    if not isinstance(required, list) or not required:
        raise StageError(
            "malformed staged input manifest %s: requiredPaths must be a "
            "nonempty JSON list" % manifest_file
        )
    for field, label in (
        ("sourcePath", "staged source"),
        ("checkOutputPath", "staged check output"),
        ("appProgramPath", "staged app program"),
    ):
        value = manifest.get(field)
        if not isinstance(value, str) or not value:
            raise StageError(
                "malformed staged input manifest %s: %s is missing"
                % (manifest_file, field)
            )
        verify_store_path(
            value,
            "%s for system %s" % (label, system),
            nix_bin=nix_bin,
            store=store,
        )
        if value not in required:
            raise StageError(
                "malformed staged input manifest %s: requiredPaths does not "
                "list %s" % (manifest_file, field)
            )
    for value in required:
        verify_store_path(
            value,
            "staged path for system %s" % system,
            nix_bin=nix_bin,
            store=store,
        )


def check(
    root,
    system,
    cache_dir=None,
    area=DEFAULT_AREA,
    check_name=DEFAULT_CHECK,
    app_name=DEFAULT_APP,
    nix_bin="nix",
    store=None,
    offline=False,
):
    root_path = pathlib.Path(root).resolve()
    root_identity, home_base_identity = read_lock_identities(root_path)
    key = cache_key(system, root_identity, home_base_identity)
    base = resolve_cache_dir(root_path, cache_dir)
    manifest_file = base / key / "manifest.json"
    current_identity = describe_identity(root_identity)
    address = "scripts/nixtest-stage-inputs.py stage --root %s --system %s" % (
        root_path,
        system,
    )
    if not manifest_file.is_file():
        stale = find_stale_manifest(base, system, key)
        if stale is not None:
            stale_file, manifest = stale
            raise StageError(
                "stale staged input for system %s: %s records lock identity "
                "%s; current lock identity is %s; re-run %s"
                % (
                    system,
                    stale_file,
                    describe_identity(
                        manifest.get("rootIdentity")
                        or manifest.get("homeBaseIdentity")
                    ),
                    current_identity,
                    address,
                )
            )
        raise StageError(
            "missing staged input for system %s (lock identity %s); no "
            "manifest at %s; run %s" % (system, current_identity, manifest_file, address)
        )

    manifest = read_manifest(manifest_file, system)
    if manifest.get("system") != system:
        raise StageError(
            "stale staged input for system %s: %s records system %r; re-run %s"
            % (system, manifest_file, manifest.get("system"), address)
        )
    if manifest.get("cacheKey") != key:
        raise StageError(
            "stale staged input for system %s: %s records cache key %r, "
            "expected %r; re-run %s"
            % (system, manifest_file, manifest.get("cacheKey"), key, address)
        )
    recorded_names = {
        "area": manifest.get("area"),
        "check": manifest.get("check"),
        "app": manifest.get("app"),
    }
    expected_names = {"area": area, "check": check_name, "app": app_name}
    for field in ("area", "check", "app"):
        if recorded_names[field] != expected_names[field]:
            raise StageError(
                "stale staged input for system %s: %s records %s %r, expected "
                "%r; re-run %s"
                % (
                    system,
                    manifest_file,
                    field,
                    recorded_names[field],
                    expected_names[field],
                    address,
                )
            )
    recorded_root = manifest.get("rootIdentity")
    recorded_home_base = manifest.get("homeBaseIdentity")
    if not isinstance(recorded_root, dict) or not isinstance(
        recorded_home_base, dict
    ):
        raise StageError(
            "malformed staged input manifest %s: lock identities are missing"
            % manifest_file
        )
    if recorded_root != root_identity or recorded_home_base != home_base_identity:
        raise StageError(
            "stale staged input for system %s: %s records lock identity %s; "
            "current lock identity is %s; re-run %s"
            % (
                system,
                manifest_file,
                describe_identity(recorded_root),
                current_identity,
                address,
            )
        )
    revision = source_revision(
        root_path, nix_bin=nix_bin, store=store, offline=offline
    )
    if manifest.get("sourceRevision") != revision:
        raise StageError(
            "stale staged input for system %s: %s records source revision %r; "
            "current revision is %r; re-run %s"
            % (
                system,
                manifest_file,
                manifest.get("sourceRevision"),
                revision,
                address,
            )
        )
    verify_paths(
        manifest,
        manifest_file,
        system,
        nix_bin=nix_bin,
        store=store,
    )
    return manifest


def parse_args(argv):
    parser = argparse.ArgumentParser(
        prog="nixtest-stage-inputs",
        description=(
            "Stage the locked Nixtest source and focused pilot paths in the "
            "validation worker store, or verify a runner-local staging manifest."
        ),
    )
    subparsers = parser.add_subparsers(dest="command", required=True)

    stage_parser = subparsers.add_parser(
        "stage", help="fetch the locked source and realize the pilot paths"
    )
    stage_parser.add_argument("--root", required=True, help="repository root")
    stage_parser.add_argument("--system", required=True, help="Nix system")
    stage_parser.add_argument(
        "--cache-dir",
        default=None,
        help="runner-local cache directory (default: $XDG_CACHE_HOME/nixtest-stage)",
    )
    stage_parser.add_argument("--area", default=DEFAULT_AREA, help="area name")
    stage_parser.add_argument(
        "--check", dest="check_name", default=DEFAULT_CHECK, help="focused check"
    )
    stage_parser.add_argument(
        "--app", dest="app_name", default=DEFAULT_APP, help="evaluator app"
    )
    stage_parser.add_argument(
        "--offline",
        action="store_true",
        help="pass --offline to every nested Nix command",
    )

    check_parser = subparsers.add_parser(
        "check", help="verify the staged manifest and recorded store paths"
    )
    check_parser.add_argument("--root", required=True, help="repository root")
    check_parser.add_argument("--system", required=True, help="Nix system")
    check_parser.add_argument(
        "--cache-dir",
        default=None,
        help="runner-local cache directory (default: $XDG_CACHE_HOME/nixtest-stage)",
    )
    check_parser.add_argument("--area", default=DEFAULT_AREA, help="area name")
    check_parser.add_argument(
        "--check", dest="check_name", default=DEFAULT_CHECK, help="focused check"
    )
    check_parser.add_argument(
        "--app", dest="app_name", default=DEFAULT_APP, help="evaluator app"
    )
    check_parser.add_argument(
        "--offline",
        action="store_true",
        help="pass --offline to nested Nix commands",
    )

    for subparser in (stage_parser, check_parser):
        subparser.add_argument(
            "--nix-bin",
            default=os.environ.get("NIXTEST_NIX_BIN") or "nix",
            help="nix executable",
        )
        subparser.add_argument(
            "--store",
            default=None,
            help=(
                "target Nix store URI (default: the connected worker store); "
                "stage writes the locked source and required paths there and "
                "check verifies them there"
            ),
        )
    return parser.parse_args(argv)


def main(argv=None):
    args = parse_args(argv)
    try:
        if args.command == "stage":
            manifest = stage(
                args.root,
                args.system,
                cache_dir=args.cache_dir,
                area=args.area,
                check_name=args.check_name,
                app_name=args.app_name,
                offline=args.offline,
                nix_bin=args.nix_bin,
                store=args.store,
            )
            print(
                "staged nixtest inputs for %s at %s"
                % (args.system, manifest["cacheKey"])
            )
        else:
            manifest = check(
                args.root,
                args.system,
                cache_dir=args.cache_dir,
                area=args.area,
                check_name=args.check_name,
                app_name=args.app_name,
                nix_bin=args.nix_bin,
                store=args.store,
                offline=args.offline,
            )
            print(
                "staged nixtest inputs verified for %s (%s)"
                % (args.system, manifest["cacheKey"])
            )
    except StageError as error:
        print("nixtest-stage-inputs: %s" % error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
