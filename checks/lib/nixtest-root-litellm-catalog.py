#!/usr/bin/env python3
"""Evaluate the fixed root LiteLLM catalog diagnostic fixtures (spec
nixtest-root-contracts, tasks 2.5-2.6).

The production evaluator `flakes/litellm/catalog.nix` rejects inconsistent
catalog tables with `litellm-catalog:` messages. The sandboxed root check
cannot observe evaluator stderr, so this lazy companion app evaluates one
fixed fixture per mapped baseline case with normal store access and emits
Nixtest observations.

The app evaluates the independent valid control first, then requires each
negative fixture to exit nonzero with its exact required diagnostic and no
unrelated Nix/store/daemon/read-only failure. It never activates a host, reads
a secret value, updates a lock, or runs a nested build: each fixture is a
plain `nix eval` of the actual catalog constructor. Spawn errors, timeouts,
signals, unexpected success, missing fixtures, and wrong output shapes are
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

SUITE = "root/litellm-catalog"
FIXTURE_DIR = "tests/nixtest-migration/root/fixtures/litellm-catalog"
CONTROL_FIXTURE = "control.nix"
NIXPKGS_ENV = "NIXTEST_LITELLM_NIXPKGS"

CONTROL_CASE = "a deployment without weight or order emits weight 1 and order 1"

CASES = (
    {
        "fixture": "disagreeing-mode.nix",
        "case": "disagreeing mode fails naming both deployments and the field",
        "diagnostic": (
            "litellm-catalog: logical model 'bar' deployments 'bar@p' and "
            "'bar@q' disagree on 'mode'"
        ),
    },
    {
        "fixture": "disagreeing-request-defaults.nix",
        "case": "disagreeing requestDefaults fails naming both deployments and the field",
        "diagnostic": (
            "litellm-catalog: logical model 'bar' deployments 'bar@p' and "
            "'bar@q' disagree on 'requestDefaults'"
        ),
    },
    {
        "fixture": "disagreeing-limits-context-tokens.nix",
        "case": "disagreeing limits.contextTokens fails naming both deployments and the field",
        "diagnostic": (
            "litellm-catalog: logical model 'bar' deployments 'bar@p' and "
            "'bar@q' disagree on 'limits.contextTokens'"
        ),
    },
    {
        "fixture": "disagreeing-limits-max-output-tokens.nix",
        "case": "disagreeing limits.maxOutputTokens fails naming both deployments and the field",
        "diagnostic": (
            "litellm-catalog: logical model 'bar' deployments 'bar@p' and "
            "'bar@q' disagree on 'limits.maxOutputTokens'"
        ),
    },
    {
        "fixture": "missing-limits-context-tokens.nix",
        "case": "a deployment missing limits.contextTokens names the deployment and the field",
        "diagnostic": (
            "litellm-catalog: logical model 'foo' deployment 'foo@p' is "
            "missing field 'limits.contextTokens'"
        ),
    },
    {
        "fixture": "missing-mode.nix",
        "case": "a deployment missing mode names the deployment and the field",
        "diagnostic": (
            "litellm-catalog: logical model 'foo' deployment 'foo@p' is "
            "missing field 'mode'"
        ),
    },
    {
        "fixture": "non-positive-order.nix",
        "case": "a non-positive order names the deployment",
        "diagnostic": (
            "litellm-catalog: logical model 'solo' deployment 'solo@p' must "
            "set an integer order of at least 1"
        ),
    },
    {
        "fixture": "empty-group.nix",
        "case": "an empty group names the logical model",
        "diagnostic": "litellm-catalog: logical model 'foo' has no deployments",
    },
    {
        "fixture": "unknown-provider.nix",
        "case": "an unknown provider names the deployment and the provider",
        "diagnostic": (
            "litellm-catalog: logical model 'foo' deployment 'foo@nope' "
            "names unknown provider 'nope'"
        ),
    },
    {
        "fixture": "logical-id-slash.nix",
        "case": "a logical id containing a slash names the id and the token",
        "diagnostic": (
            "litellm-catalog: logical model 'foo/bar' must not contain "
            "provider or path token '/'"
        ),
    },
    {
        "fixture": "logical-id-provider-token.nix",
        "case": "a logical id containing a provider token names the id and the token",
        "diagnostic": (
            "litellm-catalog: logical model 'chatgptfoo' must not contain "
            "provider or path token 'chatgpt'"
        ),
    },
    {
        "fixture": "duplicate-deployment-id.nix",
        "case": "a duplicate deployment id names the logical model and the duplicate",
        "diagnostic": (
            "litellm-catalog: logical model 'baz' has duplicate deployment "
            "id 'baz@p'"
        ),
    },
    {
        "fixture": "invalid-default-model.nix",
        "case": "an invalid default model names the model",
        "diagnostic": "litellm-catalog: default model 'nope' is not a logical model",
    },
)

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


class CatalogFailure(Exception):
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
        raise CatalogFailure(
            "the evaluator hit an unrelated Nix/store/daemon error: %s\nstderr:\n%s"
            % (", ".join(unrelated), excerpt(stderr) or "no stderr")
        )


def evaluation_expression(fixture_path, nixpkgs_path):
    return """
(import (/. + %s) { lib = import (/. + %s); })
""" % (
        nix_string(fixture_path),
        nix_string(os.path.join(nixpkgs_path, "lib")),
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
            raise CatalogFailure("cannot start nix %r: %s" % (nix_bin, error))
        try:
            status = process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
            raise CatalogFailure("nix evaluation timed out after %g seconds" % timeout)
        if status < 0:
            raise CatalogFailure(
                "nix evaluation was terminated by signal %d" % (-status)
            )
        return status, read_tail(stdout_file), read_tail(stderr_file)


def fixture_path(repo, name):
    path = os.path.join(repo, FIXTURE_DIR, name)
    if not os.path.isfile(path):
        raise CatalogFailure("missing fixture %s" % path)
    return path


def parse_control(stdout):
    try:
        payload = json.loads(stdout)
    except ValueError as error:
        raise CatalogFailure(
            "the control evaluator did not return JSON (%s): %s"
            % (error, excerpt(stdout) or "no stdout")
        )
    if not isinstance(payload, list) or len(payload) != 1:
        raise CatalogFailure(
            "the control projection must be a one-entry model list: %s"
            % (excerpt(stdout) or "no stdout")
        )
    entry = payload[0]
    if not isinstance(entry, dict):
        raise CatalogFailure("the control model entry must be an object")
    model_info = entry.get("model_info")
    litellm_params = entry.get("litellm_params")
    if not isinstance(model_info, dict) or not isinstance(litellm_params, dict):
        raise CatalogFailure(
            "the control model entry is missing model_info or litellm_params"
        )
    return {
        "id": model_info.get("id"),
        "weight": litellm_params.get("weight"),
        "order": litellm_params.get("order"),
    }


def validate_control(status, stdout, stderr):
    reject_unrelated(stderr)
    if status != 0:
        raise CatalogFailure(
            "the valid control failed with status %d; the evaluator boundary is "
            "broken\nstderr:\n%s" % (status, excerpt(stderr) or "no stderr")
        )
    projected = parse_control(stdout)
    expected = {"id": "solo@p", "weight": 1, "order": 1}
    if projected != expected:
        raise CatalogFailure(
            "the valid control projected %r, expected %r"
            % (projected, expected)
        )


def validate_rejection(case, status, stdout, stderr):
    if status == 0:
        raise CatalogFailure(
            "the invalid fixture %r unexpectedly succeeded: %s"
            % (case["fixture"], excerpt(stdout) or "no stdout")
        )
    reject_unrelated(stderr)
    diagnostic = case["diagnostic"]
    if diagnostic not in stderr:
        raise CatalogFailure(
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


def collect_observations(repo, nix_bin, nixpkgs_path, timeout):
    control = fixture_path(repo, CONTROL_FIXTURE)
    status, stdout, stderr = run_nix(
        nix_bin,
        evaluation_expression(control, nixpkgs_path),
        repo,
        timeout,
    )
    validate_control(status, stdout, stderr)

    observations = []
    for case in CASES:
        path = fixture_path(repo, case["fixture"])
        status, stdout, stderr = run_nix(
            nix_bin,
            evaluation_expression(path, nixpkgs_path),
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
        raise CatalogFailure("cannot write observation %s: %s" % (output, error))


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
        raise CatalogFailure("NIXTEST_TIMEOUT is not a number: %r" % raw)


def default_nixpkgs():
    value = os.environ.get(NIXPKGS_ENV)
    if not value:
        raise CatalogFailure(
            "missing required environment variable %s (the locked nixpkgs source)"
            % NIXPKGS_ENV
        )
    return value


def parse_args(argv):
    parser = argparse.ArgumentParser(
        description="Evaluate the fixed root LiteLLM catalog diagnostics."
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
        "--nixpkgs",
        default=None,
        help="locked nixpkgs source (default: $%s)" % NIXPKGS_ENV,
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
        except CatalogFailure as error:
            parser.error(str(error))
    if args.timeout <= 0:
        parser.error("--timeout must be positive")
    if args.nixpkgs is None:
        try:
            args.nixpkgs = default_nixpkgs()
        except CatalogFailure as error:
            parser.error(str(error))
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
            raise CatalogFailure(
                "%s is not a nix-config checkout (missing flake.nix); run from the "
                "repository root" % repo
            )
        observations = collect_observations(
            repo, args.nix, os.path.abspath(args.nixpkgs), args.timeout
        )
        write_observation(observations, args.output)
    except CatalogFailure as error:
        remove_output(args.output)
        print("nixtest-eval-root-litellm-catalog: %s" % error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
