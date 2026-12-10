#!/usr/bin/env python3
"""Evaluate the personal Linux builder host-key pin diagnostics.

The actual `Brandons-MacBook-Pro` configuration warns successfully when the
committed Linux builder host-key pin is absent and rejects a malformed pin at
evaluation time. The sandboxed root check cannot observe evaluator stderr, so
this lazy companion app evaluates the real personal configuration extended
with one fixed pin path per case and emits Nixtest observations.

The app only forces `cfg.nix-config.linuxBuilder.buildersFile.text`; it never
activates a host, reads a secret value, updates a lock, or runs a nested build.
Spawn errors, timeouts, signals, unexpected success, a missing warning or
diagnostic, a wrong output shape, and unrelated Nix/store/daemon failures are
failures, not passes. Captured streams are bounded.
"""

import argparse
import base64
import json
import os
import re
import subprocess
import sys
import tempfile

DEFAULT_TIMEOUT_SECONDS = 300.0
MAX_STREAM_CHARS = 65536

SUITE = "root/linux-builder"
PERSONAL_HOST = "Brandons-MacBook-Pro"

VALID_PIN = "tests/linux-nix-remote-builder/fixtures/ssh_host_ed25519_key.pub"
MISSING_PIN = "tests/nixtest-migration/root/fixtures/linux-builder/missing-host-key.pub"
MALFORMED_PIN = "tests/nixtest-migration/root/fixtures/linux-builder/malformed-host-key.pub"

MISSING_CASE = "a missing Linux host-key pin keeps evaluation working and fails closed"
MALFORMED_CASE = "the Linux host-key pin must be a single ssh-ed25519 public key"

LINUX_ENDPOINT = "ssh-ng://builder@linux-builder.tuxedo-musical.ts.net"
LINUX_SYSTEM = "aarch64-linux"
LINUX_CLIENT_KEY_PATH = "/run/secrets/linux-builder-client-key"
LINUX_RECORD_BASE = (
    "%s %s %s 4 1 - -" % (LINUX_ENDPOINT, LINUX_SYSTEM, LINUX_CLIENT_KEY_PATH)
)
WARNING_PREFIX = "nix-config: the Linux builder SSH host-key pin is missing at "
DIAGNOSTIC_PREFIX = (
    "nix-config: the Linux builder SSH host-key pin is not an ssh-ed25519 public key: "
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


class PinFailure(Exception):
    """A reported failure that should not include a traceback."""


def nix_string(value):
    return json.dumps(value, ensure_ascii=True)


def missing_warning(path):
    return "%s%s" % (WARNING_PREFIX, path)


def malformed_diagnostic(path):
    return "%s%s" % (DIAGNOSTIC_PREFIX, path)


def unrelated_patterns(stderr):
    return [
        pattern.pattern for pattern in UNRELATED_REGEXES if pattern.search(stderr)
    ]


def reject_unrelated(stderr):
    unrelated = unrelated_patterns(stderr)
    if unrelated:
        raise PinFailure(
            "the evaluator hit an unrelated Nix/store/daemon error: %s\nstderr:\n%s"
            % (", ".join(unrelated), excerpt(stderr) or "no stderr")
        )


def evaluation_expression(repo, pin_path):
    return """
let
  flake = builtins.getFlake (toString %s);
  host = flake.darwinConfigurations.%s.extendModules {
    modules = [ ({ ... }: { nix-config.linuxBuilder.hostKeyPin = %s; }) ];
  };
  cfg = host.config;
in
{ buildersText = cfg.nix-config.linuxBuilder.buildersFile.text; }
""" % (nix_string(repo), nix_string(PERSONAL_HOST), nix_string(pin_path))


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
            raise PinFailure("cannot start nix %r: %s" % (nix_bin, error))
        try:
            status = process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
            raise PinFailure("nix evaluation timed out after %g seconds" % timeout)
        if status < 0:
            raise PinFailure("nix evaluation was terminated by signal %d" % (-status))
        return status, read_tail(stdout_file), read_tail(stderr_file)


def parse_builders(stdout):
    try:
        payload = json.loads(stdout)
    except ValueError as error:
        raise PinFailure(
            "the evaluator did not return JSON (%s): %s"
            % (error, excerpt(stdout) or "no stdout")
        )
    if not isinstance(payload, dict) or "buildersText" not in payload:
        raise PinFailure(
            "the evaluator output must be an object with buildersText: %s"
            % (excerpt(stdout) or "no stdout")
        )
    text = payload["buildersText"]
    if not isinstance(text, str):
        raise PinFailure("buildersText must be a string, got %r" % (type(text).__name__,))
    records = [record.rstrip("\r") for record in text.rstrip("\r\n").split("\n")]
    if len(records) != 2:
        raise PinFailure(
            "the builders output must contain exactly two machine records, got %d"
            % len(records)
        )
    if " aarch64-darwin " not in records[0]:
        raise PinFailure(
            "the first machine record must be the Darwin record: %r" % records[0]
        )
    return records


def fixture_base64(path):
    try:
        with open(path, "rb") as handle:
            payload = handle.read()
    except OSError as error:
        raise PinFailure("cannot read the committed fixture pin at %s: %s" % (path, error))
    return base64.b64encode(payload).decode("ascii")


def validate_control(stdout, stderr, expected_linux_record):
    if WARNING_PREFIX in stderr:
        raise PinFailure(
            "the committed fixture pin unexpectedly warned that the missing-pin "
            "path was taken\nstderr:\n%s" % (excerpt(stderr) or "no stderr")
        )
    records = parse_builders(stdout)
    if records[1] != expected_linux_record:
        raise PinFailure(
            "the pinned Linux record is %r, expected %r"
            % (records[1], expected_linux_record)
        )
    return records[1]


def validate_missing(status, stdout, stderr, missing_path):
    if status != 0:
        reject_unrelated(stderr)
        raise PinFailure(
            "the missing-pin evaluation failed with status %d; expected a successful "
            "warning\nstderr:\n%s" % (status, excerpt(stderr) or "no stderr")
        )
    warning = missing_warning(missing_path)
    if warning not in stderr:
        raise PinFailure(
            "the missing-pin warning %r is absent\nstderr:\n%s"
            % (warning, excerpt(stderr) or "no stderr")
        )
    records = parse_builders(stdout)
    if records[1] != LINUX_RECORD_BASE:
        raise PinFailure(
            "the unpinned Linux record is %r, expected %r so the record fails closed"
            % (records[1], LINUX_RECORD_BASE)
        )
    return {
        "suite": SUITE,
        "case": MISSING_CASE,
        "actual": {
            "status": status,
            "warning": True,
            "linuxRecord": records[1],
        },
    }


def validate_malformed(status, stdout, stderr, malformed_path):
    if status == 0:
        raise PinFailure(
            "the malformed-pin evaluation succeeded; expected the ssh-ed25519 "
            "diagnostic"
        )
    reject_unrelated(stderr)
    diagnostic = malformed_diagnostic(malformed_path)
    if diagnostic not in stderr:
        raise PinFailure(
            "the malformed-pin diagnostic %r is absent\nstderr:\n%s"
            % (diagnostic, excerpt(stderr) or "no stderr")
        )
    return {
        "suite": SUITE,
        "case": MALFORMED_CASE,
        "actual": {
            "status": status,
            "signal": None,
            "diagnostic": diagnostic,
        },
    }


def collect_observations(repo, nix_bin, timeout):
    valid_pin = os.path.join(repo, VALID_PIN)
    missing_pin = os.path.join(repo, MISSING_PIN)
    malformed_pin = os.path.join(repo, MALFORMED_PIN)
    if not os.path.isfile(valid_pin):
        raise PinFailure("missing committed fixture pin %s" % valid_pin)
    if not os.path.isfile(malformed_pin):
        raise PinFailure("missing malformed fixture pin %s" % malformed_pin)
    if os.path.exists(missing_pin):
        raise PinFailure("the missing-pin fixture must not exist: %s" % missing_pin)

    expected_linux_record = "%s %s" % (LINUX_RECORD_BASE, fixture_base64(valid_pin))

    status, stdout, stderr = run_nix(
        nix_bin, evaluation_expression(repo, valid_pin), repo, timeout
    )
    if status != 0:
        reject_unrelated(stderr)
        raise PinFailure(
            "the committed fixture pin failed with status %d; the evaluator boundary "
            "is broken\nstderr:\n%s" % (status, excerpt(stderr) or "no stderr")
        )
    validate_control(stdout, stderr, expected_linux_record)

    status, stdout, stderr = run_nix(
        nix_bin, evaluation_expression(repo, missing_pin), repo, timeout
    )
    missing_observation = validate_missing(status, stdout, stderr, missing_pin)

    status, stdout, stderr = run_nix(
        nix_bin, evaluation_expression(repo, malformed_pin), repo, timeout
    )
    malformed_observation = validate_malformed(status, stdout, stderr, malformed_pin)

    return [missing_observation, malformed_observation]


def write_observation(observations, output):
    payload = json.dumps(observations, ensure_ascii=True) + "\n"
    if output is None:
        sys.stdout.write(payload)
        return
    try:
        with open(output, "w", encoding="utf-8") as handle:
            handle.write(payload)
    except OSError as error:
        raise PinFailure("cannot write observation %s: %s" % (output, error))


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
        raise PinFailure("NIXTEST_TIMEOUT is not a number: %r" % raw)


def parse_args(argv):
    parser = argparse.ArgumentParser(
        description="Evaluate the personal Linux builder host-key pin diagnostics."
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
        except PinFailure as error:
            parser.error(str(error))
    if args.timeout <= 0:
        parser.error("--timeout must be positive")
    return args


def main(argv=None):
    args = parse_args(argv)
    repo = os.path.abspath(args.repo)
    try:
        if not os.path.isfile(os.path.join(repo, "flake.nix")):
            raise PinFailure(
                "%s is not a nix-config checkout (missing flake.nix); run from the "
                "repository root" % repo
            )
        observations = collect_observations(repo, args.nix, args.timeout)
        write_observation(observations, args.output)
    except PinFailure as error:
        remove_output(args.output)
        print("nixtest-eval-root-linux-builder-pin: %s" % error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
