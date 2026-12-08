#!/usr/bin/env python3
"""Conformance cases for the root Nixtest contract adapter.

The adapter is evaluated through a nested `nix eval` (no nested build) and the
pinned comparison CLI is exercised through the adapter's runner script. Every
case either proves a valid selection passes or proves an invalid selection
fails with the owning selector and the required diagnostic.
"""

import json
import os
import pathlib
import subprocess
import sys
import tempfile
from typing import NoReturn

HERE = pathlib.Path(__file__).resolve().parent
FIXTURES = HERE / "fixtures"

RUNNER_SELECTOR = "conformance/runner"


def fail(message: str) -> NoReturn:
    print("nixtest-conformance: FAIL: %s" % message, file=sys.stderr)
    raise SystemExit(1)


def note(message):
    print("nixtest-conformance: %s" % message)


def env(name):
    value = os.environ.get(name)
    if not value:
        fail("missing required environment variable %s" % name)
    return value


def run(command):
    return subprocess.run(
        command,
        capture_output=True,
        text=True,
        timeout=300,
    )


def nix_string(value):
    return json.dumps(value)


def manifest_expression(selector, fixture):
    return """
let
  adapter = import (/. + %s) {
    pkgs = import (/. + %s) { system = %s; };
    nixtest = {
      lib = import (/. + %s);
      sourceInfo.outPath = (/. + %s);
    };
  };
  manifest = adapter.mkManifest {
    selector = %s;
    modules = [ (import (/. + %s)) ];
  };
in
manifest.json
""" % (
        nix_string(env("ADAPTER_PATH")),
        nix_string(env("NIXPKGS_PATH")),
        nix_string(env("SYSTEM")),
        nix_string(env("NIXTEST_LIB_PATH")),
        nix_string(env("NIXTEST_SOURCE_PATH")),
        nix_string(selector),
        nix_string(str(FIXTURES / fixture)),
    )


def evaluate_manifest(selector, fixture):
    command = [
        env("NIX_BIN"),
        "eval",
        "--raw",
        "--impure",
        "--expr",
        manifest_expression(selector, fixture),
    ]
    store = os.environ.get("NIX_TEST_STORE", "")
    if store:
        command.extend(["--store", store])
        if store.startswith("local?read-only"):
            command.extend(
                ["--extra-experimental-features", "nix-command flakes read-only-local-store"]
            )
    return run(command)


def load_manifest(selector, fixture, workdir):
    result = evaluate_manifest(selector, fixture)
    if result.returncode != 0:
        fail(
            "%s: expected the adapter to export a manifest, but nix eval failed\n"
            "stderr:\n%s\nstdout:\n%s" % (selector, result.stderr, result.stdout)
        )
    try:
        parsed = json.loads(result.stdout)
    except json.JSONDecodeError as error:
        fail(
            "%s: generated manifest is not valid JSON: %s\n%s"
            % (selector, error, result.stdout)
        )
        raise
    name = selector.replace("/", "_") + ".json"
    path = workdir / name
    path.write_text(result.stdout)
    return path, parsed


def expect_eval_failure(selector, fixture, needles):
    result = evaluate_manifest(selector, fixture)
    if result.returncode == 0:
        fail("%s: expected validation to fail, but nix eval succeeded" % selector)
    output = result.stderr + result.stdout
    for needle in needles:
        if needle not in output:
            fail(
                "%s: expected diagnostic %r in nix eval output\nstderr:\n%s"
                % (selector, needle, result.stderr)
            )
    note("%s: validation failed with the expected diagnostic" % selector)
    return output


def invoke_runner(manifest_path):
    return run([env("RUNNER"), str(manifest_path)])


def expect_runner_pass(selector, manifest_path):
    result = invoke_runner(manifest_path)
    if result.returncode != 0:
        fail(
            "%s: expected the runner to pass, exit %d\nstdout:\n%s\nstderr:\n%s"
            % (selector, result.returncode, result.stdout, result.stderr)
        )
    note("%s: runner passed" % selector)
    return result.stdout + result.stderr


def expect_runner_failure(selector, manifest_path, needles):
    result = invoke_runner(manifest_path)
    if result.returncode != 2:
        fail(
            "%s: expected exit 2 (case failure), got %d\nstdout:\n%s\nstderr:\n%s"
            % (selector, result.returncode, result.stdout, result.stderr)
        )
    output = result.stdout + result.stderr
    for needle in needles:
        if needle not in output:
            fail(
                "%s: expected %r in runner output\nstdout:\n%s\nstderr:\n%s"
                % (selector, needle, result.stdout, result.stderr)
            )
    note("%s: runner failed with the expected case output" % selector)
    return output


def check_passing(workdir):
    path, parsed = load_manifest("conformance/passing", "passing.nix", workdir)
    suites = {suite["name"]: suite for suite in parsed}
    if "Contract Suite" not in suites:
        fail("conformance/passing: manifest does not contain the Contract Suite")
    cases = [case.get("name") for case in suites["Contract Suite"]["tests"]]
    for name in ("first case", "second case"):
        if name not in cases:
            fail("conformance/passing: manifest does not contain case %r" % name)
    output = expect_runner_pass("conformance/passing", path)
    for needle in ("Contract Suite", "first case", "second case"):
        if needle not in output:
            fail("conformance/passing: runner summary is missing %r" % needle)


def check_mismatch(workdir):
    path, _ = load_manifest("conformance/mismatch", "mismatch.nix", workdir)
    output = expect_runner_failure(
        "conformance/mismatch",
        path,
        [
            "Mismatch Suite",
            "mismatch case",
            "expected value",
            "actual value",
            "nixtest contract '%s' failed (exit 2)" % RUNNER_SELECTOR,
        ],
    )
    if "failed:" not in output:
        fail("conformance/mismatch: runner output does not identify a failed case")


def check_export_failure():
    expect_eval_failure(
        "conformance/export-failure",
        "export-failure.nix",
        [
            "conformance/export-failure",
            "conformance export diagnostic: selected module exploded",
        ],
    )


def check_empty_selections():
    expect_eval_failure(
        "conformance/empty-suites",
        "empty-suites.nix",
        ["conformance/empty-suites", "empty selection"],
    )
    expect_eval_failure(
        "conformance/empty-suite",
        "empty-suite.nix",
        ["conformance/empty-suite", "empty selection", "Empty Suite"],
    )


def check_duplicate():
    expect_eval_failure(
        "conformance/duplicate",
        "duplicate.nix",
        ["conformance/duplicate", "Duplicate Suite", "duplicate case 'same case'"],
    )


def check_skip():
    expect_eval_failure(
        "conformance/skip",
        "skip.nix",
        ["conformance/skip", "skip", "contract-skip"],
    )


def check_unsupported_type():
    expect_eval_failure(
        "conformance/unsupported-type",
        "unsupported-type.nix",
        ["conformance/unsupported-type", "snapshot case", "snapshot"],
    )


def check_quotes(workdir):
    expected = "it's\na multiline 'value'"
    suite_name = "Quotes 'n' lines"
    case_name = "case 'quoted' with\nnewline"
    path, parsed = load_manifest("conformance/quotes", "quotes.nix", workdir)
    suites = {suite["name"]: suite for suite in parsed}
    if suite_name not in suites:
        fail("conformance/quotes: manifest does not round-trip the suite name")
    cases = {case["name"]: case for case in suites[suite_name]["tests"]}
    if case_name not in cases:
        fail("conformance/quotes: manifest does not round-trip the case name")
    case = cases[case_name]
    if case.get("expected") != expected or case.get("actual") != expected:
        fail(
            "conformance/quotes: apostrophe/newline values did not round-trip: %r"
            % case
        )
    expect_runner_pass("conformance/quotes", path)


def check_null_values(workdir):
    passing, parsed = load_manifest(
        "conformance/null-pass", "null-pass.nix", workdir
    )
    suites = {suite["name"]: suite for suite in parsed}
    case = suites["Null Suite"]["tests"][0]
    if case.get("actual") is not None or case.get("expected") is not None:
        fail("conformance/null-pass: null expected/actual were not preserved")
    expect_runner_pass("conformance/null-pass", passing)

    failing, _ = load_manifest("conformance/null-fail", "null-fail.nix", workdir)
    expect_runner_failure(
        "conformance/null-fail",
        failing,
        ["Null Suite", "null actual fails", "null", "present"],
    )


def main():
    workdir = pathlib.Path(tempfile.mkdtemp(prefix="nixtest-conformance-"))
    check_passing(workdir)
    check_mismatch(workdir)
    check_export_failure()
    check_empty_selections()
    check_duplicate()
    check_skip()
    check_unsupported_type()
    check_quotes(workdir)
    check_null_values(workdir)
    note("all conformance cases passed")


if __name__ == "__main__":
    main()
