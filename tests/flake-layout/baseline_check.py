#!/usr/bin/env python3
"""Compare a live flake selector inventory with the committed baseline.

Failures are missing or changed selectors and exit nonzero. Runner blockers are
recorded commands the current runner cannot execute; they are reported with a
name and reason but never counted as a pass or as a failure.
"""

import argparse
import json
import pathlib
import sys

SCHEMA_VERSION = 1
SYSTEM_SELECTORS = ("checks", "apps", "devShells", "packages")
GLOBAL_SELECTORS = ("overlays", "lib")
HOST_SELECTORS = ("darwinConfigurations", "nixosConfigurations")
WIRING_SCALARS = ("system", "host", "hostPlatform", "primaryUser", "stateVersion")
WIRING_LISTS = ("nixPath", "registryAliases", "searchPathAliases")
ENGINE_SCALARS = (
    "system",
    "host",
    "packageName",
    "packageVersion",
    "packageIsLix",
    "packageMatchesPinnedSource",
    "pinnedSourceName",
    "pinnedSourceVersion",
    "pinnedSourceAttr",
    "lockedSourceRev",
)


def names(value):
    return value if isinstance(value, list) else []


def compare_names(section, expected, actual, failures):
    actual_names = set(names(actual))
    for name in names(expected):
        if name not in actual_names:
            failures.append("%s.%s" % (section, name))


def compare_hosts(baseline, inventory, failures):
    expected = baseline.get("hosts", {})
    actual = inventory.get("hosts", {})
    for kind in HOST_SELECTORS:
        compare_names("hosts.%s" % kind, expected.get(kind), actual.get(kind), failures)


def compare_host_wiring(baseline, inventory, failures):
    expected = baseline.get("hostWiring")
    if not expected or expected.get("system") != inventory.get("system"):
        return
    actual = inventory.get("hostWiring")
    if not isinstance(actual, dict):
        failures.append("hostWiring")
        return
    for key in WIRING_SCALARS:
        if key in expected and actual.get(key) != expected[key]:
            failures.append("hostWiring.%s" % key)
    for key in WIRING_LISTS:
        compare_names("hostWiring.%s" % key, expected.get(key), actual.get(key), failures)
    expected_settings = expected.get("nixSettings", {})
    actual_settings = actual.get("nixSettings", {})
    for key, value in expected_settings.items():
        actual_value = actual_settings.get(key)
        if isinstance(value, list) and isinstance(actual_value, list):
            actual_value = sorted(actual_value)
            value = sorted(value)
        if actual_value != value:
            failures.append("hostWiring.nixSettings.%s" % key)


def compare_engine(baseline, inventory, failures):
    expected = baseline.get("engine")
    if not expected or expected.get("system") != inventory.get("system"):
        return
    actual = inventory.get("engine")
    if not isinstance(actual, dict):
        failures.append("engine")
        return
    for key in ENGINE_SCALARS:
        if key in expected and actual.get(key) != expected[key]:
            failures.append("engine.%s" % key)
    if actual.get("packageIsLix") is not False:
        if "engine.packageIsLix" not in failures:
            failures.append("engine.packageIsLix")


def compare(baseline, inventory):
    if baseline.get("schemaVersion") != SCHEMA_VERSION:
        raise ValueError("unsupported baseline schema version")
    system = inventory.get("system")
    if not system:
        raise ValueError("inventory does not name a system")

    expected = baseline.get("selectors", {})
    actual = inventory.get("selectors", {})
    failures = []
    checked = {}

    if system not in names(baseline.get("systems")):
        failures.append("selectors.system.%s" % system)
    for kind in SYSTEM_SELECTORS:
        expected_names = names(expected.get(kind, {}).get(system))
        checked[kind] = len(expected_names)
        compare_names("selectors.%s.%s" % (kind, system), expected_names, actual.get(kind), failures)
    checked["formatter"] = 1 if system in names(expected.get("formatter")) else 0
    if checked["formatter"] and not actual.get("formatter"):
        failures.append("selectors.formatter.%s" % system)
    for kind in GLOBAL_SELECTORS:
        expected_names = names(expected.get(kind))
        checked[kind] = len(expected_names)
        compare_names("selectors.%s" % kind, expected_names, actual.get(kind), failures)

    compare_hosts(baseline, inventory, failures)
    compare_host_wiring(baseline, inventory, failures)
    compare_engine(baseline, inventory, failures)
    if baseline.get("engine", {}).get("system") == system:
        checked["engine"] = len(ENGINE_SCALARS)

    return {
        "schemaVersion": SCHEMA_VERSION,
        "system": system,
        "status": "pass" if not failures else "fail",
        "failures": failures,
        "runnerBlockers": baseline.get("runnerBlockers", []),
        "checked": checked,
    }


def render(report):
    lines = ["flake-layout baseline %s: %s" % (report["system"], report["status"].upper())]
    lines.append("  checked: %s" % ", ".join("%s=%d" % item for item in report["checked"].items()))
    for failure in report["failures"]:
        lines.append("  missing or changed selector: %s" % failure)
    if report["runnerBlockers"]:
        lines.append("  runner blockers (not failures, not passes):")
        for blocker in report["runnerBlockers"]:
            lines.append("    - %s [%s]: %s" % (blocker["id"], blocker["command"], blocker["reason"]))
    return "\n".join(lines)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    check = commands.add_parser("check", help="compare an inventory with the baseline")
    check.add_argument("--baseline", required=True)
    check.add_argument("--inventory", required=True)
    check.add_argument("--output")
    args = parser.parse_args(argv)

    baseline = json.loads(pathlib.Path(args.baseline).read_text())
    inventory = json.loads(pathlib.Path(args.inventory).read_text())
    report = compare(baseline, inventory)
    print(render(report))
    if args.output:
        pathlib.Path(args.output).write_text(json.dumps(report, indent=2) + "\n")
    return 0 if report["status"] == "pass" else 1


if __name__ == "__main__":
    sys.exit(main())
