#!/usr/bin/env python3
"""Conformance cases for root Nixtest case registration.

The registration family's manifest is created at check evaluation, and its
derivation is forced through nested `nix eval` with an unrelated poisoned host
and companion probe in the same registry. The poisoned family is then selected
explicitly to prove it is genuinely poisoned. No nested build or nested
sandboxed evaluator run is performed; the focused check and the companion app
are ordinary dependencies of the conformance check.
"""

import json
import os
import pathlib
import subprocess
import sys
import tempfile
from typing import NoReturn

HOST_SENTINEL = "nixtest root registration: unrelated host was evaluated"
PROBE_SENTINEL = "nixtest root registration: unrelated probe was evaluated"


def fail(message: str) -> NoReturn:
    print("nixtest-root-conformance: FAIL: %s" % message, file=sys.stderr)
    raise SystemExit(1)


def note(message):
    print("nixtest-root-conformance: %s" % message)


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


def root_expression(body):
    return """
let
  pkgs = import (/. + %s) { system = %s; };
  nixtest = {
    lib = import (/. + %s);
    sourceInfo.outPath = (/. + %s);
  };
  families = import (/. + %s);
  adapter = import (/. + %s) { inherit pkgs nixtest; };
  companion = import (/. + %s) { inherit pkgs; };
  root = import (/. + %s) {
    inherit pkgs adapter;
    companionPackage = companion;
    cases = families.cases // {
      poisoned = {
        selector = "root/poisoned";
        modules = [ (import (/. + %s)) ];
      };
    };
    companions = families.companions // {
      poisoned = {
        program = "nixtest-eval-root-poisoned";
        suite = "root/poisoned";
        case = "root poisoned registration probe";
        fixture = throw %s;
        controlFixture = families.companions.registration.controlFixture;
        expectedControl = families.companions.registration.expectedControl;
        required = [ "unreachable" ];
      };
    };
  };
in
%s
""" % (
        nix_string(env("NIXPKGS_PATH")),
        nix_string(env("SYSTEM")),
        nix_string(env("NIXTEST_LIB_PATH")),
        nix_string(env("NIXTEST_SOURCE_PATH")),
        nix_string(env("NIXTEST_ROOT_FAMILIES")),
        nix_string(env("NIXTEST_HARNESS_DIR") + "/nixtest.nix"),
        nix_string(env("NIXTEST_COMPANION_PACKAGE") + "/package.nix"),
        nix_string(env("NIXTEST_ROOT_HELPER")),
        nix_string(env("NIXTEST_ROOT_POISONED_HOST")),
        nix_string(PROBE_SENTINEL),
        body,
    )


def private_store(workdir):
    root = pathlib.Path(os.path.realpath(str(workdir / "store-root")))
    for name in ("store", "state", "log"):
        (root / name).mkdir(parents=True, exist_ok=True)
    return "local?store=%s&state=%s&log=%s" % (
        root / "store",
        root / "state",
        root / "log",
    )


def store_arguments(store=None):
    if store is not None:
        return ["--store", store]
    ambient = os.environ.get("NIX_TEST_STORE", "")
    if not ambient:
        return []
    arguments = ["--store", ambient]
    if ambient.startswith("local?read-only"):
        arguments.extend(
            ["--extra-experimental-features", "nix-command flakes read-only-local-store"]
        )
    return arguments


def evaluate(expression, store=None):
    command = [
        env("NIX_BIN"),
        "eval",
        "--raw",
        "--impure",
        "--expr",
        expression,
    ]
    command.extend(store_arguments(store))
    return run(command)


def load_manifest():
    path = pathlib.Path(env("NIXTEST_ROOT_REGISTRATION_MANIFEST"))
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        fail("cannot read the registration manifest %s: %s" % (path, error))


def check_manifest():
    owner = env("NIXTEST_ROOT_REGISTRATION_OWNER")
    suite = env("NIXTEST_ROOT_REGISTRATION_SUITE")
    identity_case = env("NIXTEST_ROOT_REGISTRATION_IDENTITY_CASE")
    probe_case = env("NIXTEST_ROOT_REGISTRATION_CASE")
    companion = env("NIXTEST_ROOT_REGISTRATION_COMPANION")
    rejection = env("NIXTEST_ROOT_REGISTRATION_REJECTION")

    manifest = load_manifest()
    if not isinstance(manifest, list) or len(manifest) != 1:
        fail("registration manifest must contain exactly one suite: %r" % (manifest,))
    suites = {entry.get("name"): entry for entry in manifest}
    if suite not in suites:
        fail("registration manifest does not contain suite %r" % suite)
    cases = {case.get("name"): case for case in suites[suite]["tests"]}
    if set(cases) != {identity_case, probe_case}:
        fail(
            "registration suite cases are %r, expected %r"
            % (sorted(cases), sorted([identity_case, probe_case]))
        )

    identity = {
        "owner": owner,
        "suite": suite,
        "case": probe_case,
        "companion": companion,
    }
    case = cases[identity_case]
    if case.get("type") != "unit":
        fail("identity case %r is not a unit case" % identity_case)
    if case.get("expected") != identity or case.get("actual") != identity:
        fail(
            "identity case does not expose the expected owner/case identity: %r"
            % case
        )

    observation = {
        "status": 1,
        "signal": None,
        "diagnostic": rejection,
    }
    case = cases[probe_case]
    if case.get("type") != "unit":
        fail("probe case %r is not a unit case" % probe_case)
    if case.get("actual") is not None:
        fail("probe case %r must declare an observation slot" % probe_case)
    if case.get("expected") != observation:
        fail(
            "probe case expected observation is %r, expected %r"
            % (case.get("expected"), observation)
        )
    note("registration manifest exposes the expected owner/case identity")


def check_root_output():
    drv = env("NIXTEST_ROOT_REGISTRATION_DRV")
    if not drv.endswith(".drv"):
        fail("registration check .drvPath is not a derivation path: %r" % drv)
    if not os.path.exists(drv):
        fail("registration check .drvPath was not instantiated: %r" % drv)
    output = env("NIXTEST_ROOT_REGISTRATION_CHECK")
    if not os.path.isfile(output):
        fail("registration check did not execute and write its output: %r" % output)
    note("registration check drvPath was evaluated and the check ran")


def check_companion_identity():
    suite = env("NIXTEST_ROOT_REGISTRATION_SUITE")
    probe_case = env("NIXTEST_ROOT_REGISTRATION_CASE")
    companion = env("NIXTEST_ROOT_REGISTRATION_COMPANION")
    rejection = env("NIXTEST_ROOT_REGISTRATION_REJECTION")

    program = pathlib.Path(env("NIXTEST_ROOT_REGISTRATION_APP"))
    if not program.is_file():
        fail("root companion app was not built: %r" % str(program))
    script = program.read_text(encoding="utf-8")
    for needle in (suite, probe_case, rejection):
        if needle not in script:
            fail(
                "companion app does not expose %r in its declared probe identity"
                % needle
            )
    if companion not in str(program):
        fail(
            "companion app program is not the registered %r operation: %r"
            % (companion, str(program))
        )
    note("companion app exposes the expected suite, case, and diagnostic")


def check_lazy_selection(workdir):
    body = """
builtins.toJSON {
  checks = builtins.attrNames root.checks;
  apps = builtins.attrNames root.apps;
  selectedCheck = root.checks.registration.drvPath;
  selectedApp = root.apps.registration;
}
"""
    result = evaluate(root_expression(body), store=private_store(workdir))
    if result.returncode != 0:
        fail(
            "selecting the registration family failed\nstderr:\n%s\nstdout:\n%s"
            % (result.stderr, result.stdout)
        )
    try:
        selection = json.loads(result.stdout)
    except ValueError as error:
        fail("registration selection did not return JSON (%s): %s" % (error, result.stdout))
    for section in ("checks", "apps"):
        names = selection.get(section)
        if not isinstance(names, list) or "registration" not in names or "poisoned" not in names:
            fail(
                "registry %s listing is %r, expected registration and poisoned"
                % (section, names)
            )
    if not str(selection.get("selectedCheck", "")).endswith(".drv"):
        fail("selected registration check did not expose a .drvPath")
    if not str(selection.get("selectedApp", "")).endswith(
        env("NIXTEST_ROOT_REGISTRATION_COMPANION")
    ):
        fail("selected registration app is not the registered companion operation")
    note("listing and forcing the registration family does not force the poisoned family")


def expect_sentinel(expression, sentinel, label, workdir):
    result = evaluate(expression, store=private_store(workdir))
    if result.returncode == 0:
        fail("%s: expected the poisoned selection to fail, but nix eval succeeded" % label)
    output = result.stderr + result.stdout
    if sentinel not in output:
        fail(
            "%s: expected sentinel %r in nix eval output\nstderr:\n%s"
            % (label, sentinel, result.stderr)
        )
    note("%s: poisoned selection failed with its sentinel diagnostic" % label)


def main():
    workdir = pathlib.Path(tempfile.mkdtemp(prefix="nixtest-root-conformance-"))
    check_manifest()
    check_root_output()
    check_companion_identity()
    check_lazy_selection(workdir)
    expect_sentinel(
        root_expression("root.checks.poisoned.drvPath"),
        HOST_SENTINEL,
        "poisoned host family",
        workdir,
    )
    expect_sentinel(
        root_expression("root.apps.poisoned"),
        PROBE_SENTINEL,
        "poisoned companion family",
        workdir,
    )
    note("all root registration conformance cases passed")


if __name__ == "__main__":
    main()
