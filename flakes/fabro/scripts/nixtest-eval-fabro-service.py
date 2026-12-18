#!/usr/bin/env python3
"""Evaluate the locked Fabro service keychain diagnostic fixture.

The Fabro contract suite cannot assert this evaluator diagnostic inside its
sandboxed check: the undeclared keychain reference fails while the Home Manager
configuration is forced, before any case value exists. This owner-scoped app
runs that probe outside the derivation sandbox, against the area's locked
packages and its fixed fixtures, and emits one collector-compatible
observation.

The app never reads a root host or another area's fixture. It evaluates the
valid control fixture first so a failing evaluation boundary cannot masquerade
as the expected negative case, then evaluates the invalid fixture and accepts
only a nonzero exit that carries the intended module diagnostic. Start errors,
timeouts, signals, unexpected success, missing or forbidden text, and unrelated
Nix/store/daemon failures are all failures.

Observed streams are preserved verbatim up to a bounded tail. The observation
shape is a JSON list of ``{suite, case, actual}`` entries whose ``actual`` has
``status``, ``signal``, ``stdout``, ``stderr``, and ``diagnostic`` members.
"""

import argparse
import json
import os
import re
import sys
import tempfile

from nixtest_harness import (
    EvalFailure as EvalAppFailure,
    MAX_STREAM_CHARS,
    add_common_arguments,
    evaluation_environment,
    excerpt,
    nix_string,
    remove_output,
    resolve_timeout,
    run_process,
    matched_patterns,
    write_observation,
)

SUITE = "fabro/fabro-service"
CASE = "undeclared keychain secret references fail the eval loudly"
REQUIRED_FRAGMENTS = (
    "programs.fabro.keychainSecrets.SESSION_SECRET must name a "
    "home.mcp.keychainSecrets entry",
)
FORBIDDEN_FRAGMENTS = (
    "unavailable from macOS Keychain",
    "not starting without it",
)
UNRELATED_PATTERNS = (
    r"cannot connect to daemon",
    r"cannot open connection to (?:remote )?store",
    r"cannot query (?:the )?store",
    r"connection refused",
    r"could not resolve hostname",
    r"temporary failure in name resolution",
    r"unable to download",
    r"error: .* is not valid",
    r"no such file or directory",
    r"was not found",
    r"permission denied",
    r"store path",
    r"store is read-only",
    r"sqlite",
    r"nix database",
    r"database is locked",
    r"unable to (?:open|query) .*database",
    r"read-only (?:file system|store)",
    r"cannot be created in read-only mode",
    r"cannot add (?:path|to store)",
    r"error: build of .* failed",
    r"failed to build",
    r"builder failed",
    r"interrupted by the user",
    r"unable to start (?:the )?daemon",
    r"daemon .* failed",
    r"flakes are disabled",
    r"experimental nix feature .* is disabled",
    r"error: getting status of",
    r"error: cannot (?:access|stat)",
)
UNRELATED_REGEXES = tuple(re.compile(pattern, re.IGNORECASE) for pattern in UNRELATED_PATTERNS)
DEFAULT_TIMEOUT_SECONDS = 300.0
CONTROL_PROGRAM_ARGUMENTS = ["server", "start", "--foreground", "--no-web"]
CONTROL_WRAPPER = None


def fixture_paths(area_root):
    fixtures = os.path.join(area_root, "tests", "nixtest", "fixtures")
    return (
        os.path.join(fixtures, "fabro-service-valid-control.nix"),
        os.path.join(fixtures, "fabro-service-undeclared-keychain.nix"),
    )


def build_expression(area_root, nixpkgs_path, home_manager_path, system, fixture):
    return """
let
  pkgs = import %s {
    system = %s;
    overlays = [
      (_final: prev: {
        fabro = prev.runCommand "fabro-fixture" { } ''
          mkdir -p "$out/bin"
          printf '#!/bin/sh\\nexit 0\\n' >"$out/bin/fabro"
          chmod +x "$out/bin/fabro"
        '';
      })
    ];
  };
  hmLib = import %s {
    lib = import %s;
  };
  hm = hmLib.homeManagerConfiguration {
    inherit pkgs;
    modules = [
      %s
      {
        home.username = "fabro-test";
        home.homeDirectory = "/Users/fabro-test";
        home.stateVersion = "26.05";
        manual.manpages.enable = false;
      }
      (import %s)
    ];
  };
  agent = hm.config.launchd.agents.fabro;
in
{
  hasAgent = hm.config.launchd.agents ? fabro;
  programArguments = map toString agent.config.ProgramArguments;
  wrapper = hm.config.programs.fabro._wrapper;
}
""" % (
        nix_string(nixpkgs_path),
        nix_string(system),
        nix_string(os.path.join(home_manager_path, "lib")),
        nix_string(os.path.join(nixpkgs_path, "lib")),
        nix_string(os.path.join(area_root, "modules", "fabro.nix")),
        nix_string(fixture),
    )


def run_nix(nix_bin, expression, env, work_dir, timeout, offline=False):
    argv = [
        nix_bin,
        "eval",
        "--impure",
        "--no-write-lock-file",
    ]
    if offline:
        argv.append("--offline")
    argv.extend(
        [
            "--json",
            "--expr",
            expression,
        ]
    )
    return run_process(argv, work_dir, env, timeout)


def evaluate_control(args, env, work_dir, fixture):
    status, stdout, stderr = run_nix(
        args.nix_bin,
        build_expression(
            args.area_root,
            args.nixpkgs_path,
            args.home_manager_path,
            args.system,
            fixture,
        ),
        env,
        work_dir,
        args.timeout,
        args.offline,
    )
    if status != 0:
        raise EvalAppFailure(
            "control fixture failed with status %d: %s"
            % (status, excerpt(stderr) or "no stderr")
        )
    try:
        rendered = json.loads(stdout)
    except ValueError as error:
        raise EvalAppFailure(
            "control fixture did not return JSON (%s): %s"
            % (error, excerpt(stdout) or "no stdout")
        )
    if not isinstance(rendered, dict):
        raise EvalAppFailure("control fixture result is not a JSON object")
    if rendered.get("hasAgent") is not True:
        raise EvalAppFailure("control fixture did not register the fabro launchd agent")
    if rendered.get("wrapper") is not None:
        raise EvalAppFailure("control fixture rendered an unexpected keychain wrapper")
    program_arguments = rendered.get("programArguments")
    if not isinstance(program_arguments, list) or len(program_arguments) < 2:
        raise EvalAppFailure("control fixture rendered invalid program arguments")
    if not re.search(r"/bin/fabro$", str(program_arguments[0])):
        raise EvalAppFailure(
            "control fixture rendered an unexpected fabro executable: %s"
            % excerpt(str(program_arguments[0]))
        )
    if program_arguments[1:] != CONTROL_PROGRAM_ARGUMENTS:
        raise EvalAppFailure(
            "control fixture rendered unexpected program arguments: %s"
            % excerpt(json.dumps(program_arguments[1:]))
        )


def find_diagnostic(stderr):
    for line in stderr.splitlines():
        if REQUIRED_FRAGMENTS[0] in line:
            return line
    return ""


def validate_invalid(stderr, forbidden_fragments=FORBIDDEN_FRAGMENTS):
    missing = [
        fragment for fragment in REQUIRED_FRAGMENTS if fragment not in stderr
    ]
    if missing:
        raise EvalAppFailure(
            "missing required diagnostic fragment(s): %s" % ", ".join(missing)
        )
    found_forbidden = [
        fragment for fragment in forbidden_fragments if fragment in stderr
    ]
    if found_forbidden:
        raise EvalAppFailure(
            "forbidden keychain wrapper diagnostic appeared: %s"
            % ", ".join(found_forbidden)
        )
    unrelated = matched_patterns(UNRELATED_REGEXES, stderr)
    if unrelated:
        raise EvalAppFailure(
            "unrelated evaluator failure appeared: %s" % ", ".join(unrelated)
        )
    diagnostic = find_diagnostic(stderr)
    if diagnostic == "":
        raise EvalAppFailure(
            "missing required diagnostic line with %r" % REQUIRED_FRAGMENTS[0]
        )
    return diagnostic


def collect_observations(args):
    valid_fixture, invalid_fixture = fixture_paths(args.area_root)
    for fixture in (valid_fixture, invalid_fixture):
        if not os.path.isfile(fixture):
            raise EvalAppFailure("missing locked fixture %s" % fixture)
    with tempfile.TemporaryDirectory(prefix="nixtest-eval-fabro-service-") as work_dir:
        env = evaluation_environment(work_dir)
        evaluate_control(args, env, work_dir, valid_fixture)
        status, stdout, stderr = run_nix(
            args.nix_bin,
            build_expression(
                args.area_root,
                args.nixpkgs_path,
                args.home_manager_path,
                args.system,
                invalid_fixture,
            ),
            env,
            work_dir,
            args.timeout,
            args.offline,
        )
    if status == 0:
        raise EvalAppFailure(
            "invalid fixture evaluated successfully; expected the undeclared-keychain diagnostic"
        )
    diagnostic = validate_invalid(stderr)
    return [
        {
            "suite": SUITE,
            "case": CASE,
            "actual": {
                "status": status,
                "signal": None,
                "stdout": stdout,
                "stderr": stderr,
                "diagnostic": diagnostic,
            },
        }
    ]


def parse_args(argv):
    parser = argparse.ArgumentParser(
        description="Evaluate the fixed Fabro service keychain diagnostic fixture."
    )
    parser.add_argument(
        "--area-root",
        default=os.environ.get("NIXTEST_AREA_ROOT"),
        help="Fabro area root containing the module and fixtures",
    )
    parser.add_argument(
        "--nixpkgs-path",
        default=os.environ.get("NIXTEST_NIXPKGS_PATH"),
        help="locked nixpkgs source path",
    )
    parser.add_argument(
        "--home-manager-path",
        default=os.environ.get("NIXTEST_HOME_MANAGER_PATH"),
        help="locked home-manager source path",
    )
    parser.add_argument(
        "--system",
        default=os.environ.get("NIXTEST_SYSTEM"),
        help="Nix system used for the locked package set",
    )
    parser.add_argument(
        "--nix-bin",
        default=os.environ.get("NIXTEST_NIX_BIN") or "nix",
        help="nix executable used for the probe",
    )
    add_common_arguments(parser, DEFAULT_TIMEOUT_SECONDS, offline=True)
    args = parser.parse_args(argv)
    for name, value in (
        ("--area-root", args.area_root),
        ("--nixpkgs-path", args.nixpkgs_path),
        ("--home-manager-path", args.home_manager_path),
        ("--system", args.system),
    ):
        if not value:
            parser.error("%s is required (or set its NIXTEST_* environment variable)" % name)
    return resolve_timeout(parser, args, DEFAULT_TIMEOUT_SECONDS)


def main(argv=None):
    args = parse_args(argv)
    try:
        observations = collect_observations(args)
        write_observation(observations, args.output)
    except EvalAppFailure as error:
        remove_output(args.output)
        print("nixtest-eval-fabro-service: %s" % error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
