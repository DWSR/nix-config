#!/usr/bin/env python3
"""Validate and fill declared observation slots in a Nixtest manifest.

The adapter exports the normalized `finalConfig` as a JSON list of suites. A
`unit` case that declares `actual = null` is an observation slot: an owner
supplies exactly one observation for that `(suite, case)` pair and this
collector replaces the placeholder with the observed JSON value in a temporary
copy. Comparison and case reporting stay with the pinned Nixtest CLI.

Only declared unit slots may be filled, and the missing-slot scan considers
only unit cases. Missing, extra, duplicate, malformed, and non-unit-targeting
observations fail with a nonzero exit and a diagnostic that names the offending
suite and case. The collector never validates or rewrites the shape of an
observed value, so a successful evaluation that carries a warning and a
structured result is preserved verbatim.
"""

import argparse
import copy
import json
import os
import sys
from typing import Any, Dict, List, Optional, Tuple


class ObservationError(Exception):
    """A validation failure that should be reported without a traceback."""


def reject_constant(value: str) -> Any:
    raise ObservationError("non-standard JSON constant %s is not allowed" % value)


def load_json(path: str, label: str) -> Any:
    try:
        with open(path, "r", encoding="utf-8") as handle:
            return json.load(handle, parse_constant=reject_constant)
    except ObservationError:
        raise
    except OSError as error:
        raise ObservationError("cannot read %s %s: %s" % (label, path, error))
    except ValueError as error:
        raise ObservationError("%s %s is not valid JSON: %s" % (label, path, error))


def index_manifest(manifest: Any) -> Tuple[List[Any], Dict[str, Dict[str, Dict[str, Any]]]]:
    if not isinstance(manifest, list):
        raise ObservationError("manifest must be a JSON list of suites")
    updated = copy.deepcopy(manifest)
    indexed: Dict[str, Dict[str, Dict[str, Any]]] = {}
    for suite_index, suite in enumerate(updated):
        if not isinstance(suite, dict):
            raise ObservationError(
                "manifest suite at index %d is not a JSON object" % suite_index
            )
        suite_name = suite.get("name")
        if not isinstance(suite_name, str) or not suite_name:
            raise ObservationError(
                "manifest suite at index %d has a missing, empty, or non-string name"
                % suite_index
            )
        if suite_name in indexed:
            raise ObservationError(
                "manifest declares duplicate suite '%s'" % suite_name
            )
        tests = suite.get("tests")
        if not isinstance(tests, list):
            raise ObservationError(
                "manifest suite '%s' does not have a tests list" % suite_name
            )
        cases: Dict[str, Dict[str, Any]] = {}
        for case_index, test in enumerate(tests):
            if not isinstance(test, dict):
                raise ObservationError(
                    "manifest suite '%s' case at index %d is not a JSON object"
                    % (suite_name, case_index)
                )
            case_name = test.get("name")
            if not isinstance(case_name, str) or not case_name:
                raise ObservationError(
                    "manifest suite '%s' case at index %d has a missing, empty, or "
                    "non-string name" % (suite_name, case_index)
                )
            if case_name in cases:
                raise ObservationError(
                    "manifest suite '%s' declares duplicate case '%s'"
                    % (suite_name, case_name)
                )
            cases[case_name] = test
        indexed[suite_name] = cases
    return updated, indexed


def index_observations(observations: Any) -> List[Tuple[str, str, Any]]:
    if not isinstance(observations, list):
        raise ObservationError("observations must be a JSON list")
    entries: List[Tuple[str, str, Any]] = []
    seen = set()
    for observation_index, entry in enumerate(observations):
        if not isinstance(entry, dict):
            raise ObservationError(
                "observation at index %d is not a JSON object" % observation_index
            )
        unexpected = sorted(set(entry) - {"suite", "case", "actual"})
        if unexpected:
            raise ObservationError(
                "observation at index %d has unexpected field(s): %s"
                % (observation_index, ", ".join(unexpected))
            )
        suite_name = entry.get("suite")
        if not isinstance(suite_name, str) or not suite_name:
            raise ObservationError(
                "observation at index %d has a missing, empty, or non-string suite"
                % observation_index
            )
        case_name = entry.get("case")
        if not isinstance(case_name, str) or not case_name:
            raise ObservationError(
                "observation at index %d has a missing, empty, or non-string case"
                % observation_index
            )
        if "actual" not in entry:
            raise ObservationError(
                "observation for suite '%s' case '%s' is missing the actual value"
                % (suite_name, case_name)
            )
        key = (suite_name, case_name)
        if key in seen:
            raise ObservationError(
                "duplicate observation for suite '%s' case '%s'" % key
            )
        seen.add(key)
        entries.append((suite_name, case_name, entry["actual"]))
    return entries


def collect(manifest: Any, observations: Any) -> List[Any]:
    updated, indexed = index_manifest(manifest)
    entries = index_observations(observations)
    filled = set()
    for suite_name, case_name, actual in entries:
        if suite_name not in indexed:
            raise ObservationError(
                "observation for unknown suite '%s' case '%s'"
                % (suite_name, case_name)
            )
        cases = indexed[suite_name]
        if case_name not in cases:
            raise ObservationError(
                "observation for unknown case '%s' in suite '%s'"
                % (case_name, suite_name)
            )
        test = cases[case_name]
        if (
            "actual" not in test
            or test["actual"] is not None
            or test.get("type") != "unit"
        ):
            raise ObservationError(
                "observation for suite '%s' case '%s' targets a case without a "
                "unit null actual placeholder" % (suite_name, case_name)
            )
        test["actual"] = actual
        filled.add((suite_name, case_name))
    for suite_name, cases in indexed.items():
        for case_name, test in cases.items():
            if (
                test.get("type") == "unit"
                and "actual" in test
                and test["actual"] is None
                and (suite_name, case_name) not in filled
            ):
                raise ObservationError(
                    "missing observation for suite '%s' case '%s'"
                    % (suite_name, case_name)
                )
    return updated


def write_output(path: str, updated: Any) -> None:
    try:
        with open(path, "w", encoding="utf-8") as handle:
            json.dump(updated, handle, ensure_ascii=True)
            handle.write("\n")
    except (OSError, UnicodeError) as error:
        try:
            os.remove(path)
        except (OSError, UnicodeError):
            pass
        raise ObservationError("cannot write output %s: %s" % (path, error))


def main(argv: Optional[List[str]] = None) -> int:
    parser = argparse.ArgumentParser(
        description="Fill declared observation slots in a Nixtest manifest."
    )
    parser.add_argument("--manifest", required=True, help="normalized manifest JSON")
    parser.add_argument("--observations", required=True, help="observations JSON list")
    parser.add_argument("--output", required=True, help="temporary manifest to write")
    args = parser.parse_args(argv)
    try:
        manifest = load_json(args.manifest, "manifest")
        observations = load_json(args.observations, "observations")
        updated = collect(manifest, observations)
        write_output(args.output, updated)
    except ObservationError as error:
        print("nixtest-observe: %s" % error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
