#!/usr/bin/env python3
"""Evaluate the fixed root LiteLLM service diagnostic fixtures (spec
nixtest-root-contracts, task 2.7).

The root check cannot observe Home Manager assertion failures inside its
sandbox, so this lazy companion app evaluates the real
`flakes/litellm/home-manager.nix` module through the locked Home Manager
fixture with normal store access and emits Nixtest observations.

The app evaluates a valid Home Manager control first at the same evaluator
boundary, then requires each fixed negative fixture to exit nonzero with its
exact required diagnostic and no unrelated Nix/store/daemon/read-only failure.
It never starts a service, activates a host, reads a secret value, updates a
lock, or runs a nested build. Spawn errors, timeouts, signals, unexpected
success, missing fixtures, wrong output shapes, and stale `--output` files are
failures, not passes. Captured streams are bounded.
"""

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile

DEFAULT_TIMEOUT_SECONDS = 300.0
MAX_STREAM_CHARS = 65536

SUITE = "root/litellm-service"
FIXTURE_DIR = "tests/nixtest-migration/root/fixtures/litellm-service"
CONTROL_FIXTURE = "control.nix"

CONTROL_PROJECTION = {
    "hasAgent": True,
    "label": "dev.dwsr.litellm",
    "wrapperRendered": True,
    "settingsRendered": True,
    "masterKeyExcluded": True,
}

CASES = (
    {
        "fixture": "empty-settings.nix",
        "case": "enabled with empty settings fails the eval loudly",
        "diagnostic": "programs.litellm.settings must be non-empty",
    },
    {
        "fixture": "undeclared-master-key-reference.nix",
        "case": (
            "masterKeyReference must name a declared keychain secret when "
            "home.mcp is in scope"
        ),
        "diagnostic": (
            "programs.litellm.masterKeyReference must name a "
            "home.mcp.keychainSecrets entry"
        ),
    },
    {
        "fixture": "undeclared-provider-key-reference.nix",
        "case": "undeclared provider key references fail the eval loudly",
        "diagnostic": (
            "programs.litellm.providerKeys.OPENCODE_API_KEY must name a "
            "home.mcp.keychainSecrets entry"
        ),
    },
)

CONTROL_EXPRESSION = """
let
  wrapperPath = toString config.programs.litellm._wrapper;
  settingsPath = toString config.programs.litellm._settingsFile;
in
{
  hasAgent = config.launchd.agents ? litellm;
  label = config.launchd.agents.litellm.config.Label;
  wrapperRendered = lib.hasInfix "litellm-launchd-wrapper" wrapperPath;
  settingsRendered = lib.hasInfix "litellm-config.yaml" settingsPath;
  masterKeyExcluded =
    !(config.launchd.agents.litellm.config.EnvironmentVariables
      ? LITELLM_MASTER_KEY);
}
"""

REJECTION_EXPRESSION = "builtins.toJSON config.launchd.agents.litellm.config.Label"

UNRELATED_PATTERNS = (
    r"cannot connect to daemon",
    r"cannot open connection to (?:remote )?store",
    r"connection refused",
    r"could not resolve hostname",
    r"temporary failure in name resolution",
    r"unable to download",
    r"no such file or directory",
    r"permission denied",
    r"store is read-only",
    r"sqlite",
    r"nix database",
    r"database is locked",
    r"read-only (?:file system|store)",
    r"cannot add (?:path|to store)",
    r"error: build of .* failed",
    r"failed to build",
    r"interrupted by the user",
    r"unable to start (?:the )?daemon",
    r"flakes are disabled",
    r"experimental nix feature .* is disabled",
    r"error: getting status of",
    r"error: cannot (?:access|stat)",
    r"error: path .* is not valid",
)
UNRELATED_REGEXES = tuple(
    re.compile(pattern, re.IGNORECASE) for pattern in UNRELATED_PATTERNS
)


class ServiceFailure(Exception):
    """A reported failure that should not include a traceback."""


def nix_string(value):
    return json.dumps(value, ensure_ascii=True)


def unrelated_patterns(stderr):
    return [
        pattern.pattern for pattern in UNRELATED_REGEXES if pattern.search(stderr)
    ]


def reject_unrelated(stderr):
    unrelated = unrelated_patterns(stderr)
    if unrelated:
        raise ServiceFailure(
            "the evaluator hit an unrelated Nix/store/daemon error: %s\nstderr:\n%s"
            % (", ".join(unrelated), excerpt(stderr) or "no stderr")
        )


def evaluation_expression(repo, fixture_path, projection):
    return """
let
  repo = %s;
  flake = builtins.getFlake (toString repo);
  nixpkgs = flake.inputs.nixpkgs;
  pkgs = import nixpkgs {
    system = builtins.currentSystem;
    overlays = [ flake.overlays.fixed-packages ];
  };
  lib = pkgs.lib;
  fakeMcp = { lib, ... }: {
    options.home.mcp.keychainSecrets = lib.mkOption {
      type = lib.types.attrsOf lib.types.str;
      default = { };
    };
  };
  base = { pkgs, lib, ... }: {
    home.username = "litellm-test";
    home.homeDirectory = "/Users/litellm-test";
    home.stateVersion = "26.05";
    home.packages = lib.mkForce [ ];
    programs.litellm.package = pkgs.writeShellScriptBin "litellm" "exit 0";
  };
  home = flake.inputs.home-manager.lib.homeManagerConfiguration {
    inherit pkgs;
    modules = [
      (/. + (repo + "/flakes/litellm/home-manager.nix"))
      fakeMcp
      base
      (import (/. + %s))
    ];
  };
  config = home.config;
in
%s
""" % (
        nix_string(repo),
        nix_string(fixture_path),
        projection,
    )


def read_tail(handle):
    handle.seek(0, os.SEEK_END)
    size = handle.tell()
    handle.seek(max(0, size - MAX_STREAM_CHARS))
    return handle.read().decode("utf-8", "replace")


def excerpt(text, limit=2000):
    text = text.strip()
    if len(text) > limit:
        return "..." + text[-limit:]
    return text


def run_nix(nix_bin, expression, repo, timeout):
    argv = [
        nix_bin,
        "eval",
        "--json",
        "--impure",
        "--no-write-lock-file",
        "--builders",
        "",
        "--max-jobs",
        "1",
        "--extra-experimental-features",
        "nix-command flakes",
        "--expr",
        expression,
    ]
    env = dict(os.environ)
    with tempfile.TemporaryFile() as stdout_file, tempfile.TemporaryFile() as stderr_file:
        try:
            process = subprocess.Popen(
                argv,
                cwd=repo,
                env=env,
                stdin=subprocess.DEVNULL,
                stdout=stdout_file,
                stderr=stderr_file,
            )
        except OSError as error:
            raise ServiceFailure("cannot start nix %r: %s" % (nix_bin, error))
        try:
            status = process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
            raise ServiceFailure("nix evaluation timed out after %g seconds" % timeout)
        if status < 0:
            raise ServiceFailure(
                "nix evaluation was terminated by signal %d" % (-status)
            )
        return status, read_tail(stdout_file), read_tail(stderr_file)


def fixture_path(repo, name):
    path = os.path.join(repo, FIXTURE_DIR, name)
    if not os.path.isfile(path):
        raise ServiceFailure("missing fixture %s" % path)
    return path


def parse_control(stdout):
    try:
        payload = json.loads(stdout)
    except ValueError as error:
        raise ServiceFailure(
            "the control evaluator did not return JSON (%s): %s"
            % (error, excerpt(stdout) or "no stdout")
        )
    if not isinstance(payload, dict):
        raise ServiceFailure(
            "the control projection must be a JSON object: %s"
            % (excerpt(stdout) or "no stdout")
        )
    return payload


def validate_control(status, stdout, stderr):
    reject_unrelated(stderr)
    if status != 0:
        raise ServiceFailure(
            "the valid control failed with status %d; the evaluator boundary is "
            "broken\nstderr:\n%s" % (status, excerpt(stderr) or "no stderr")
        )
    projected = parse_control(stdout)
    if projected != CONTROL_PROJECTION:
        raise ServiceFailure(
            "the valid control projected %r, expected %r"
            % (projected, CONTROL_PROJECTION)
        )


def validate_rejection(case, status, stdout, stderr):
    if status == 0:
        raise ServiceFailure(
            "the invalid fixture %r unexpectedly succeeded: %s"
            % (case["fixture"], excerpt(stdout) or "no stdout")
        )
    reject_unrelated(stderr)
    diagnostic = case["diagnostic"]
    if diagnostic not in stderr:
        raise ServiceFailure(
            "the required diagnostic %r is absent for %r\nstderr:\n%s"
            % (diagnostic, case["fixture"], excerpt(stderr) or "no stderr")
        )
    return {
        "suite": SUITE,
        "case": case["case"],
        "actual": {
            "status": status,
            "signal": None,
            "diagnostic": diagnostic,
        },
    }


def collect_observations(repo, nix_bin, timeout):
    control = fixture_path(repo, CONTROL_FIXTURE)
    status, stdout, stderr = run_nix(
        nix_bin,
        evaluation_expression(repo, control, CONTROL_EXPRESSION),
        repo,
        timeout,
    )
    validate_control(status, stdout, stderr)

    observations = []
    for case in CASES:
        path = fixture_path(repo, case["fixture"])
        status, stdout, stderr = run_nix(
            nix_bin,
            evaluation_expression(repo, path, REJECTION_EXPRESSION),
            repo,
            timeout,
        )
        observations.append(validate_rejection(case, status, stdout, stderr))
    return observations


def write_observation(observations, output):
    payload = json.dumps(observations, ensure_ascii=True) + "\n"
    if output is None:
        sys.stdout.write(payload)
        return
    try:
        with open(output, "w", encoding="utf-8") as handle:
            handle.write(payload)
    except OSError as error:
        raise ServiceFailure("cannot write observation %s: %s" % (output, error))


def remove_output(output):
    if output is None:
        return
    try:
        os.remove(output)
    except OSError:
        pass


def default_timeout():
    raw = os.environ.get("NIXTEST_TIMEOUT")
    if raw is None:
        return DEFAULT_TIMEOUT_SECONDS
    try:
        return float(raw)
    except ValueError:
        raise ServiceFailure("NIXTEST_TIMEOUT is not a number: %r" % raw)


def parse_args(argv):
    parser = argparse.ArgumentParser(
        description="Evaluate the fixed root LiteLLM service diagnostics."
    )
    parser.add_argument(
        "--repo",
        default=os.getcwd(),
        help="nix-config checkout to evaluate from (default: current directory)",
    )
    parser.add_argument(
        "--nix",
        default=os.environ.get("NIXTEST_NIX_BIN", "nix"),
        help="nix executable (default: $NIXTEST_NIX_BIN or nix)",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=None,
        help="evaluation timeout in seconds (default: %g)" % DEFAULT_TIMEOUT_SECONDS,
    )
    parser.add_argument(
        "--output",
        default=None,
        help="observation JSON file (default: stdout)",
    )
    args = parser.parse_args(argv)
    if args.timeout is None:
        try:
            args.timeout = default_timeout()
        except ServiceFailure as error:
            parser.error(str(error))
    if args.timeout <= 0:
        parser.error("--timeout must be positive")
    return args


def requested_output(argv):
    arguments = list(sys.argv[1:] if argv is None else argv)
    output = None
    for index, argument in enumerate(arguments):
        if argument == "--output":
            if index + 1 < len(arguments):
                output = arguments[index + 1]
        elif argument.startswith("--output="):
            output = argument.split("=", 1)[1]
    return output


def main(argv=None):
    output = requested_output(argv)
    try:
        args = parse_args(argv)
    except SystemExit as error:
        if error.code != 0:
            remove_output(output)
        raise
    repo = os.path.abspath(args.repo)
    try:
        if not os.path.isfile(os.path.join(repo, "flake.nix")):
            raise ServiceFailure(
                "%s is not a nix-config checkout (missing flake.nix); run from the "
                "repository root" % repo
            )
        observations = collect_observations(repo, args.nix, args.timeout)
        write_observation(observations, args.output)
    except ServiceFailure as error:
        remove_output(args.output)
        print("nixtest-eval-root-litellm-service: %s" % error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
