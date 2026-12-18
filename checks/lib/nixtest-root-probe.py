#!/usr/bin/env python3
"""Collect declared root evaluator diagnostics for a Nixtest case.

This owner-scoped app runs one fixed root contract probe outside the
derivation sandbox and emits a collector-compatible observation. It first
evaluates the fixed valid control fixture so a broken evaluator boundary
cannot masquerade as an expected rejection, then requires the diagnostic
fixture to exit nonzero with the declared required fragments.

Spawn errors, timeouts, signals, unexpected success, missing or forbidden
text, and unrelated Nix/store/daemon diagnostics are all failures. The app
does not activate a host, read a secret, update a lock, or run a nested build.
Observed streams are bounded; the observation carries the status and the
normalized declared diagnostic line.
"""

import argparse
import json
import os
import re
import subprocess  # noqa: F401 - unit tests patch MODULE.subprocess.Popen
import sys
import tempfile

from nixtest_harness import (
    EvalFailure as ProbeFailure,
    MAX_STREAM_CHARS,
    add_common_arguments,
    default_offline,
    evaluation_environment,
    excerpt,
    nix_string,
    remove_output,
    resolve_timeout,
    run_process,
    matched_patterns,
    write_observation,
)

DEFAULT_TIMEOUT_SECONDS = 300.0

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
)
UNRELATED_REGEXES = tuple(
    re.compile(pattern, re.IGNORECASE) for pattern in UNRELATED_PATTERNS
)
ERROR_LINE = re.compile(r"^\s*error:\s*(?P<message>.*)$")


def required_environment(name):
    value = os.environ.get(name)
    if not value:
        raise ProbeFailure("missing required environment variable %s" % name)
    return value


def load_json_environment(name):
    value = required_environment(name)
    try:
        return json.loads(value)
    except ValueError as error:
        raise ProbeFailure("%s is not valid JSON: %s" % (name, error))


def load_metadata():
    required = required_environment("NIXTEST_ROOT_REQUIRED")
    try:
        required_fragments = json.loads(required)
    except ValueError as error:
        raise ProbeFailure("NIXTEST_ROOT_REQUIRED is not valid JSON: %s" % error)
    if (
        not isinstance(required_fragments, list)
        or not required_fragments
        or not all(isinstance(item, str) and item for item in required_fragments)
    ):
        raise ProbeFailure("NIXTEST_ROOT_REQUIRED must be a nonempty string list")
    forbidden = load_json_environment("NIXTEST_ROOT_FORBIDDEN")
    if not isinstance(forbidden, list) or not all(
        isinstance(item, str) and item for item in forbidden
    ):
        raise ProbeFailure("NIXTEST_ROOT_FORBIDDEN must be a string list")
    expected_control = load_json_environment("NIXTEST_ROOT_EXPECTED_CONTROL")
    if not isinstance(expected_control, dict):
        raise ProbeFailure("NIXTEST_ROOT_EXPECTED_CONTROL must be a JSON object")
    return {
        "suite": required_environment("NIXTEST_ROOT_SUITE"),
        "case": required_environment("NIXTEST_ROOT_CASE"),
        "fixture": required_environment("NIXTEST_ROOT_FIXTURE"),
        "control": required_environment("NIXTEST_ROOT_CONTROL"),
        "expected_control": expected_control,
        "required": required_fragments,
        "forbidden": forbidden,
        "nix_bin": required_environment("NIXTEST_NIX_BIN"),
    }


def run_nix(nix_bin, expression, env, work_dir, timeout, offline):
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


def fixture_expression(path):
    return "import (/. + %s)" % nix_string(path)


def evaluate_control(metadata, env, work_dir, timeout, offline):
    status, stdout, stderr = run_nix(
        metadata["nix_bin"],
        fixture_expression(metadata["control"]),
        env,
        work_dir,
        timeout,
        offline,
    )
    if status != 0:
        raise ProbeFailure(
            "control fixture failed with status %d: %s"
            % (status, excerpt(stderr) or "no stderr")
        )
    try:
        rendered = json.loads(stdout)
    except ValueError as error:
        raise ProbeFailure(
            "control fixture did not return JSON (%s): %s"
            % (error, excerpt(stdout) or "no stdout")
        )
    if rendered != metadata["expected_control"]:
        raise ProbeFailure(
            "control fixture identity is %s, expected %s"
            % (
                excerpt(json.dumps(rendered, sort_keys=True)),
                excerpt(json.dumps(metadata["expected_control"], sort_keys=True)),
            )
        )


def validate_rejection(metadata, stderr):
    missing = [
        fragment for fragment in metadata["required"] if fragment not in stderr
    ]
    if missing:
        raise ProbeFailure(
            "case %r is missing required diagnostic fragment(s): %s\nstderr:\n%s"
            % (metadata["case"], ", ".join(missing), excerpt(stderr) or "no stderr")
        )
    found_forbidden = [
        fragment for fragment in metadata["forbidden"] if fragment in stderr
    ]
    if found_forbidden:
        raise ProbeFailure(
            "case %r has a forbidden activation diagnostic: %s"
            % (metadata["case"], ", ".join(found_forbidden))
        )
    unrelated = matched_patterns(UNRELATED_REGEXES, stderr)
    if unrelated:
        raise ProbeFailure(
            "case %r has an unrelated evaluator failure: %s"
            % (metadata["case"], ", ".join(unrelated))
        )
    for line in stderr.splitlines():
        match = ERROR_LINE.match(line)
        if match and any(fragment in match.group("message") for fragment in metadata["required"]):
            message = match.group("message").strip()
            if message:
                return message
    raise ProbeFailure(
        "case %r is missing its required diagnostic line" % metadata["case"]
    )


def collect_observations(metadata, timeout, offline):
    for label in ("control", "fixture"):
        if not os.path.isfile(metadata[label]):
            raise ProbeFailure("missing locked fixture %s" % metadata[label])
    with tempfile.TemporaryDirectory(prefix="nixtest-root-probe-") as work_dir:
        env = evaluation_environment(work_dir)
        evaluate_control(metadata, env, work_dir, timeout, offline)
        status, _stdout, stderr = run_nix(
            metadata["nix_bin"],
            fixture_expression(metadata["fixture"]),
            env,
            work_dir,
            timeout,
            offline,
        )
        if status == 0:
            raise ProbeFailure(
                "invalid fixture %s evaluated successfully; expected its diagnostic"
                % os.path.basename(metadata["fixture"])
            )
        diagnostic = validate_rejection(metadata, stderr)
    return [
        {
            "suite": metadata["suite"],
            "case": metadata["case"],
            "actual": {
                "status": status,
                "signal": None,
                "diagnostic": diagnostic,
            },
        }
    ]


def parse_args(argv):
    parser = argparse.ArgumentParser(
        description="Collect the declared root registration evaluator diagnostic."
    )
    add_common_arguments(parser, DEFAULT_TIMEOUT_SECONDS, offline=True)
    args = parser.parse_args(argv)
    return resolve_timeout(parser, args, DEFAULT_TIMEOUT_SECONDS)


def main(argv=None):
    args = parse_args(argv)
    try:
        metadata = load_metadata()
        observations = collect_observations(metadata, args.timeout, args.offline)
        write_observation(observations, args.output)
    except ProbeFailure as error:
        remove_output(args.output)
        print("nixtest-eval-root-registration: %s" % error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
