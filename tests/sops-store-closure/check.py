#!/usr/bin/env python3
"""Run the SOPS store-closure scanner against one metadata inventory."""

import argparse
import sys

import scanner


def _matches(diagnostic, args):
    if args.host and diagnostic["host"] != args.host:
        return False
    if args.field and diagnostic["field"] != args.field:
        return False
    if args.kind and diagnostic["kind"] != args.kind:
        return False
    if args.path_suffix:
        path = diagnostic.get("path") or ""
        if not path.endswith(args.path_suffix):
            return False
    return True


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--inventory", required=True)
    parser.add_argument("--expect", choices=("pass", "fail"), default="pass")
    parser.add_argument("--host")
    parser.add_argument("--field")
    parser.add_argument("--kind", choices=("ciphertext", "manifest", "sops-file"))
    parser.add_argument("--path-suffix")
    args = parser.parse_args(argv)

    inventory = scanner.load_inventory(args.inventory)
    diagnostics = scanner.scan_inventory(inventory)

    if args.expect == "pass":
        if diagnostics:
            for item in diagnostics:
                print(scanner.format_diagnostic(item), file=sys.stderr)
            print(
                "sops-store-closure: %d unexpected violation(s)" % len(diagnostics),
                file=sys.stderr,
            )
            return 1
        summary = "sops-store-closure: %d host(s) passed\n" % len(
            inventory.get("hosts") or []
        )
    else:
        matching = [item for item in diagnostics if _matches(item, args)]
        if not matching:
            for item in diagnostics:
                print(scanner.format_diagnostic(item), file=sys.stderr)
            print(
                "sops-store-closure: expected a failing diagnostic for the fixture",
                file=sys.stderr,
            )
            return 1
        for item in matching:
            print(scanner.format_diagnostic(item), file=sys.stderr)
        summary = "sops-store-closure: %d expected violation(s)\n" % len(matching)

    print(summary.strip(), file=sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
