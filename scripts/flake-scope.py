#!/usr/bin/env python3
"""Validate area manifests, lock identities, and dependency manifest coverage.

The rule is stdlib-only and offline. Importable functions accept synthetic lock
graphs, manifests, checks inventories, and Dependabot text; the CLI validates a
checkout with ``python3 scripts/flake-scope.py validate --root .``.

Once areas exist the CLI also needs their inventories: ``--checks`` and
``--dag``. Task 9 registers the first real area and task 11 supplies the CI
matrix; those slices must provide the inventories. Zero areas validates
without either.

An area is a directory under ``flakes/`` with ``area.json``, ``flake.nix``, and
``flake.lock``, registered in the root lock as input ``area-<id>``. Nested
lock+manifest pairs under ``flakes/`` (for example an area-owned consumer
fixture) must also be Dependabot-covered. Lock edges
resolve through each graph's ``root``, input names, ``follows`` chains, and
local ``parent`` edges. Identities compare type, repository or URL, rev when
present, subdirectory ``dir``, and narHash -- never generated node labels.
Missing pins, ambiguous
local edges, dependencies on root, reversed DAG edges, unregistered production
areas, unsupported systems, uncovered manifests, and a ``nixtest`` pin that
drifts from the root fail with an actionable name. An area that declares
``nixtest`` must follow the root pin in composition, and the Fly consumer
fixture must capture that same identity from the full source tree
(``tests/fly-app/fixture/flake.lock``). Intentional distinct pins are not
normalized.

The ``matrix`` command derives GitHub Actions ``include`` rows for the
registered areas. It uses the same validation as ``validate`` plus the
explicit checks/DAG inventories, maps each declared system to a native runner,
and fails by name when an area manifest is missing, a declared system has no
eligible shards, or a system has no runner mapping. A system with a documented
builder exception (``x86_64-darwin`` here) produces no row and is recorded as
an exception, never a pass. Zero eligible rows is an error.

Both commands accept a reviewed CI execution policy. The policy can omit a
declared system row or individual checks only with a coverage destination or
reason; the complete inventory is validated before any row is filtered, and a
scheduled row must keep at least one check.
"""

import argparse
import json
import pathlib
import sys

SCHEMA_VERSION = 1
ROOT_SYSTEMS = ("aarch64-darwin", "x86_64-darwin", "aarch64-linux")
COOLDOWN_DAYS = 7
AREA_PREFIX = "area-"
# Native hosted runners for the supported CI systems. x86_64-darwin has no CI
# lane in this matrix; the design records that as a named builder exception
# instead of claiming an ARM job proves it.
DEFAULT_RUNNERS = {
    "aarch64-darwin": "macos-latest",
    "aarch64-linux": "ubuntu-24.04-arm",
}
DEFAULT_RUNNER_EXCEPTIONS = {
    "x86_64-darwin": "named builder exception: current CI has no "
    "x86_64-darwin lane and its checks are not built or reported as passed",
}
MATRIX_LANE = "area"
# Design "Lock handling" keeps these leaves distinct by design; only the
# first three can appear as direct area inputs, the rest stay nested.
DISTINCT_PINS = frozenset(("nixpkgs-image", "rsync34", "nix-stock"))
# Reviewed, shrink-only baseline of shared pins that an area still pins by a
# literal rev in its standalone input while root tracks the pin by bare or
# branch ref. Remove a name only after every area that declares it uses the
# root input spec; any other rev pin fails below.
LEGACY_REV_PINNED_SHARED_PINS = frozenset((
    "home-manager", "nix-snapshotter", "nixneovimplugins", "nixpkgs",
    "nixpkgs-unstable", "nixvim", "stylix",
))
IDENTITY_KEYS = ("type", "owner", "repo", "url", "rev", "dir", "narHash")
# The test-only Nixtest source every migrated area declares. Each area pin must
# match the root pin and follow it in composition; the Fly consumer fixture
# captures the whole tree, so it must record the same identity.
NIXTEST_PIN = "nixtest"
FLY_FIXTURE_DIR = "tests/fly-app/fixture"
FLY_FIXTURE_CAPTURE = "../../.."


def read_json(path):
    return json.loads(pathlib.Path(path).read_text())


def read_inventory(path, flag):
    try:
        return read_json(path)
    except OSError as error:
        msg = f"{flag} {path} is unreadable: {error}"
        raise ValueError(msg) from error
    except ValueError as error:
        msg = f"{flag} {path} is invalid JSON: {error}"
        raise ValueError(msg) from error


def normalize_path(value):
    if not isinstance(value, str):
        return None
    parts = []
    for part in pathlib.PurePosixPath(value).parts:
        if part in ("", "."):
            continue
        if part == ".." and parts and parts[-1] != "..":
            parts.pop()
        else:
            parts.append(part)
    return "/".join(parts) or "."


def pin_identity(node):
    if not isinstance(node, dict):
        return None
    locked = node.get("locked")
    if not isinstance(locked, dict) or locked.get("type") == "path":
        return None
    identity = {key: str(locked[key]) for key in IDENTITY_KEYS
                if key in locked and locked[key] is not None}
    return identity or None


def describe_identity(identity):
    if not identity:
        return "no external identity"
    source = identity.get("url") or "/".join(
        part for part in (identity.get("owner"), identity.get("repo")) if part
    ) or identity.get("type") or "unknown"
    details = [source]
    if identity.get("rev"):
        details.append("rev={}".format(identity["rev"]))
    if identity.get("dir"):
        details.append("dir={}".format(identity["dir"]))
    if identity.get("narHash"):
        details.append("narHash={}".format(identity["narHash"]))
    return " ".join(details)


def _resolve_value(lock, value, trail):
    nodes = lock.get("nodes", {})
    if isinstance(value, str):
        return (value, None) if value in nodes else (None, f"missing pin node '{value}'")
    if isinstance(value, list):
        current = lock.get("root", "root")
        for name in value:
            if not isinstance(name, str):
                return None, f"invalid follows chain {value!r}"
            node = nodes.get(current)
            if not isinstance(node, dict):
                return None, f"follows chain {value!r} visits missing node '{current}'"
            inputs = node.get("inputs", {})
            if name not in inputs:
                return None, f"follows chain {value!r} has no input '{name}' on node '{current}'"
            key = (current, name)
            if key in trail:
                return None, f"follows chain cycle at '{current}' input '{name}'"
            target, error = _resolve_value(lock, inputs[name], trail + (key,))
            if error:
                return None, error
            current = target
        return current, None
    return None, f"invalid input edge {value!r}"


def resolve_input(lock, owner, input_name):
    node = lock.get("nodes", {}).get(owner)
    if not isinstance(node, dict):
        return {"error": f"missing node '{owner}'"}
    inputs = node.get("inputs", {})
    if input_name not in inputs:
        return {"error": f"node '{owner}' has no input '{input_name}'"}
    target, error = _resolve_value(lock, inputs[input_name], ((owner, input_name),))
    if error:
        return {"error": error}
    if target == lock.get("root", "root"):
        return {"error": f"input '{input_name}' on '{owner}' depends on root",
                "dependsOnRoot": True}
    target_node = lock["nodes"][target]
    locked = target_node.get("locked", {})
    if not isinstance(locked, dict):
        locked = {}
    return {
        "node": target,
        "identity": pin_identity(target_node),
        "local": locked.get("type") == "path",
        "path": locked.get("path"),
        "parent": target_node.get("parent"),
    }


def direct_inputs(lock):
    node = lock.get("nodes", {}).get(lock.get("root", "root"), {})
    inputs = node.get("inputs", {}) if isinstance(node, dict) else {}
    return inputs if isinstance(inputs, dict) else {}


def node_consumers(lock):
    nodes, root, consumers = lock.get("nodes", {}), lock.get("root", "root"), {}
    stack = [(root, [])]
    while stack:
        current, path = stack.pop()
        node = nodes.get(current)
        if not isinstance(node, dict):
            continue
        for value in node.get("inputs", {}).values():
            if not isinstance(value, str) or value not in nodes or value == root:
                continue
            consumers.setdefault(value, [])
            if path not in consumers[value]:
                consumers[value].append(path)
                stack.append((value, path + [value]))
    return consumers


def graph_errors(lock, label):
    nodes, root = lock.get("nodes"), lock.get("root")
    if not isinstance(nodes, dict) or not isinstance(root, str) or root not in nodes:
        return [f"{label}: root node is missing"]
    errors, consumers = [], node_consumers(lock)
    for node_name in sorted(nodes):
        node = nodes[node_name]
        if not isinstance(node, dict):
            errors.append(f"{label}: node '{node_name}' is not an object")
            continue
        if node_name != root and not isinstance(node.get("locked"), dict):
            errors.append(f"{label}: missing pin '{node_name}' (node has no locked identity)")
        for input_name in sorted(node.get("inputs", {})):
            result = resolve_input(lock, node_name, input_name)
            if result.get("error"):
                errors.append("{}: {}".format(label, result["error"]))
        locked = node.get("locked", {})
        if isinstance(locked, dict) and locked.get("type") == "path":
            parent, claims = node.get("parent"), consumers.get(node_name, [])
            if not isinstance(parent, list) or len(claims) != 1 or parent != claims[0]:
                errors.append(
                    f"{label}: ambiguous local edge for '{node_name}': parent {parent!r} does not match the unique "
                    f"consumer path {claims[0] if len(claims) == 1 else claims!r}")
    return errors


def registered_area_inputs(root_lock):
    registered, errors = {}, []
    nodes, root = root_lock.get("nodes", {}), root_lock.get("root")
    if not isinstance(nodes.get(root), dict):
        return registered, ["root flake.lock: root node is missing"]
    for name in sorted(nodes[root].get("inputs", {})):
        if not name.startswith(AREA_PREFIX):
            continue
        area_id, value = name[len(AREA_PREFIX):], nodes[root]["inputs"][name]
        if not isinstance(value, str):
            errors.append(f"root flake.lock: ambiguous local edge for input '{name}' "
                          f"(expected one path node, got follows chain {value!r})")
            continue
        node = nodes.get(value)
        if not isinstance(node, dict):
            errors.append(f"root flake.lock: missing pin '{value}' for registered area input '{name}'")
            continue
        locked = node.get("locked", {})
        path = normalize_path(locked.get("path")) if (
            isinstance(locked, dict) and locked.get("type") == "path") else None
        expected = "flakes/" + area_id
        if path != expected:
            errors.append(f"root flake.lock: registered input '{name}' points to {path or locked!r}, expected '{expected}'")
        if node.get("parent") != []:
            errors.append("root flake.lock: ambiguous local edge for '{}': parent {!r}, expected []".format(name, node.get("parent")))
        registered[area_id] = {"input": name, "node": value, "path": path}
    return registered, errors


def validate_area_manifest(area_id, manifest, checks, registered, systems):
    if not isinstance(manifest, dict):
        return [f"area '{area_id}': area.json is not an object"]
    errors, declared_id = [], manifest.get("id")
    if declared_id != area_id:
        errors.append(f"area '{area_id}': area.json id {declared_id!r} does not match directory '{area_id}'")
    system_list = manifest.get("systems")
    if not isinstance(system_list, list) or not system_list:
        errors.append(f"area '{area_id}': area.json systems must be a nonempty list")
        system_list = []
    invalid = [value for value in system_list if not isinstance(value, str)]
    if invalid:
        errors.append(f"area '{area_id}': area.json systems contain non-string values {invalid!r}")
    system_list = [value for value in system_list if isinstance(value, str)]
    if len(set(system_list)) != len(system_list):
        errors.append(f"area '{area_id}': area.json systems must not repeat a system")
    unsupported = [value for value in system_list if value not in systems]
    if unsupported:
        errors.append("area '{}': area.json declares unsupported system(s) {}; root supports {}".format(area_id, ", ".join(unsupported), ", ".join(systems)))
    if area_id not in registered:
        errors.append(f"area '{area_id}' is an unregistered production area; root flake.lock must "
                      f"register input '{AREA_PREFIX}{area_id}'")
    if checks is None:
        errors.append(f"area '{area_id}': no checks inventory provided; pass --checks once areas "
                      "exist (task 9/11 supplies the inventory) to validate area.json systems "
                      "against checks")
        return errors
    if not isinstance(checks, dict):
        errors.append(f"area '{area_id}': checks inventory is not an object")
        return errors
    declared = set(system_list)
    for system in system_list:
        names = checks.get(system)
        if not isinstance(names, list) or not names:
            errors.append(f"area '{area_id}': area.json declares system '{system}' but checks has no checks "
                          "there")
        elif any(not isinstance(name, str) or not name for name in names):
            errors.append(f"area '{area_id}': checks for system '{system}' contain an empty or non-string "
                          "name")
    for system, names in checks.items():
        if names and system not in declared:
            errors.append(f"area '{area_id}': checks exposes system '{system}' but area.json does not declare "
                          "it")
    return errors


POLICY_SCHEMA_VERSION = 1
POLICY_TOP_KEYS = frozenset(("schemaVersion", "areas"))
POLICY_AREA_KEYS = frozenset(("systems", "checks"))
POLICY_SYSTEM_KEYS = frozenset(("run", "coverage", "reason"))
POLICY_CHECK_KEYS = frozenset(("run", "triggers", "coverage", "reason"))


def policy_text(value):
    return isinstance(value, str) and value.strip() != ""


def policy_omission_detail(errors, label, entry):
    coverage, reason = entry.get("coverage"), entry.get("reason")
    if not policy_text(coverage) and not policy_text(reason):
        errors.append(f"{label}: omission requires a coverage destination or reason")
        return
    for key, value in (("coverage", coverage), ("reason", reason)):
        if value is not None and not policy_text(value):
            errors.append(f"{label}: {key} must be a nonempty string")


def validate_policy(policy, areas, checks, systems):
    """Validate a CI execution policy against the complete area inventory.

    The policy is sparse: an area or system without an entry keeps its full
    inventory row. An omitted system or check needs a reviewed coverage
    destination or reason, and a scheduled row must keep at least one static
    check. Returns ``(errors, normalized)``.
    """
    errors = []
    normalized = {"systems": {}, "checks": {}}
    if not isinstance(policy, dict):
        return ["area policy is not an object"], normalized
    unknown = sorted(set(policy) - POLICY_TOP_KEYS)
    if unknown:
        errors.append("area policy has unknown top-level key(s) {}".format(", ".join(unknown)))
    if policy.get("schemaVersion") != POLICY_SCHEMA_VERSION:
        errors.append(f"area policy schemaVersion must be {POLICY_SCHEMA_VERSION}")
    entries = policy.get("areas")
    if not isinstance(entries, dict):
        errors.append("area policy areas must be an object")
        return errors, normalized
    area_by_id = {area["id"]: area for area in areas}
    for area_id in sorted(entries):
        entry = entries[area_id]
        label = f"area policy '{area_id}'"
        if area_id not in area_by_id:
            errors.append(f"{label} is not a registered area")
            continue
        if not isinstance(entry, dict):
            errors.append(f"{label} is not an object")
            continue
        unknown = sorted(set(entry) - POLICY_AREA_KEYS)
        if unknown:
            errors.append("{} has unknown key(s) {}".format(label, ", ".join(unknown)))
        declared = set(area_by_id[area_id].get("systems", []))
        area_checks = checks.get(area_id, {}) if isinstance(checks, dict) else {}
        system_entries = entry.get("systems") or {}
        if not isinstance(system_entries, dict):
            errors.append(f"{label} systems must be an object")
            system_entries = {}
        omitted_systems = set()
        for system in sorted(system_entries):
            disposition = system_entries[system]
            system_label = f"{label} system '{system}'"
            if system not in systems:
                errors.append(f"{system_label} is not a supported root system")
                continue
            if system not in declared:
                errors.append(f"{system_label} is not declared by the area")
                continue
            if not isinstance(disposition, dict):
                errors.append(f"{system_label} is not an object")
                continue
            unknown = sorted(set(disposition) - POLICY_SYSTEM_KEYS)
            if unknown:
                errors.append("{} has unknown key(s) {}".format(system_label, ", ".join(unknown)))
            run = disposition.get("run")
            if not isinstance(run, bool):
                errors.append(f"{system_label} run must be a boolean")
                continue
            if run:
                for key in ("coverage", "reason"):
                    value = disposition.get(key)
                    if value is not None and not policy_text(value):
                        errors.append(f"{system_label} {key} must be a nonempty string")
            else:
                policy_omission_detail(errors, system_label, disposition)
                omitted_systems.add(system)
            normalized["systems"].setdefault(area_id, {})[system] = {
                "run": run,
                "coverage": disposition.get("coverage"),
                "reason": disposition.get("reason"),
            }
        check_entries = entry.get("checks") or {}
        if not isinstance(check_entries, dict):
            errors.append(f"{label} checks must be an object")
            check_entries = {}
        for system in sorted(check_entries):
            system_label = f"{label} system '{system}'"
            if system in omitted_systems:
                errors.append(f"{system_label} is omitted at the system level and must not declare check "
                              "dispositions")
                continue
            if system not in systems:
                errors.append(f"{system_label} is not a supported root system")
                continue
            if system not in declared:
                errors.append(f"{system_label} is not declared by the area")
                continue
            inventory = area_checks.get(system)
            if not isinstance(inventory, list) or not inventory:
                errors.append(f"{system_label} has no checks in the inventory")
                continue
            dispositions = check_entries[system]
            if not isinstance(dispositions, dict):
                errors.append(f"{system_label} check dispositions must be an object")
                continue
            for check in sorted(dispositions):
                disposition = dispositions[check]
                check_label = f"{system_label} check '{check}'"
                if check not in inventory:
                    errors.append(f"{check_label} is not in the checks inventory")
                    continue
                if not isinstance(disposition, dict):
                    errors.append(f"{check_label} is not an object")
                    continue
                unknown = sorted(set(disposition) - POLICY_CHECK_KEYS)
                if unknown:
                    errors.append("{} has unknown key(s) {}".format(check_label, ", ".join(unknown)))
                run = disposition.get("run")
                if not isinstance(run, bool):
                    errors.append(f"{check_label} run must be a boolean")
                    continue
                triggers = disposition.get("triggers")
                trigger_list = []
                if triggers is not None:
                    if run:
                        errors.append(f"{check_label} triggers are only allowed for an omitted check")
                    elif not isinstance(triggers, list) or not triggers:
                        errors.append(f"{check_label} triggers must be a nonempty list of path globs")
                    elif any(not policy_text(trigger) for trigger in triggers):
                        errors.append(f"{check_label} triggers must be nonempty strings")
                    else:
                        trigger_list = list(triggers)
                if not run:
                    policy_omission_detail(errors, check_label, disposition)
                normalized["checks"].setdefault(area_id, {}).setdefault(system, {})[check] = {
                    "run": run,
                    "triggers": trigger_list,
                    "coverage": disposition.get("coverage"),
                    "reason": disposition.get("reason"),
                }
    for area_id, area in sorted(area_by_id.items()):
        area_checks = checks.get(area_id, {}) if isinstance(checks, dict) else {}
        for system in sorted(area.get("systems", [])):
            if system not in systems:
                continue
            if normalized["systems"].get(area_id, {}).get(system, {}).get("run") is False:
                continue
            names = area_checks.get(system)
            if not isinstance(names, list) or not names:
                continue
            dispositions = normalized["checks"].get(area_id, {}).get(system, {})
            remaining = [
                name for name in names
                if not (dispositions.get(name, {}).get("run") is False
                        and not dispositions.get(name, {}).get("triggers"))
            ]
            if not remaining:
                errors.append(f"area policy '{area_id}' system '{system}' has no scheduled checks after "
                              "policy; omit the system or keep at least one check")
    return errors, normalized


def shared_pin_errors(area_id, area_lock, root_lock):
    errors, root_names = [], set(direct_inputs(root_lock))
    for name in sorted(direct_inputs(area_lock)):
        if (not isinstance(name, str) or name.startswith(AREA_PREFIX)
                or name in DISTINCT_PINS or name not in root_names):
            continue
        standalone = resolve_input(area_lock, area_lock.get("root", "root"), name)
        root_pin = resolve_input(root_lock, root_lock.get("root", "root"), name)
        if standalone.get("error") or root_pin.get("error"):
            continue
        if standalone["identity"] is None or root_pin["identity"] is None:
            continue
        if standalone["identity"] != root_pin["identity"]:
            errors.append("area '{}': shared pin '{}' drift between standalone ({}) and root "
                          "({}) identity".format(area_id, name, describe_identity(standalone["identity"]),
                                             describe_identity(root_pin["identity"])))
    return errors


def original_spec(lock, node_name):
    node = lock.get("nodes", {}).get(node_name)
    original = node.get("original") if isinstance(node, dict) else None
    return original if isinstance(original, dict) else None


def rev_pinned_shared_pin_errors(area_id, area_lock, root_lock):
    """Reject an area that pins a shared pin by rev where root tracks a ref."""
    errors, root_names = [], set(direct_inputs(root_lock))
    for name in sorted(direct_inputs(area_lock)):
        if (not isinstance(name, str) or name.startswith(AREA_PREFIX)
                or name in DISTINCT_PINS or name not in root_names
                or name in LEGACY_REV_PINNED_SHARED_PINS):
            continue
        standalone = resolve_input(area_lock, area_lock.get("root", "root"), name)
        root_pin = resolve_input(root_lock, root_lock.get("root", "root"), name)
        if standalone.get("error") or root_pin.get("error"):
            continue
        area_spec = original_spec(area_lock, standalone["node"])
        root_spec = original_spec(root_lock, root_pin["node"])
        if not area_spec or not root_spec:
            continue
        rev = area_spec.get("rev")
        if not rev or root_spec.get("rev"):
            continue
        errors.append(f"area '{area_id}': shared pin '{name}' pins rev '{rev}' in its "
                      f"standalone input while root tracks '{name}' without a rev; use the root "
                      f"input spec (bare ref or ref) so one lock update moves both")
    return errors


def composed_shared_pin_errors(area_id, root_lock, node_name):
    errors, root_name = [], root_lock.get("root", "root")
    root_names = set(direct_inputs(root_lock))
    node = root_lock.get("nodes", {}).get(node_name, {})
    for name in sorted(node.get("inputs", {})):
        if (not isinstance(name, str) or name.startswith(AREA_PREFIX)
                or name in DISTINCT_PINS or name not in root_names):
            continue
        composed = resolve_input(root_lock, node_name, name)
        root_pin = resolve_input(root_lock, root_name, name)
        if composed.get("error") or root_pin.get("error"):
            continue
        if composed["identity"] is None or root_pin["identity"] is None:
            continue
        if composed["identity"] != root_pin["identity"]:
            errors.append("area '{}': shared pin '{}' drift in root composition ({}) against "
                          "root ({}) identity".format(area_id, name, describe_identity(composed["identity"]),
                                                  describe_identity(root_pin["identity"])))
    return errors


def nixtest_identity(lock):
    """Return the ``nixtest`` identity a lock records, or ``None`` when absent."""
    if NIXTEST_PIN not in direct_inputs(lock):
        return None
    return resolve_input(lock, lock.get("root", "root"), NIXTEST_PIN).get("identity")


def nixtest_pin_errors(area_id, area_lock, root_lock, node_name):
    """Require an area's ``nixtest`` input to follow the root pin in composition.

    ``shared_pin_errors``/``composed_shared_pin_errors`` already fail on an
    identity drift; this adds the follows edge the generic rule treats as optional.
    """
    if nixtest_identity(area_lock) is None:
        return []
    if nixtest_identity(root_lock) is None:
        return [(f"area '{area_id}': declares '{NIXTEST_PIN}' but root flake.lock has no "
                 f"'{NIXTEST_PIN}' pin")]
    node = root_lock.get("nodes", {}).get(node_name)
    inputs = node.get("inputs") if isinstance(node, dict) else None
    edge = inputs.get(NIXTEST_PIN) if isinstance(inputs, dict) else None
    if edge != [NIXTEST_PIN]:
        return [(f"area '{area_id}': root composition input '{NIXTEST_PIN}' must "
                 f"follow root '{NIXTEST_PIN}' (found {edge!r})")]
    return []


def fly_fixture_pin(root, root_lock):
    """Return ``(record, errors)`` for the Fly consumer's locked full capture."""
    root_pin = nixtest_identity(root_lock)
    if root_pin is None:
        return None, []
    fixture = pathlib.Path(root) / FLY_FIXTURE_DIR / "flake.lock"
    record = {"path": str(fixture), "capture": None, "identity": None}
    if not fixture.is_file():
        return record, [(f"Fly consumer fixture {fixture} is missing; the consumer must "
                         "capture the full source tree")]
    try:
        fixture_lock = read_json(fixture)
    except (OSError, ValueError) as error:
        return record, [f"Fly consumer fixture {fixture} is unreadable: {error}"]
    if not isinstance(fixture_lock, dict) or not isinstance(fixture_lock.get("nodes"), dict):
        return record, [f"Fly consumer fixture {fixture} is not a lock graph"]
    errors = []
    capture = resolve_input(fixture_lock, fixture_lock.get("root", "root"), "repo")
    if capture.get("error"):
        errors.append(f"Fly consumer fixture {fixture}: {capture['error']}")
    else:
        record["capture"] = normalize_path(capture.get("path"))
        if record["capture"] != FLY_FIXTURE_CAPTURE:
            errors.append(f"Fly consumer fixture {fixture} must capture the full source "
                          f"tree ({FLY_FIXTURE_CAPTURE}), found {record['capture']!r}")
    record["identity"] = pin_identity(fixture_lock["nodes"].get(NIXTEST_PIN))
    if record["identity"] != root_pin:
        errors.append(
            f"Fly consumer fixture {fixture} {NIXTEST_PIN} pin drift: capture "
            f"({describe_identity(record['identity'])}) does not match root "
            f"({describe_identity(root_pin)})")
    return record, errors


def area_lock_edges(area_id, lock, area_ids):
    deps, errors, known = set(), [], set(area_ids)
    root = lock.get("root", "root")
    for input_name in sorted(direct_inputs(lock)):
        result = resolve_input(lock, root, input_name)
        if result.get("error") or not result.get("local"):
            continue
        raw = result.get("path")
        path = normalize_path(raw)
        if path is None:
            continue
        if isinstance(raw, str) and pathlib.PurePosixPath(raw).is_absolute():
            errors.append(f"area '{area_id}': input '{input_name}' has absolute local path '{raw}'; local inputs "
                          "must stay inside the area tree or point at '../<registered-area>'")
            continue
        if path == "." or not path.startswith(".."):
            continue
        if path == ".." or path == "../.." or path.startswith("../../"):
            errors.append(f"area '{area_id}': input '{input_name}' depends on root ({path}); reversed area->root edge")
            continue
        parts = path.split("/")
        if len(parts) == 2 and parts[1] in known:
            deps.add(parts[1])
        else:
            errors.append(f"area '{area_id}': input '{input_name}' points to '{path}', which is not a registered area")
    return deps, errors


def composed_area_edges(area_id, lock, node_name, registered):
    deps, errors = set(), []
    node = lock.get("nodes", {}).get(node_name, {})
    for input_name in sorted(node.get("inputs", {})):
        if not isinstance(input_name, str) or not input_name.startswith(AREA_PREFIX):
            continue
        dep = input_name[len(AREA_PREFIX):]
        result = resolve_input(lock, node_name, input_name)
        if result.get("error"):
            continue
        if not result.get("local"):
            errors.append(f"area '{area_id}': dependency input '{input_name}' is not a local path edge")
            continue
        path, expected = normalize_path(result.get("path")), "flakes/" + dep
        if path != expected:
            errors.append(f"area '{area_id}': input '{input_name}' points to {path!r}, expected '{expected}'")
        if dep not in registered:
            errors.append(f"area '{area_id}': dependency '{dep}' is not a registered production area")
        deps.add(dep)
    return deps, errors


def dag_errors(edges, dag):
    errors, declared = [], dag if isinstance(dag, dict) else {}
    for owner in sorted(edges):
        allowed = declared.get(owner, [])
        allowed = set(allowed) if isinstance(allowed, list) else set()
        for dep in sorted(edges[owner]):
            if dep in allowed:
                continue
            reverse = declared.get(dep, [])
            reverse = set(reverse) if isinstance(reverse, list) else set()
            if owner in reverse:
                errors.append(f"area '{owner}' depends on '{dep}', which reverses the declared DAG "
                              f"('{dep}' -> '{owner}' is declared)")
            else:
                errors.append(f"area '{owner}' depends on '{dep}', which is not a declared sibling "
                              "dependency")
    return errors


def unquote(value):
    value = value.strip()
    return value[1:-1] if len(value) >= 2 and value[0] == value[-1] and value[0] in "'\"" else value


def parse_dependabot_entries(text):
    entries, entry, section = [], None, None
    for raw in text.splitlines():
        if not raw.strip() or raw.lstrip().startswith("#"):
            continue
        indent, line = len(raw) - len(raw.lstrip()), raw.strip()
        if line.startswith("- "):
            item = line[2:].strip()
            if indent == 2 and item.startswith("package-ecosystem:"):
                entry = {"ecosystem": unquote(item.partition(":")[2]), "directories": [],
                         "directory": None, "cooldown": {}}
                entries.append(entry)
                section = None
            elif indent == 6 and section == "directories" and entry is not None:
                entry["directories"].append(unquote(item))
            continue
        if entry is None:
            continue
        key, _, value = line.partition(":")
        key, value = key.strip(), unquote(value)
        if indent == 4:
            if value:
                entry[key], section = value, None
            else:
                section = key
        elif indent == 6 and section == "cooldown":
            entry["cooldown"][key] = value
    return entries


def normalize_directory(value):
    value = (value or "").strip()
    if not value:
        return ""
    if not value.startswith("/"):
        value = "/" + value
    return value if value == "/" else value.rstrip("/")


def directory_coverage_errors(wanted, dependabot_text, cooldown_days=COOLDOWN_DAYS):
    """Require each ``(label, directory)`` pair to be Dependabot nix-covered."""
    entries = [entry for entry in parse_dependabot_entries(dependabot_text)
               if entry["ecosystem"] == "nix"]
    errors = []
    for label, directory in sorted(wanted):
        entry = None
        for candidate in entries:
            directories = list(candidate.get("directories", []))
            if candidate.get("directory"):
                directories.append(candidate["directory"])
            if directory in {normalize_directory(value) for value in directories}:
                entry = candidate
                break
        if entry is None:
            errors.append(f"{label}: {directory} is not covered by a Dependabot nix entry")
            continue
        days = entry["cooldown"].get("default-days")
        if days is None:
            errors.append(f"{label}: Dependabot nix entry for {directory} has no cooldown; "
                          f"expected at least {cooldown_days} days")
            continue
        try:
            days = int(days)
        except (TypeError, ValueError):
            errors.append(f"{label}: Dependabot nix entry for {directory} has non-numeric cooldown {days!r}")
            continue
        if days < cooldown_days:
            errors.append(f"{label}: Dependabot nix entry for {directory} cools down for "
                          f"{days} days, expected at least {cooldown_days} days")
    return errors


def manifest_coverage_errors(area_ids, dependabot_text, cooldown_days=COOLDOWN_DAYS):
    return directory_coverage_errors(
        [(f"area '{area_id}'", "/flakes/" + area_id) for area_id in area_ids],
        dependabot_text, cooldown_days)


def area_directories(root):
    base = pathlib.Path(root) / "flakes"
    if not base.is_dir():
        return []
    return sorted((path for path in base.iterdir()
                   if path.is_dir() and (path / "area.json").is_file()), key=lambda path: path.name)


def lock_directories(root):
    base = pathlib.Path(root) / "flakes"
    return [] if not base.is_dir() else sorted(
        (path.parent for path in base.glob("*/flake.lock")), key=lambda path: path.name)


def lock_manifest_directories(root):
    """Every ``flake.nix`` + ``flake.lock`` pair under ``flakes/``, nested included."""
    base = pathlib.Path(root) / "flakes"
    if not base.is_dir():
        return []
    return sorted(
        (path.parent for path in base.rglob("flake.lock")
         if (path.parent / "flake.nix").is_file()),
        key=lambda path: path.relative_to(base).as_posix())


def matrix_rows(root, checks, dag=None, systems=ROOT_SYSTEMS, runners=None,
                lanes=None, exceptions=None, policy=None):
    """Derive GitHub Actions ``include`` rows for the registered areas.

    ``checks`` is the explicit ``{area: {system: [check names]}}`` inventory;
    ``dag`` is the declared sibling dependency map. ``runners`` maps a system
    to its native runner label, ``lanes`` maps an area to its selector lane,
    and ``exceptions`` maps a system to a documented reason it intentionally
    has no row. A missing runner without an exception is a named failure.
    ``policy`` is the reviewed CI execution policy; omitted systems and checks
    are applied only after the complete inventory validates.
    """
    validation = validate_repo(root, checks=checks, dag=dag, systems=systems)
    failures = list(validation["failures"])
    runner_map = dict(DEFAULT_RUNNERS if runners is None else runners)
    exceptions = dict(DEFAULT_RUNNER_EXCEPTIONS if exceptions is None else exceptions)
    lane_map = lanes or {}
    rows, exceptions_out, omissions, conditional = [], [], [], []
    areas = {area["id"]: area for area in validation["areas"]}
    if not areas:
        failures.append("no registered areas have a CI matrix row; refusing an empty matrix")
    if isinstance(checks, dict):
        for unknown in sorted(set(checks) - set(areas)):
            failures.append(f"checks inventory names unknown area '{unknown}'")
    policy_errors, policy_map = validate_policy(policy, validation["areas"], checks, systems)
    if policy is not None:
        failures.extend(policy_errors)
    for area_id in sorted(areas):
        area_checks = checks.get(area_id, {}) if isinstance(checks, dict) else {}
        if not isinstance(area_checks, dict):
            failures.append(f"area '{area_id}': checks inventory is not an object")
            continue
        for system in [value for value in systems if value in areas[area_id]["systems"]]:
            names = area_checks.get(system)
            if not isinstance(names, list) or not names:
                failures.append(f"area '{area_id}': system '{system}' has no eligible shards in the checks "
                                "inventory")
                continue
            if any(not isinstance(name, str) or not name for name in names):
                failures.append(f"area '{area_id}': system '{system}' has an empty or non-string check name")
                continue
            system_disposition = policy_map["systems"].get(area_id, {}).get(system, {})
            if system_disposition.get("run") is False:
                omissions.append({
                    "area": area_id, "system": system, "kind": "system",
                    "checks": sorted(names),
                    "coverage": system_disposition.get("coverage"),
                    "reason": system_disposition.get("reason"),
                })
                continue
            check_dispositions = policy_map["checks"].get(area_id, {}).get(system, {})
            kept = []
            for name in sorted(names):
                disposition = check_dispositions.get(name)
                if disposition and disposition.get("run") is False:
                    if disposition.get("triggers"):
                        conditional.append({
                            "area": area_id, "system": system, "check": name,
                            "triggers": list(disposition["triggers"]),
                            "coverage": disposition.get("coverage"),
                            "reason": disposition.get("reason"),
                        })
                        kept.append(name)
                    else:
                        omissions.append({
                            "area": area_id, "system": system, "kind": "check",
                            "checks": [name],
                            "coverage": disposition.get("coverage"),
                            "reason": disposition.get("reason"),
                        })
                else:
                    kept.append(name)
            if not kept:
                failures.append(f"area '{area_id}': system '{system}' has no scheduled checks after policy")
                continue
            runner = runner_map.get(system)
            if not runner and system in exceptions:
                exceptions_out.append({"area": area_id, "system": system,
                                       "reason": exceptions[system]})
                continue
            if not runner:
                failures.append(f"area '{area_id}': system '{system}' has no runner mapping; add a native "
                                "runner or a named builder exception")
                continue
            rows.append({"area": area_id, "system": system, "runner": runner,
                         "lane": lane_map.get(area_id, MATRIX_LANE),
                         "flake": "./flakes/" + area_id, "checks": kept})
    if not rows and not failures:
        failures.append("no eligible CI area shards; refusing an empty matrix")
    checked = {"areas": len(areas), "rows": len(rows),
               "shards": sum(len(row["checks"]) for row in rows),
               "omissions": len(omissions), "conditional": len(conditional)}
    report = {"schemaVersion": SCHEMA_VERSION,
              "status": "pass" if not failures else "fail",
              "areas": sorted(areas),
              "include": rows if not failures else [],
              "exceptions": exceptions_out,
              "policy": {"omissions": omissions, "conditional": conditional},
              "failures": failures, "checked": checked}
    return report


def matrix_output(report):
    """Return the exact object consumed by ``strategy.matrix``."""
    return {"include": report["include"]}


def filter_matrix_report(report, areas):
    """Return a copy with only the requested area rows.

    The full report must already have passed validation; this only selects
    rows so a caller never filters away an inventory failure.
    """
    wanted = {area for area in areas if area}
    known = {row.get("area") for row in report.get("include", [])}
    unknown = sorted(wanted - known)
    if unknown:
        raise ValueError("unknown area(s): {}".format(", ".join(unknown)))
    filtered = json.loads(json.dumps(report))
    filtered["include"] = [row for row in report.get("include", [])
                           if row.get("area") in wanted]
    filtered["selection"] = {"areas": sorted(wanted), "rows": len(filtered["include"])}
    return filtered


def finish_report(root, systems, areas, failures, checked, fly_fixture=None):
    return {"schemaVersion": SCHEMA_VERSION, "status": "pass" if not failures else "fail",
            "root": str(root), "systems": list(systems), "areas": areas,
            "flyFixture": fly_fixture, "checked": checked, "failures": failures}


def validate_repo(root, checks=None, dag=None, systems=ROOT_SYSTEMS, dependabot=None,
                  policy=None):
    root, systems, failures = pathlib.Path(root), tuple(systems), []
    empty = {"areas": 0, "registered": 0, "manifests": 0, "locks": 0}
    root_lock_path = root / "flake.lock"
    if not root_lock_path.is_file():
        return finish_report(root, systems, [], ["root flake.lock is missing"], empty)
    try:
        root_lock = read_json(root_lock_path)
    except (OSError, ValueError) as error:
        return finish_report(root, systems, [], [f"root flake.lock is unreadable: {error}"], empty)
    failures.extend(graph_errors(root_lock, "root flake.lock"))
    registered, registration_errors = registered_area_inputs(root_lock)
    failures.extend(registration_errors)
    manifests = {path.name: path / "area.json" for path in area_directories(root)}
    locked = {path.name: path for path in lock_directories(root)}
    area_ids = sorted(set(registered) | set(manifests) | set(locked))
    areas, edges, manifest_count, lock_count = [], {}, 0, 0
    for area_id in area_ids:
        area_dir = root / "flakes" / area_id
        area_report = {"id": area_id, "registered": area_id in registered,
                       "manifest": area_id in manifests, "lock": False,
                       "systems": [], "dependencies": [], "nixtest": None}
        manifest = None
        if area_id in manifests:
            manifest_count += 1
            try:
                manifest = read_json(manifests[area_id])
            except (OSError, ValueError) as error:
                failures.append(f"area '{area_id}': {manifests[area_id].name} is unreadable: {error}")
        elif area_id in registered or area_id in locked:
            failures.append(f"production area '{area_id}' has no flakes/{area_id}/area.json manifest")
            if area_id not in registered:
                failures.append(f"area '{area_id}' is an unregistered production area; root flake.lock "
                                f"must register input '{AREA_PREFIX}{area_id}'")
        if manifest is not None:
            if isinstance(manifest.get("systems"), list):
                area_report["systems"] = [value for value in manifest["systems"]
                                          if isinstance(value, str)]
            area_checks = checks.get(area_id) if isinstance(checks, dict) else None
            failures.extend(validate_area_manifest(area_id, manifest, area_checks,
                                                   registered, systems))
        flake_nix, flake_lock = area_dir / "flake.nix", area_dir / "flake.lock"
        if not flake_nix.is_file():
            failures.append(f"area '{area_id}': flakes/{area_id}/flake.nix is missing (Dependabot nix manifest)")
        if not flake_lock.is_file():
            failures.append(f"area '{area_id}': flakes/{area_id}/flake.lock is missing (locked area manifest)")
        else:
            lock_count += 1
            area_report["lock"] = True
            try:
                area_lock = read_json(flake_lock)
            except (OSError, ValueError) as error:
                failures.append(f"area '{area_id}': flake.lock is unreadable: {error}")
            else:
                failures.extend(graph_errors(area_lock, f"area '{area_id}' flake.lock"))
                failures.extend(shared_pin_errors(area_id, area_lock, root_lock))
                failures.extend(rev_pinned_shared_pin_errors(area_id, area_lock, root_lock))
                area_report["nixtest"] = nixtest_identity(area_lock)
                if area_id in registered:
                    failures.extend(nixtest_pin_errors(
                        area_id, area_lock, root_lock, registered[area_id]["node"]))
                deps, edge_errors = area_lock_edges(area_id, area_lock, area_ids)
                failures.extend(edge_errors)
                edges.setdefault(area_id, set()).update(deps)
        areas.append(area_report)
    for area_id, info in sorted(registered.items()):
        deps, edge_errors = composed_area_edges(area_id, root_lock, info["node"], registered)
        failures.extend(edge_errors)
        edges.setdefault(area_id, set()).update(deps)
        failures.extend(composed_shared_pin_errors(area_id, root_lock, info["node"]))
    fly_fixture, fly_fixture_errors = fly_fixture_pin(root, root_lock)
    failures.extend(fly_fixture_errors)
    if edges and dag is None:
        failures.append("area dependency declarations are missing; pass --dag once "
                        "areas exist (task 11 supplies the CI matrix inventory)")
    failures.extend(dag_errors(edges, dag))
    areas_root = root / "flakes"
    lock_fixtures = [
        ("lock fixture '%s'" % ("/" + path.relative_to(root).as_posix()),
         "/" + path.relative_to(root).as_posix())
        for path in lock_manifest_directories(root) if path.parent != areas_root
    ]
    if area_ids or lock_fixtures:
        dependabot_path = (pathlib.Path(dependabot) if dependabot
                           else root / ".github" / "dependabot.yml")
        if not dependabot_path.is_file():
            failures.extend(f"area '{area_id}': {dependabot_path} is missing; no Dependabot nix coverage" for area_id in area_ids)
            failures.extend(f"{label}: {dependabot_path} is missing; no Dependabot nix coverage" for label, _ in lock_fixtures)
        else:
            try:
                text = dependabot_path.read_text()
            except OSError as error:
                failures.append(f"{dependabot_path} is unreadable: {error}")
            else:
                failures.extend(manifest_coverage_errors(area_ids, text))
                failures.extend(directory_coverage_errors(lock_fixtures, text))
    for area_report in areas:
        area_report["dependencies"] = sorted(edges.get(area_report["id"], set()))
    if policy is not None:
        policy_errors, _ = validate_policy(policy, areas, checks, systems)
        failures.extend(policy_errors)
    checked = {"areas": len(area_ids), "registered": len(registered),
               "manifests": manifest_count, "locks": lock_count}
    return finish_report(root, systems, areas, failures, checked, fly_fixture)


def render(report):
    lines = ["flake-scope validate: {}".format(report["status"].upper()),
             "  root: {}".format(report["root"]),
             (f"  areas: {report['checked']['areas']} "
              f"(registered={report['checked']['registered']}, "
              f"manifests={report['checked']['manifests']}, "
              f"locks={report['checked']['locks']})")]
    for area in report["areas"]:
        line = (f"  area {area['id']}: systems={','.join(area['systems']) or '-'} "
                f"dependencies={','.join(area['dependencies']) or '-'}")
        if area.get("nixtest"):
            line += f" nixtest={describe_identity(area['nixtest'])}"
        lines.append(line)
    fixture = report.get("flyFixture")
    if fixture:
        lines.append(f"  fly fixture {fixture['path']}: capture={fixture['capture']} "
                     f"nixtest={describe_identity(fixture.get('identity'))}")
    lines.extend(f"  FAIL {failure}" for failure in report["failures"])
    return "\n".join(lines)


def parse_systems(value):
    systems = tuple(part.strip() for part in value.split(",") if part.strip())
    return systems or ROOT_SYSTEMS


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    validate = commands.add_parser("validate", help="validate area manifests, locks, and coverage")
    validate.add_argument("--root", default=".", help="checkout to validate")
    validate.add_argument("--checks", help="JSON inventory: {area: {system: [check names]}}; "
                          "required once areas exist (task 9/11 supplies it)")
    validate.add_argument("--dag", help="JSON declared sibling DAG: {area: [allowed area IDs]}; "
                          "required once sibling edges exist (task 11 supplies it)")
    validate.add_argument("--systems", default=",".join(ROOT_SYSTEMS),
                          help="comma-separated root system set")
    validate.add_argument("--dependabot",
                          help="Dependabot config (default: <root>/.github/dependabot.yml)")
    validate.add_argument("--policy", help="JSON CI execution policy for the area inventory")
    validate.add_argument("--json", action="store_true", help="print JSON")
    validate.add_argument("--output", help="write the JSON report here")
    matrix = commands.add_parser(
        "matrix", help="derive GitHub Actions area/system rows for strategy.matrix")
    matrix.add_argument("--root", default=".", help="checkout to derive the matrix from")
    matrix.add_argument("--checks", required=True,
                        help="JSON inventory: {area: {system: [check names]}}")
    matrix.add_argument("--dag", required=True,
                        help="JSON declared sibling DAG: {area: [allowed area IDs]}")
    matrix.add_argument("--systems", default=",".join(ROOT_SYSTEMS),
                        help="comma-separated root system set")
    matrix.add_argument("--runners", help="JSON native runner mapping {system: runner}; "
                        "defaults to aarch64-darwin=macos-latest and "
                        "aarch64-linux=ubuntu-24.04-arm")
    matrix.add_argument("--lanes", help="JSON selector lane mapping {area: lane}")
    matrix.add_argument("--exceptions", help="JSON documented no-row systems {system: reason}")
    matrix.add_argument("--policy", help="JSON CI execution policy for the area inventory")
    matrix.add_argument("--areas",
                        help="comma-separated area IDs to keep after full inventory validation")
    matrix.add_argument("--json", action="store_true",
                        help="print the full report instead of the strategy.matrix object")
    matrix.add_argument("--output", help="write the full JSON report here")
    args = parser.parse_args(argv)
    if args.command == "validate":
        try:
            policy = read_inventory(args.policy, "--policy") if args.policy else None
        except ValueError as error:
            print(f"flake-scope validate: cannot load policy: {error}", file=sys.stderr)
            return 1
        report = validate_repo(
            args.root,
            checks=read_json(args.checks) if args.checks else None,
            dag=read_json(args.dag) if args.dag else None,
            systems=parse_systems(args.systems),
            dependabot=args.dependabot,
            policy=policy,
        )
        if args.output:
            pathlib.Path(args.output).write_text(json.dumps(report, indent=2, sort_keys=True) + "\n")
        print(json.dumps(report, indent=2, sort_keys=True) if args.json else render(report))
        return 0 if report["status"] == "pass" else 1
    try:
        checks = read_inventory(args.checks, "--checks")
        dag = read_inventory(args.dag, "--dag")
        policy = read_inventory(args.policy, "--policy") if args.policy else None
    except ValueError as error:
        print(f"flake-scope matrix: cannot load inventory: {error}", file=sys.stderr)
        print(json.dumps({"include": []}, sort_keys=True))
        return 1
    report = matrix_rows(
        args.root,
        checks=checks,
        dag=dag,
        systems=parse_systems(args.systems),
        runners=read_json(args.runners) if args.runners else None,
        lanes=read_json(args.lanes) if args.lanes else None,
        exceptions=read_json(args.exceptions) if args.exceptions else None,
        policy=policy,
    )
    if report["status"] == "pass" and args.areas:
        try:
            report = filter_matrix_report(
                report, [part.strip() for part in args.areas.split(",") if part.strip()])
        except ValueError as error:
            report = {"schemaVersion": SCHEMA_VERSION, "status": "fail",
                      "areas": [], "include": [], "exceptions": [],
                      "policy": {"omissions": [], "conditional": []},
                      "failures": [str(error)]}
    if args.output:
        pathlib.Path(args.output).write_text(json.dumps(report, indent=2, sort_keys=True) + "\n")
    if report["status"] != "pass":
        for failure in report["failures"]:
            print(f"flake-scope matrix: {failure}", file=sys.stderr)
        print(json.dumps(matrix_output(report), sort_keys=True))
        return 1
    for note in report["exceptions"]:
        print("flake-scope matrix: exception {}/{}: {}".format(note["area"], note["system"], note["reason"]), file=sys.stderr)
    for note in report["policy"]["omissions"]:
        detail = note.get("coverage") or note.get("reason") or "omitted"
        print("flake-scope matrix: policy omission {}/{} ({}): {}".format(note["area"], note["system"], note["kind"], detail), file=sys.stderr)
    if args.json:
        print(json.dumps(report, indent=2, sort_keys=True))
    else:
        print(json.dumps(matrix_output(report), sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main())
