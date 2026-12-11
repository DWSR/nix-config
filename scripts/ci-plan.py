#!/usr/bin/env python3
"""Plan scoped Nix CI work from one immutable event checkout.

``dispatch`` collects the changed path list once, applies the event/stack
policy, and emits ``nix-mode=off|scoped|full`` plus a bounded plan payload.
``plan`` validates the complete area inventory through ``flake-scope.py
matrix`` and filters it to the affected areas, root selectors, and dedicated
lanes. ``check-inventory`` compares the live selector names with
``.github/ci-root-checks.json`` without forcing derivations.

The script is stdlib-only and works offline against synthetic Git histories.
"""

import argparse
import fnmatch
import json
import os
import pathlib
import re
import subprocess
import sys

SCHEMA_VERSION = 1
MAX_PLAN_BYTES = 60_000
ZERO_SHA = "0" * 40
LANES = ("root", "excluded", "lima-config", "fly-shell")
ROOT_SYSTEMS = ("aarch64-darwin", "aarch64-linux")
DEFAULT_ROOT_SYSTEM = "aarch64-darwin"
LOCKFILE_OUTPUTS = {"npm": "npmDeps", "go": "goModules"}
# Root selector companions are diagnostic evaluator apps, not checks. Their
# names follow ``nixtest-eval-<check>`` per the cutover design.
COMPANION_PREFIX = "nixtest-eval-"


def root_system(entry):
    return entry.get("system", DEFAULT_ROOT_SYSTEM)


def selector_companions(entry):
    if not isinstance(entry, dict):
        return []
    companions = entry.get("companions")
    return companions if isinstance(companions, list) else []


def root_companions(inventory, names):
    """Return the declared companions of ``names``, ordered and deduplicated."""
    selectors = inventory["selectors"]
    companions = []
    for name in sorted(names):
        entry = selectors.get(name)
        if not isinstance(entry, dict) or entry.get("lane") != "root":
            continue
        for companion in selector_companions(entry):
            if companion not in companions:
                companions.append(companion)
    return companions


def load_json(path):
    return json.loads(pathlib.Path(path).read_text())


def matches(path, pattern):
    path = path[2:] if path.startswith("./") else path
    if fnmatch.fnmatchcase(path, pattern):
        return True
    if pattern.endswith("/**"):
        prefix = pattern[:-3]
        return path == prefix or path.startswith(prefix + "/")
    return False


def validate_lockfile_inventory(inventory):
    failures = []
    if not isinstance(inventory, dict):
        return ["lockfile hash inventory is not an object"]
    if inventory.get("schemaVersion") != SCHEMA_VERSION:
        failures.append("lockfile hash inventory schemaVersion must be %d"
                        % SCHEMA_VERSION)
    entries = inventory.get("entries")
    if not isinstance(entries, list) or not entries:
        failures.append("lockfile hash inventory entries must be a nonempty list")
        return failures
    seen_ids, seen_paths = set(), set()
    for entry in entries:
        if not isinstance(entry, dict):
            failures.append("lockfile hash inventory entry is not an object")
            continue
        package_id = entry.get("id")
        if not isinstance(package_id, str) or not re.fullmatch(
                r"[a-z0-9][a-z0-9-]*", package_id):
            failures.append("lockfile hash entry has invalid id %r" % (package_id,))
            continue
        if package_id in seen_ids:
            failures.append("lockfile hash entry id '%s' is duplicated" % package_id)
        seen_ids.add(package_id)
        kind = entry.get("kind")
        output = entry.get("output")
        if kind not in LOCKFILE_OUTPUTS:
            failures.append("lockfile hash entry '%s' has invalid kind %r"
                            % (package_id, kind))
        elif output != LOCKFILE_OUTPUTS[kind]:
            failures.append("lockfile hash entry '%s' must use output %r for %s"
                            % (package_id, LOCKFILE_OUTPUTS[kind], kind))
        for key in ("package", "flake", "hashFile", "hashField"):
            value = entry.get(key)
            if not isinstance(value, str) or not value:
                failures.append("lockfile hash entry '%s' has no %s"
                                % (package_id, key))
        for key in ("flake", "hashFile"):
            value = entry.get(key)
            if isinstance(value, str) and (
                    not value.startswith("flakes/")
                    or ".." in pathlib.PurePosixPath(value).parts):
                failures.append("lockfile hash entry '%s' has invalid %s %r"
                                % (package_id, key, value))
        hash_field = entry.get("hashField")
        if isinstance(hash_field, str) and not re.fullmatch(
                r"[A-Za-z_][A-Za-z0-9_]*", hash_field):
            failures.append("lockfile hash entry '%s' has invalid hashField %r"
                            % (package_id, hash_field))
        paths = entry.get("paths")
        if not isinstance(paths, list) or not paths or any(
                not isinstance(path, str) or not path for path in paths):
            failures.append("lockfile hash entry '%s' must list watched paths"
                            % package_id)
            continue
        for path in paths:
            if path in seen_paths:
                failures.append("watched path '%s' is registered more than once" % path)
            seen_paths.add(path)
    return failures


def select_lockfile_packages(entries, paths, verify_all=False):
    selected = {}
    for entry in entries:
        if verify_all:
            selected[entry["id"]] = []
            continue
        matched = sorted({path for path in paths
                          if any(matches(path, pattern) for pattern in entry["paths"])})
        if matched:
            selected[entry["id"]] = matched
    return selected


def lockfile_plan(event, paths, paths_error, entries):
    if event not in ("pull_request", "push"):
        return {}, None
    if paths_error:
        return select_lockfile_packages(entries, [], verify_all=True), paths_error
    return select_lockfile_packages(entries, paths or []), None


def nix_string(value):
    return json.dumps(value)


def nix_dependency_expression(entry, root, run_id, system):
    flake = "path:%s?dir=%s" % (root, entry["flake"])
    suffix = "-lockfile-hash-%s" % run_id
    return (
        "let\n"
        "  flake = builtins.getFlake %s;\n"
        "  packages = builtins.getAttr %s flake.packages;\n"
        "  package = builtins.getAttr %s packages;\n"
        "  dependency = builtins.getAttr %s package;\n"
        "in dependency.overrideAttrs (old: { name = old.name + %s; })\n"
    ) % (
        nix_string(flake),
        nix_string(system),
        nix_string(entry["package"]),
        nix_string(entry["output"]),
        nix_string(suffix),
    )


def verify_lockfile_hashes(args):
    root = pathlib.Path(args.root).resolve()
    inventory_path = pathlib.Path(args.inventory)
    if not inventory_path.is_absolute():
        inventory_path = root / inventory_path
    try:
        inventory = load_json(inventory_path)
    except (OSError, ValueError) as error:
        print("ci-plan verify-lockfile-hashes: inventory is unreadable: %s" % error,
              file=sys.stderr)
        return 1
    failures = validate_lockfile_inventory(inventory)
    entries = {entry["id"]: entry for entry in inventory.get("entries", [])
               if isinstance(entry, dict) and isinstance(entry.get("id"), str)}
    try:
        packages = json.loads(args.packages)
    except (TypeError, ValueError):
        failures.append("--packages is not valid JSON")
        packages = []
    if not isinstance(packages, list) or any(
            not isinstance(package, str) or not package for package in packages):
        failures.append("--packages must be a JSON list of package IDs")
        packages = []
    elif len(set(packages)) != len(packages):
        failures.append("--packages contains duplicate package IDs")
    try:
        triggers = json.loads(args.triggers)
    except (TypeError, ValueError):
        failures.append("--triggers is not valid JSON")
        triggers = {}
    if not isinstance(triggers, dict) or any(
            not isinstance(package, str) or not isinstance(paths, list)
            or any(not isinstance(path, str) or not path for path in paths)
            for package, paths in triggers.items()):
        failures.append("--triggers must be a JSON object of package IDs to paths")
        triggers = {}
    elif set(triggers) != set(packages):
        failures.append("--triggers must name exactly the selected package IDs")
    unknown = sorted(set(packages) - set(entries))
    if unknown:
        failures.append("unknown package IDs: %s" % ", ".join(unknown))
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]*", args.run_id):
        failures.append("--run-id is not a safe name component: %r" % args.run_id)
    if failures:
        for failure in failures:
            print("ci-plan verify-lockfile-hashes: %s" % failure, file=sys.stderr)
        return 1
    if not packages:
        print("ci-plan verify-lockfile-hashes: no packages selected")
        return 0
    for package_id in packages:
        entry = entries[package_id]
        matched = triggers.get(package_id) or []
        trigger = ", ".join(matched) if matched else (
            "every mapped package (the pull request diff was unavailable)")
        print("::group::%s" % package_id, flush=True)
        print("triggering path: %s" % trigger)
        print("owning Nix file: %s (%s)" % (entry["hashFile"], entry["hashField"]))
        print("dependency output: %s#%s" % (entry["flake"], entry["output"]), flush=True)
        command = [
            args.nix, "build", "--no-link", "-L", "--no-update-lock-file",
            "--impure", "--expr",
            nix_dependency_expression(entry, root, args.run_id, args.system),
        ]
        result = subprocess.run(command, cwd=root)
        if result.returncode != 0:
            failures.append(
                "%s: %s in %s did not match the rebuilt %s for %s"
                % (package_id, entry["hashField"], entry["hashFile"],
                   entry["output"], trigger))
        print("::endgroup::")
    if failures:
        for failure in failures:
            print("::error::ci-plan verify-lockfile-hashes: %s" % failure)
        return 1
    print("ci-plan verify-lockfile-hashes: verified %d package(s)" % len(packages))
    return 0


def area_ids(repo):
    base = pathlib.Path(repo) / "flakes"
    if not base.is_dir():
        return set()
    return {path.name for path in base.iterdir()
            if path.is_dir() and (path / "area.json").is_file()}


def under_area(path, areas):
    parts = pathlib.PurePosixPath(path).parts
    return (len(parts) >= 3 and parts[0] == "flakes" and parts[1] in areas)


def validate_inventory(inventory, system="aarch64-darwin"):
    failures = []
    if not isinstance(inventory, dict):
        return ["root check inventory is not an object"]
    if inventory.get("schemaVersion") != SCHEMA_VERSION:
        failures.append("root check inventory schemaVersion must be %d" % SCHEMA_VERSION)
    if inventory.get("system") not in ROOT_SYSTEMS:
        failures.append("root check inventory system must be one of %s"
                        % ", ".join(ROOT_SYSTEMS))
    if not isinstance(inventory.get("buildFilter"), str) or not inventory.get("buildFilter"):
        failures.append("root check inventory buildFilter must be a nonempty string")
    else:
        try:
            re.compile(inventory["buildFilter"])
        except re.error as error:
            failures.append("root check inventory buildFilter is invalid: %s" % error)
    full_triggers = inventory.get("fullTriggers")
    if not isinstance(full_triggers, list) or not full_triggers:
        failures.append("root check inventory fullTriggers must be a nonempty list")
    selectors = inventory.get("selectors")
    if not isinstance(selectors, dict) or not selectors:
        failures.append("root check inventory selectors must be a nonempty object")
        return failures
    companion_owners = {}
    for name, entry in sorted(selectors.items()):
        if not isinstance(name, str) or not name:
            failures.append("root check inventory has an empty selector name")
            continue
        if not isinstance(entry, dict):
            failures.append("selector '%s' is not an object" % name)
            continue
        lane = entry.get("lane")
        if lane not in LANES:
            failures.append("selector '%s' has invalid lane %r" % (name, lane))
        if not isinstance(entry.get("owner"), str) or not entry["owner"]:
            failures.append("selector '%s' has no owner" % name)
        triggers = entry.get("triggers")
        if lane == "root" and (not isinstance(triggers, list) or not triggers):
            failures.append("root selector '%s' has no triggers" % name)
        if lane == "root" and root_system(entry) not in ROOT_SYSTEMS:
            failures.append("root selector '%s' has invalid system %r"
                            % (name, root_system(entry)))
        if lane in ("excluded", "lima-config", "fly-shell"):
            if not isinstance(entry.get("reason"), str) or not entry["reason"]:
                failures.append("selector '%s' has no reason" % name)
        if "companions" in entry:
            failures.extend(validate_companions(name, lane, entry["companions"],
                                               companion_owners))
    nix_ignored = inventory.get("nixIgnored")
    if not isinstance(nix_ignored, dict):
        failures.append("root check inventory nixIgnored must be an object")
    else:
        for path, reason in sorted(nix_ignored.items()):
            if not isinstance(path, str) or not path:
                failures.append("root check inventory nixIgnored has an empty path")
            if not isinstance(reason, str) or not reason:
                failures.append(f"nixIgnored path '{path}' has no reason")
    ignored = inventory.get("linuxIgnored")
    if not isinstance(ignored, dict):
        failures.append("root check inventory linuxIgnored must be an object")
    else:
        for name, reason in sorted(ignored.items()):
            if not isinstance(name, str) or not name:
                failures.append("root check inventory linuxIgnored has an empty name")
            if not isinstance(reason, str) or not reason:
                failures.append("linuxIgnored check '%s' has no reason" % name)
    lanes = inventory.get("lanes")
    if not isinstance(lanes, dict):
        failures.append("root check inventory lanes must be an object")
    else:
        for lane in ("lima-config", "fly-shell"):
            entry = lanes.get(lane)
            if not isinstance(entry, dict):
                failures.append("lane '%s' is missing" % lane)
                continue
            triggers = entry.get("triggers")
            if not isinstance(triggers, list) or not triggers:
                failures.append("lane '%s' has no triggers" % lane)
    return failures


def validate_companions(name, lane, companions, owners):
    """Validate one selector's declared companion apps against the catalog."""
    failures = []
    if lane != "root":
        failures.append(
            f"selector '{name}' declares companions on the {lane!r} lane, not 'root'")
        return failures
    if not isinstance(companions, list) or not companions:
        failures.append(f"selector '{name}' companions must be a nonempty list")
        return failures
    seen = set()
    for companion in companions:
        if not isinstance(companion, str) or not companion:
            failures.append(f"selector '{name}' has an empty or non-string companion")
            continue
        if not companion.startswith(COMPANION_PREFIX):
            failures.append(f"selector '{name}' companion '{companion}' must start "
                            f"with '{COMPANION_PREFIX}'")
        if companion in seen:
            failures.append(f"selector '{name}' repeats companion '{companion}'")
        seen.add(companion)
        owner = owners.get(companion)
        if owner is not None:
            failures.append(f"companion '{companion}' is declared by both "
                            f"'{owner}' and '{name}'")
        owners[companion] = name
    return failures


def full_path_reason(paths, inventory):
    triggers = inventory.get("fullTriggers", [])
    for path in paths:
        if any(matches(path, pattern) for pattern in triggers):
            return path
    return None


def classify_paths(paths, inventory, areas):
    """Return (direct_areas, root_names, lanes, unclassified)."""
    selectors = inventory["selectors"]
    nix_ignored = inventory.get("nixIgnored", {})
    direct, root_names, lanes, unclassified = set(), set(), set(), []
    for path in paths:
        classified = any(matches(path, pattern) for pattern in nix_ignored)
        if under_area(path, areas):
            direct.add(pathlib.PurePosixPath(path).parts[1])
            classified = True
        for name, entry in selectors.items():
            triggers = entry.get("triggers") or []
            if entry.get("lane") == "root" and any(matches(path, pattern) for pattern in triggers):
                root_names.add(name)
                classified = True
        for lane in ("lima-config", "fly-shell"):
            triggers = inventory.get("lanes", {}).get(lane, {}).get("triggers", [])
            if any(matches(path, pattern) for pattern in triggers):
                lanes.add(lane)
                classified = True
        if not classified:
            unclassified.append(path)
    return direct, root_names, lanes, unclassified


def dependents(dag, selected):
    result = set(selected)
    changed = True
    while changed:
        changed = False
        for area, dependencies in dag.items():
            if area in result:
                continue
            if set(dependencies or []) & result:
                result.add(area)
                changed = True
    return result


def policy_section(report):
    policy = report.get("policy") if isinstance(report, dict) else None
    if not isinstance(policy, dict):
        return {"omissions": [], "conditional": []}
    omissions = policy.get("omissions")
    conditional = policy.get("conditional")
    return {
        "omissions": omissions if isinstance(omissions, list) else [],
        "conditional": conditional if isinstance(conditional, list) else [],
    }


def omission_label(entry):
    label = "%s/%s" % (entry.get("area", "?"), entry.get("system", "?"))
    checks = entry.get("checks")
    if isinstance(checks, list) and checks:
        label += "/" + ",".join(str(check) for check in checks)
    detail = entry.get("coverage") or entry.get("reason") or "omitted"
    return "%s (%s: %s)" % (label, entry.get("kind", "omitted"), detail)


def apply_conditional_policy(rows, conditional, paths):
    """Drop conditional checks whose triggers no changed path matched."""
    omissions, kept = [], []
    for row in rows:
        row = dict(row)
        row["checks"] = list(row.get("checks", []))
        for entry in conditional:
            if not isinstance(entry, dict):
                continue
            if entry.get("area") != row.get("area") or entry.get("system") != row.get("system"):
                continue
            check = entry.get("check")
            if check not in row["checks"]:
                continue
            triggers = entry.get("triggers") or []
            if any(matches(path, trigger) for path in paths for trigger in triggers):
                continue
            row["checks"].remove(check)
            omissions.append({
                "area": row.get("area"),
                "system": row.get("system"),
                "kind": "check",
                "checks": [check],
                "coverage": entry.get("coverage"),
                "reason": entry.get("reason") or "no scoped path matched the policy triggers",
            })
        if row["checks"]:
            kept.append(row)
        else:
            omissions.append({
                "area": row.get("area"),
                "system": row.get("system"),
                "kind": "row",
                "checks": [],
                "coverage": None,
                "reason": "all scheduled checks were omitted by the area execution policy "
                          "for this scoped plan",
            })
    return kept, omissions


def git(repo, *args):
    return subprocess.run(["git", *args], cwd=repo, capture_output=True)


def commit_exists(repo, revision):
    return bool(revision) and git(repo, "cat-file", "-e", revision + "^{commit}").returncode == 0


def rev_parse(repo, revision):
    result = git(repo, "rev-parse", revision)
    return result.stdout.decode().strip() if result.returncode == 0 else None


def merge_base(repo, base, head):
    result = git(repo, "merge-base", base, head)
    if result.returncode != 0:
        return None, result.stderr.decode("utf-8", "replace").strip() or "no merge base"
    return result.stdout.decode().strip(), None


def diff_paths(repo, base, head):
    result = git(repo, "diff", "--name-only", "-z", "--no-renames", base, head)
    if result.returncode != 0:
        return None, result.stderr.decode("utf-8", "replace").strip() or "git diff failed"
    return [part for part in result.stdout.decode("utf-8", "surrogateescape").split("\0") if part], None


def collect_pull_request_paths(repo, base, head, merge, stack_present=False):
    if not base or not head:
        return None, "pull request base or head SHA is missing"
    if not commit_exists(repo, base) or not commit_exists(repo, head):
        return None, "base or head commit is missing from the checkout"
    base_point, error = merge_base(repo, base, head)
    if error:
        return None, "merge base is unavailable: %s" % error
    paths, error = diff_paths(repo, base_point, head)
    if error:
        return None, "pull request diff failed: %s" % error
    if merge and merge != head:
        parent = rev_parse(repo, merge + "^1")
        if parent != base:
            # GitHub builds a stacked pull request's merge ref against a
            # synthetic stack base, so the first parent is not the event's
            # base SHA. Diff against that parent to keep merge-only changes
            # without treating the whole stack as this PR's diff.
            if not stack_present:
                return None, "synthetic merge base parent is not the pull request base"
        else:
            parent = base
        merge_paths, error = diff_paths(repo, parent, merge)
        if error:
            return None, "synthetic merge diff failed: %s" % error
        for path in merge_paths:
            if path not in paths:
                paths.append(path)
    return paths, None


def collect_push_paths(repo, before, after):
    if not before or before == ZERO_SHA:
        return None, "push before SHA is missing"
    if not commit_exists(repo, before) or not commit_exists(repo, after):
        return None, "pushed commit range is missing from the checkout"
    paths, error = diff_paths(repo, before, after)
    if error:
        return None, "push diff failed: %s" % error
    return paths, None


def stack_mode(position, size, present=False):
    if not position and not size:
        if present:
            return "full", "a stacked pull request has incomplete stack metadata"
        return None, None
    if not position or not size:
        return "full", "stack metadata is incomplete"
    try:
        position, size = int(position), int(size)
    except (TypeError, ValueError):
        return "full", "stack position and size are not integers"
    if not (1 <= position <= size):
        return "full", "stack position %d is outside 1..%d" % (position, size)
    if position >= 3 and position < size:
        return "off", "stack entry %d of %d is below the tip" % (position, size)
    if position == size and size >= 4:
        return "full", "tip of a %d-entry stack" % size
    return None, None


def kiro_only(paths):
    return bool(paths) and all(path == ".kiro" or path.startswith(".kiro/") for path in paths)


def nix_ignored_only(paths, inventory):
    ignored = inventory.get("nixIgnored", {})
    return bool(paths) and all(any(matches(path, pattern) for pattern in ignored)
                               for path in paths)


def event_mode(repo, event, action, paths, paths_error, stack_position, stack_size,
               stack_present, inventory):
    if event == "schedule":
        return "off", "schedule does not plan Nix work"
    if event == "push":
        if paths_error:
            return "full", paths_error
        if kiro_only(paths):
            return "off", "push changes only .kiro/"
        return "full", "push to main runs the full suite"
    if event != "pull_request":
        return "off", "event is not a Nix CI event"
    if action not in ("opened", "synchronize", "reopened", "labeled", "unlabeled"):
        return "off", "action does not run Nix coverage"
    stack, reason = stack_mode(stack_position, stack_size, stack_present)
    if stack:
        return stack, reason
    if paths_error:
        return "full", paths_error
    if kiro_only(paths):
        return "off", "pull request changes only .kiro/"
    if nix_ignored_only(paths, inventory):
        return "off", "pull request changes only paths excluded from Nix CI"
    trigger = full_path_reason(paths, inventory)
    if trigger:
        return "full", "%s is a full-suite trigger" % trigger
    direct, root_names, lanes, unclassified = classify_paths(paths, inventory, area_ids(repo))
    if unclassified:
        return "full", "%s is not classified by the planner" % unclassified[0]
    if not paths:
        return "scoped", "the pull request diff is empty"
    return "scoped", "affected areas and root selectors are scoped"


def write_output(handle, key, value):
    text = str(value)
    if "\n" in text or "\r" in text:
        raise ValueError("GitHub output %s must be single-line" % key)
    handle.write("%s=%s\n" % (key, text))


def plan_payload(mode, reason, paths):
    payload = {"schemaVersion": SCHEMA_VERSION, "mode": mode, "reason": reason, "paths": paths}
    encoded = json.dumps(payload, sort_keys=True, separators=(",", ":"))
    if len(encoded.encode()) > MAX_PLAN_BYTES:
        if mode == "off":
            return {"schemaVersion": SCHEMA_VERSION, "mode": "off",
                    "reason": reason + "; the path list was omitted to fit the job output",
                    "paths": []}
        return {"schemaVersion": SCHEMA_VERSION, "mode": "full",
                "reason": "changed path list exceeds the %d-byte plan bound" % MAX_PLAN_BYTES,
                "paths": []}
    return payload


def dispatch(args):
    inventory = load_json(args.root_checks)
    failures = validate_inventory(inventory, args.system)
    try:
        lockfile_inventory = load_json(args.lockfile_hashes)
    except (OSError, ValueError) as error:
        failures.append("lockfile hash inventory is unreadable: %s" % error)
        lockfile_inventory = {"entries": []}
    failures.extend(validate_lockfile_inventory(lockfile_inventory))
    if failures:
        for failure in failures:
            print("ci-plan dispatch: %s" % failure, file=sys.stderr)
        return 1
    event, action = args.event, args.action or ""
    paths, paths_error = [], None
    if event == "pull_request":
        paths, paths_error = collect_pull_request_paths(
            args.repo, args.base_sha, args.head_sha, args.merge_sha,
            args.stack_present)
    elif event == "push":
        paths, paths_error = collect_push_paths(args.repo, args.base_sha, args.head_sha)
    mode, reason = event_mode(args.repo, event, action, paths or [], paths_error,
                              args.stack_position, args.stack_size,
                              args.stack_present, inventory)
    # Select hash-backed packages from the full changed-path list before the
    # plan payload can replace an oversized list with a full-suite marker.
    lockfile_selection, _ = lockfile_plan(
        event, paths or [], paths_error, lockfile_inventory["entries"])
    payload = plan_payload(mode, reason, paths or [])
    mode, reason = payload["mode"], payload["reason"]

    pr_actions = ("opened", "synchronize", "reopened", "labeled", "unlabeled")
    pr_default = event == "pull_request" and action in pr_actions
    commit_count = pr_default
    size = pr_default and ",Override: PR Size Check," not in ",%s," % args.labels
    kiro_skip = not paths_error and kiro_only(paths or [])
    non_nix = (pr_default or event == "push") and not kiro_skip
    nix = (pr_default or event == "push") and mode != "off"
    codeql = non_nix
    prek = pr_default or event == "push"
    gitleaks = non_nix
    codeql = codeql or event == "schedule"

    values = {
        "commit-count": str(commit_count).lower(),
        "size": str(size).lower(),
        "codeql": str(codeql).lower(),
        "prek": str(prek).lower(),
        "gitleaks": str(gitleaks).lower(),
        "flake-check": str(nix).lower(),
        "lima-config": str(nix).lower(),
        "area": str(nix).lower(),
        "nix-mode": mode,
        "nix-reason": reason.replace("\\", "\\\\").replace("\r", "\\r").replace("\n", "\\n"),
        "lockfile-hashes": json.dumps(sorted(lockfile_selection),
                                      separators=(",", ":")),
        "lockfile-hashes-triggers": json.dumps(lockfile_selection, sort_keys=True,
                                               separators=(",", ":")),
        "plan": json.dumps(payload, sort_keys=True, separators=(",", ":")),
    }
    if args.github_output:
        with open(args.github_output, "a") as handle:
            for key, value in values.items():
                write_output(handle, key, value)
    summary = summary_lines(payload, None, inventory)
    emit_summary(summary)
    print(json.dumps(values, indent=2, sort_keys=True))
    return 0


def validate_plan_inputs(report, inventory, dag):
    failures = validate_inventory(inventory)
    if not isinstance(report, dict) or report.get("status") != "pass":
        failures.extend(report.get("failures", ["area matrix did not pass"]))
        return failures
    rows = report.get("include")
    if not isinstance(rows, list):
        failures.append("area matrix report has no include list")
        rows = []
    if not isinstance(dag, dict):
        failures.append("area DAG is not an object")
    known = set()
    report_areas = report.get("areas")
    if isinstance(report_areas, list):
        known.update(area for area in report_areas if isinstance(area, str) and area)
    known.update(row.get("area") for row in rows
                 if isinstance(row, dict) and isinstance(row.get("area"), str))
    if isinstance(dag, dict) and known:
        for area, dependencies in dag.items():
            if area not in known:
                failures.append("area DAG names unknown area '%s'" % area)
            if not isinstance(dependencies, list):
                failures.append("area DAG entry '%s' is not a list" % area)
            else:
                for dependency in dependencies:
                    if dependency not in known:
                        failures.append("area '%s' depends on unknown area '%s'"
                                        % (area, dependency))
    policy = report.get("policy")
    if policy is not None:
        if not isinstance(policy, dict):
            failures.append("area matrix policy is not an object")
        else:
            for key in ("omissions", "conditional"):
                entries = policy.get(key, [])
                if not isinstance(entries, list):
                    failures.append("area matrix policy %s is not a list" % key)
                    continue
                for entry in entries:
                    if not isinstance(entry, dict):
                        failures.append("area matrix policy %s entry is not an object" % key)
                        continue
                    if not isinstance(entry.get("area"), str) or not entry["area"]:
                        failures.append("area matrix policy %s entry has no area" % key)
                    if not isinstance(entry.get("system"), str) or not entry["system"]:
                        failures.append("area matrix policy %s entry has no system" % key)
                    if key == "conditional":
                        if not isinstance(entry.get("check"), str) or not entry["check"]:
                            failures.append("area matrix policy conditional entry has no check")
                        triggers = entry.get("triggers")
                        if not isinstance(triggers, list) or not triggers:
                            failures.append("area matrix policy conditional entry has no triggers")
    return failures


def blocked_plan(failures):
    return {"schemaVersion": SCHEMA_VERSION, "status": "fail", "failures": failures}


def root_lists(inventory, names=None):
    selectors = inventory["selectors"]
    candidates = selectors.keys() if names is None else names
    darwin, linux = [], []
    for name in sorted(candidates):
        entry = selectors.get(name)
        if not isinstance(entry, dict) or entry.get("lane") != "root":
            continue
        system = root_system(entry)
        if system == "aarch64-linux":
            linux.append(name)
        elif system == "aarch64-darwin":
            darwin.append(name)
    return darwin, linux


def full_plan(report, inventory, mode, reason, paths):
    root, root_linux = root_lists(inventory)
    rows = report["include"]
    areas = sorted({row["area"] for row in rows})
    return {
        "schemaVersion": SCHEMA_VERSION,
        "status": "pass",
        "mode": mode,
        "reason": reason,
        "paths": paths,
        "areas": {"direct": areas, "dependents": [], "selected": areas},
        "matrix": {"include": rows},
        "areaChecks": bool(rows),
        "rootMode": "full",
        "rootSelectors": root,
        "rootSelectorsLinux": root_linux,
        "rootCompanions": root_companions(inventory, root),
        "rootCompanionsLinux": root_companions(inventory, root_linux),
        "rootDarwin": bool(root),
        "rootLinux": bool(root_linux),
        "limaConfig": True,
        "flyShell": True,
        "rowCount": len(rows),
        "omissions": policy_section(report)["omissions"],
        "fallback": None,
    }


def scoped_plan(report, inventory, dag, paths, reason):
    rows = report["include"]
    known = {row["area"] for row in rows}
    direct, root_names, lanes, unclassified = classify_paths(paths, inventory, known)
    if unclassified:
        fallback = full_plan(report, inventory, "full", reason, paths)
        fallback["reason"] = ("%s is not classified by the planner; running the full suite"
                              % unclassified[0])
        fallback["fallback"] = "unclassified path"
        return fallback
    selected = dependents(dag, direct)
    filtered = [dict(row, checks=list(row.get("checks", [])))
                for row in rows if row["area"] in selected]
    policy = policy_section(report)
    filtered, conditional_omissions = apply_conditional_policy(
        filtered, policy["conditional"], paths)
    static_omissions = [entry for entry in policy["omissions"]
                        if entry.get("area") in selected]
    root, root_linux = root_lists(inventory, root_names)
    return {
        "schemaVersion": SCHEMA_VERSION,
        "status": "pass",
        "mode": "scoped",
        "reason": reason,
        "paths": paths,
        "areas": {"direct": sorted(direct), "dependents": sorted(selected - direct),
                  "selected": sorted(selected)},
        "matrix": {"include": filtered},
        "areaChecks": bool(filtered),
        "rootMode": "scoped" if (root or root_linux) else "none",
        "rootSelectors": root,
        "rootSelectorsLinux": root_linux,
        "rootCompanions": root_companions(inventory, root),
        "rootCompanionsLinux": root_companions(inventory, root_linux),
        "rootDarwin": bool(root),
        "rootLinux": bool(root_linux),
        "limaConfig": "lima-config" in lanes,
        "flyShell": "fly-shell" in lanes,
        "rowCount": len(filtered),
        "omissions": static_omissions + conditional_omissions,
        "fallback": None,
    }


def plan(args):
    inventory = load_json(args.root_checks)
    try:
        report = load_json(args.matrix)
    except (OSError, ValueError) as error:
        return fail_plan(["area matrix report is unreadable: %s" % error], args)
    try:
        payload = load_json(args.plan)
    except (OSError, ValueError) as error:
        return fail_plan(["dispatch plan is unreadable: %s" % error], args)
    try:
        dag = load_json(args.dag)
    except (OSError, ValueError) as error:
        return fail_plan(["area DAG is unreadable: %s" % error], args)
    failures = validate_plan_inputs(report, inventory, dag)
    if failures:
        return fail_plan(failures, args)
    requested = payload.get("mode")
    if requested == "off":
        result = {
            "schemaVersion": SCHEMA_VERSION, "status": "pass", "mode": "off",
            "reason": payload.get("reason", "Nix work is disabled"),
            "paths": [], "areas": {"direct": [], "dependents": [], "selected": []},
            "matrix": {"include": []}, "areaChecks": False, "rootMode": "none",
            "rootSelectors": [], "rootSelectorsLinux": [],
            "rootCompanions": [], "rootCompanionsLinux": [],
            "rootDarwin": False, "rootLinux": False,
            "limaConfig": False, "flyShell": False,
            "rowCount": 0, "omissions": [], "fallback": None,
        }
    elif requested == "full":
        result = full_plan(report, inventory, "full",
                           payload.get("reason", "full suite"), payload.get("paths", []))
    elif requested == "scoped":
        paths = payload.get("paths") or []
        trigger = full_path_reason(paths, inventory)
        if trigger:
            result = full_plan(report, inventory, "full", payload.get("reason", ""), paths)
            result["reason"] = "%s is a full-suite trigger; running the full suite" % trigger
            result["fallback"] = "full-suite path"
        else:
            result = scoped_plan(report, inventory, dag, paths,
                                 payload.get("reason", "scoped"))
    else:
        return fail_plan(["dispatch plan has invalid mode %r" % requested], args)
    if args.github_output:
        with open(args.github_output, "a") as handle:
            write_output(handle, "matrix", json.dumps(result["matrix"], sort_keys=True,
                                                      separators=(",", ":")))
            write_output(handle, "area-checks", str(result["areaChecks"]).lower())
            write_output(handle, "root-mode", result["rootMode"])
            write_output(handle, "root-selectors",
                         json.dumps(result["rootSelectors"], separators=(",", ":")))
            write_output(handle, "root-selectors-linux",
                         json.dumps(result["rootSelectorsLinux"], separators=(",", ":")))
            write_output(handle, "darwin-companions",
                         json.dumps(result["rootCompanions"], separators=(",", ":")))
            write_output(handle, "linux-companions",
                         json.dumps(result["rootCompanionsLinux"],
                                    separators=(",", ":")))
            write_output(handle, "root-darwin", str(result["rootDarwin"]).lower())
            write_output(handle, "root-linux", str(result["rootLinux"]).lower())
            write_output(handle, "lima-config", str(result["limaConfig"]).lower())
            write_output(handle, "fly-shell", str(result["flyShell"]).lower())
    if args.output:
        pathlib.Path(args.output).write_text(json.dumps(result, indent=2, sort_keys=True) + "\n")
    emit_summary(summary_lines(payload, result, inventory))
    print(json.dumps(result, indent=2, sort_keys=True))
    return 0


def fail_plan(failures, args):
    for failure in failures:
        print("ci-plan: %s" % failure, file=sys.stderr)
    result = blocked_plan(failures)
    if args.output:
        pathlib.Path(args.output).write_text(json.dumps(result, indent=2, sort_keys=True) + "\n")
    return 1


def summary_lines(payload, result, inventory):
    lines = ["## CI Nix plan", ""]
    mode = result["mode"] if result else payload.get("mode")
    reason = result["reason"] if result else payload.get("reason")
    lines.append("- Mode: `%s`" % mode)
    lines.append("- Reason: %s" % reason)
    if result is None:
        lines.append("- Changed paths: %d" % len(payload.get("paths", [])))
        return lines
    lines.append("- Direct owners: %s" % (", ".join(result["areas"]["direct"]) or "none"))
    lines.append("- Dependents: %s" % (", ".join(result["areas"]["dependents"]) or "none"))
    lines.append("- Selected areas: %s" % (", ".join(result["areas"]["selected"]) or "none"))
    lines.append("- Area rows: %d (%s)" % (
        result["rowCount"],
        ", ".join("%s/%s" % (row["area"], row["system"]) for row in result["matrix"]["include"])
        or "none"))
    lines.append("- Root mode: `%s` (%d Darwin, %d Linux selectors)" % (
        result["rootMode"], len(result["rootSelectors"]),
        len(result.get("rootSelectorsLinux", []))))
    if result["rootSelectors"]:
        lines.append("- Darwin root selectors: %s" % ", ".join(result["rootSelectors"]))
    if result.get("rootCompanions"):
        companions = ", ".join(result["rootCompanions"])
        lines.append(f"- Darwin root companions: {companions}")
    if result.get("rootSelectorsLinux"):
        lines.append("- Linux root selectors: %s"
                     % ", ".join(result["rootSelectorsLinux"]))
    if result.get("rootCompanionsLinux"):
        companions = ", ".join(result["rootCompanionsLinux"])
        lines.append(f"- Linux root companions: {companions}")
    lines.append("- Dedicated lanes: %s" % (", ".join(
        lane for lane, enabled in (("lima-config", result["limaConfig"]),
                                   ("fly-shell", result["flyShell"])) if enabled) or "none"))
    omissions = result.get("omissions") or []
    if omissions:
        lines.append("- Policy omissions: %s" % "; ".join(
            omission_label(entry) for entry in omissions))
    if result.get("fallback"):
        lines.append("- Fallback: %s" % result["fallback"])
    return lines


def emit_summary(lines):
    path = os.environ.get("GITHUB_STEP_SUMMARY")
    if not path:
        return
    with open(path, "a") as handle:
        handle.write("\n".join(lines) + "\n")


def check_inventory(args):
    inventory = load_json(args.inventory)
    failures = validate_inventory(inventory, args.system)
    live = load_json(args.live)
    if not isinstance(live, list) or any(not isinstance(name, str) for name in live):
        failures.append("live check inventory is not a list of names")
        live = []
    selectors = inventory.get("selectors", {}) if isinstance(inventory, dict) else {}
    live_set = set(live)
    ignored = set()
    if args.system == "aarch64-linux":
        ignored = set(inventory.get("linuxIgnored", {}))
        for name in sorted(ignored - live_set):
            failures.append("linuxIgnored check '%s' is not live on aarch64-linux" % name)
    for name in sorted((live_set - set(selectors)) - ignored):
        failures.append("live check '%s' is missing from the root check inventory" % name)
    target = {
        name for name, entry in selectors.items()
        if isinstance(entry, dict) and entry.get("lane") == "root"
        and root_system(entry) == args.system
    }
    for name in sorted(target - live_set):
        failures.append("inventory selector '%s' is not live on %s"
                        % (name, args.system))
    live_apps = None
    if args.live_apps:
        live_apps = load_json(args.live_apps)
        if not isinstance(live_apps, list) or any(
                not isinstance(name, str) for name in live_apps):
            failures.append("live app inventory is not a list of names")
            live_apps = None
        else:
            live_apps = set(live_apps)
    if live_apps is not None:
        for name in sorted(target & live_set):
            for companion in selector_companions(selectors[name]):
                if companion not in live_apps:
                    failures.append(
                        f"companion '{companion}' for selector '{name}' is not "
                        f"live as an app on {args.system}")
    try:
        build_filter = re.compile(inventory.get("buildFilter", "$^"))
    except (re.error, TypeError):
        build_filter = re.compile("$^")
    for name, entry in sorted(selectors.items()):
        filtered = bool(build_filter.match(name))
        lane = entry.get("lane")
        if lane == "root" and filtered:
            failures.append("root selector '%s' matches the build filter" % name)
        if lane in ("excluded", "lima-config") and not filtered:
            failures.append("excluded selector '%s' does not match the build filter" % name)
    if failures:
        for failure in failures:
            print("ci-plan check-inventory: %s" % failure, file=sys.stderr)
        return 1
    print("ci-plan check-inventory: %d live checks match the inventory" % len(live_set))
    return 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)

    dispatch_parser = commands.add_parser("dispatch", help="collect changed paths and select a mode")
    dispatch_parser.add_argument("--repo", default=".")
    dispatch_parser.add_argument("--root-checks", default=".github/ci-root-checks.json")
    dispatch_parser.add_argument("--lockfile-hashes",
                                 default=".github/ci-lockfile-hashes.json")
    dispatch_parser.add_argument("--event", default=os.environ.get("EVENT_NAME", ""))
    dispatch_parser.add_argument("--action", default=os.environ.get("ACTION", ""))
    dispatch_parser.add_argument("--labels", default=os.environ.get("LABELS", ""))
    dispatch_parser.add_argument("--pr-author", default=os.environ.get("PR_AUTHOR", ""))
    dispatch_parser.add_argument("--stack-position", default=os.environ.get("STACK_POSITION", ""))
    dispatch_parser.add_argument("--stack-size", default=os.environ.get("STACK_SIZE", ""))
    dispatch_parser.add_argument("--stack-present", action="store_true",
                                 default=os.environ.get("STACK_PRESENT", "").lower() == "true")
    dispatch_parser.add_argument("--base-sha", default=os.environ.get("BASE_SHA", ""))
    dispatch_parser.add_argument("--head-sha", default=os.environ.get("HEAD_SHA", ""))
    dispatch_parser.add_argument("--merge-sha", default=os.environ.get("MERGE_SHA", ""))
    dispatch_parser.add_argument("--system", default="aarch64-darwin")
    dispatch_parser.add_argument("--github-output")

    plan_parser = commands.add_parser("plan", help="filter a validated area matrix and root checks")
    plan_parser.add_argument("--root-checks", default=".github/ci-root-checks.json")
    plan_parser.add_argument("--plan", required=True)
    plan_parser.add_argument("--matrix", required=True)
    plan_parser.add_argument("--dag", required=True)
    plan_parser.add_argument("--output")
    plan_parser.add_argument("--github-output")

    inventory_parser = commands.add_parser(
        "check-inventory", help="compare live selector names with the inventory")
    inventory_parser.add_argument("--inventory", default=".github/ci-root-checks.json")
    inventory_parser.add_argument("--live", required=True)
    inventory_parser.add_argument("--live-apps",
                                   help="JSON list of live app names for companion validation")
    inventory_parser.add_argument("--system", default="aarch64-darwin")

    verify_parser = commands.add_parser(
        "verify-lockfile-hashes",
        help="rebuild dependency outputs so Nix checks the declared hashes")
    verify_parser.add_argument("--root", default=".")
    verify_parser.add_argument("--inventory", default=".github/ci-lockfile-hashes.json")
    verify_parser.add_argument("--packages", required=True,
                               help="JSON list of package IDs from dispatch")
    verify_parser.add_argument("--triggers", default="{}",
                               help="JSON object mapping IDs to changed paths")
    verify_parser.add_argument("--run-id", default="local")
    verify_parser.add_argument("--system", default="aarch64-darwin")
    verify_parser.add_argument("--nix", default="nix")

    args = parser.parse_args(argv)
    if args.command == "dispatch":
        return dispatch(args)
    if args.command == "plan":
        return plan(args)
    if args.command == "verify-lockfile-hashes":
        return verify_lockfile_hashes(args)
    return check_inventory(args)


if __name__ == "__main__":
    sys.exit(main())
