#!/usr/bin/env python3
"""Compare the systemd SOPS-path inventory with its exact baseline."""

import argparse
import json
import pathlib
import sys

import scanner


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--inventory", required=True, help="inventory JSON path")
    parser.add_argument("--baseline", required=True, help="baseline JSON path")
    parser.add_argument("--output", help="optional success report path")
    args = parser.parse_args(argv)

    inventory = json.loads(pathlib.Path(args.inventory).read_text(encoding="utf-8"))
    actual = scanner.scan_inventory(inventory)
    baseline = scanner.load_baseline(args.baseline)
    diagnostics = scanner.compare(baseline, actual)

    if diagnostics:
        for line in scanner.format_diagnostics(diagnostics):
            print(line, file=sys.stderr)
        print(
            "no-direct-sops-unit-paths: %d baseline violation(s)" % len(diagnostics),
            file=sys.stderr,
        )
        return 1

    if args.output:
        pathlib.Path(args.output).write_text(
            "no-direct-sops-unit-paths: %d baselined occurrence(s) match\n"
            % len(actual),
            encoding="utf-8",
        )
    print(
        "no-direct-sops-unit-paths: %d baselined occurrence(s) match"
        % len(actual),
        file=sys.stderr,
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
