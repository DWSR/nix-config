#!/usr/bin/env python3
"""Evaluate the fixed root Git MCP signing diagnostic fixtures (spec
nixtest-root-contracts, task 2.8).

The root check cannot observe nix-darwin evaluation failures inside its
sandbox, so this lazy companion app extends the actual personal Darwin host
with one fixed signing declaration per mapped baseline case, evaluates the
host toplevel derivation path with normal store access, and emits Nixtest
observations.

The app evaluates the valid fixed enrollment control first at the same
evaluator boundary, then requires each negative fixture to exit nonzero with
every required option diagnostic and no forbidden or unrelated Nix/store/
daemon/read-only failure. It never activates a host, reads a secret value,
updates a lock, or runs a nested build. SSH-SK public-key blobs are built
deterministically from the locked fixture enrollment; no private material is
included. Spawn errors, timeouts, signals, unexpected success, missing
fixtures, wrong output shapes, and stale `--output` files are failures, not
passes. Captured streams are bounded.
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
MAX_STREAM_CHARS = 1024 * 1024

SUITE = "root/git-mcp-signing"
FIXTURE_DIR = "tests/nixtest-migration/root/fixtures/git-mcp-signing"
CASES_FILE = "cases.json"
LARGE_VALID_KEY_FIXTURE = "ssh-sk-16k.pub"
CONTROL_CASE = "isolated-enabled"
HOST_NAME = "Brandons-MacBook-Pro"
USER_NAME = "brandonmcnama"

SSH_SK_P256_POINT_OFFSET = 54
SSH_SK_P256_POINT_LENGTH = 65
MAX_SSH_PUBLIC_KEY_LINE_LENGTH = 64 * 1024
EXPECTED_NEGATIVE_CASES = 23

REQUIRED_DIAGNOSTICS = frozenset(
    {
        "identityLabel",
        "githubSigningKeyRegistered",
        "stateDir",
        "ctkPublicKeyHash",
        "sshPublicKey",
        "sshFingerprint",
        "signerPackage",
        "adminPackage",
    }
)
ENROLLMENT_FIELDS = (
    "enable",
    "stateDir",
    "identityLabel",
    "ctkPublicKeyHash",
    "sshPublicKey",
    "sshFingerprint",
    "githubSigningKeyRegistered",
)
SPEC_KINDS = frozenset(
    {
        "application",
        "invalid-point",
        "large-application",
        "nul-application",
        "trailing-wire",
        "truncate-base64",
        "unpadded-partial",
    }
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

CONTROL_PROJECTION = """
builtins.toJSON {
  drvPath = builtins.unsafeDiscardStringContext fixture.config.system.build.toplevel.drvPath;
  signing = {
    enable = config.home.mcp.gitMcpSigning.enable;
    identityLabel = config.home.mcp.gitMcpSigning.identityLabel;
    ctkPublicKeyHash = config.home.mcp.gitMcpSigning.ctkPublicKeyHash;
    stateDir = config.home.mcp.gitMcpSigning.stateDir;
  };
}
"""

REJECTION_PROJECTION = """
builtins.unsafeDiscardStringContext fixture.config.system.build.toplevel.drvPath
"""


class SigningFailure(Exception):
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
        raise SigningFailure(
            "the evaluator hit an unrelated Nix/store/daemon error: %s\nstderr:\n%s"
            % (", ".join(unrelated), excerpt(stderr) or "no stderr")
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


def fixture_path(repo):
    path = os.path.join(repo, FIXTURE_DIR, CASES_FILE)
    if not os.path.isfile(path):
        raise SigningFailure("missing fixture %s" % path)
    return path


def load_cases(repo):
    path = fixture_path(repo)
    try:
        with open(path, "r", encoding="utf-8") as handle:
            data = json.load(handle)
    except OSError as error:
        raise SigningFailure("cannot read fixture %s: %s" % (path, error))
    except ValueError as error:
        raise SigningFailure("fixture %s is not valid JSON: %s" % (path, error))
    validate_fixture(data)
    return data


def validate_fixture(data):
    if not isinstance(data, dict):
        raise SigningFailure("the signing fixture must be a JSON object")
    if data.get("schemaVersion") != 1:
        raise SigningFailure("the signing fixture schemaVersion must be 1")
    enrollment = data.get("fixtureEnrollment")
    if not isinstance(enrollment, dict):
        raise SigningFailure("the signing fixture is missing fixtureEnrollment")
    for field in ENROLLMENT_FIELDS:
        if field not in enrollment:
            raise SigningFailure(
                "the signing fixture enrollment is missing %s" % field
            )
    if enrollment["enable"] is not True:
        raise SigningFailure("the signing fixture enrollment must be enabled")
    cases = data.get("cases")
    if not isinstance(cases, list) or not cases:
        raise SigningFailure("the signing fixture must declare a non-empty cases list")
    names = []
    for case in cases:
        if not isinstance(case, dict):
            raise SigningFailure("every signing fixture case must be an object")
        name = case.get("fixture")
        if not isinstance(name, str) or not name:
            raise SigningFailure("a signing fixture case is missing its fixture name")
        if name in names:
            raise SigningFailure("duplicate fixture case %r" % name)
        names.append(name)
    valid = [case for case in cases if case.get("valid")]
    if len(valid) != 1 or valid[0].get("fixture") != CONTROL_CASE:
        raise SigningFailure(
            "the signing fixture must declare exactly one valid %r control"
            % CONTROL_CASE
        )
    negatives = negative_cases(data)
    if len(negatives) != EXPECTED_NEGATIVE_CASES:
        raise SigningFailure(
            "the signing fixture must declare %d negative cases, found %d"
            % (EXPECTED_NEGATIVE_CASES, len(negatives))
        )
    for case in negatives:
        for field in ("case", "baselineCase", "subcase"):
            value = case.get(field)
            if not isinstance(value, str) or not value:
                raise SigningFailure(
                    "signing fixture case %r is missing %s"
                    % (case.get("fixture"), field)
                )
        required = case.get("required")
        if not isinstance(required, list) or not required:
            raise SigningFailure(
                "signing fixture case %r must declare required diagnostics"
                % case["fixture"]
            )
        for token in required:
            if token not in REQUIRED_DIAGNOSTICS:
                raise SigningFailure(
                    "signing fixture case %r names unknown diagnostic %r"
                    % (case["fixture"], token)
                )
        forbidden = case.get("forbidden", [])
        if not isinstance(forbidden, list) or any(
            not isinstance(item, str) or not item for item in forbidden
        ):
            raise SigningFailure(
                "signing fixture case %r has malformed forbidden diagnostics"
                % case["fixture"]
            )
        if not isinstance(case.get("mcpEnabled"), bool):
            raise SigningFailure(
                "signing fixture case %r must declare mcpEnabled" % case["fixture"]
            )
        overrides = case.get("overrides", {})
        raw_packages = case.get("rawPackages", {})
        if not isinstance(overrides, dict) or not isinstance(raw_packages, dict):
            raise SigningFailure(
                "signing fixture case %r has malformed overrides or rawPackages"
                % case["fixture"]
            )
        spec = case.get("sshPublicKeySpec")
        if spec is not None:
            if not isinstance(spec, dict) or spec.get("kind") not in SPEC_KINDS:
                raise SigningFailure(
                    "signing fixture case %r has an unknown sshPublicKeySpec"
                    % case["fixture"]
                )


def negative_cases(data=None):
    if data is None:
        data = load_cases(os.getcwd())
    return [case for case in data["cases"] if not case.get("valid")]


def control_case(data):
    for case in data["cases"]:
        if case.get("valid"):
            return case
    raise SigningFailure("the signing fixture is missing its valid control")


def split_public_key(enrollment):
    parts = enrollment["sshPublicKey"].split(" ")
    if len(parts) < 2:
        raise SigningFailure("the fixture SSH public key is not an OpenSSH key line")
    return parts[0], parts[1], parts[2:]


def encode_public_key(key_type, blob, comment):
    return " ".join([key_type, base64.b64encode(blob).decode("ascii")] + comment)


def with_application(enrollment, application):
    key_type, encoded, comment = split_public_key(enrollment)
    blob = base64.b64decode(encoded)
    point_end = SSH_SK_P256_POINT_OFFSET + SSH_SK_P256_POINT_LENGTH
    if len(blob) < point_end:
        raise SigningFailure("the fixture SSH public key blob is too short")
    payload = (
        blob[:point_end]
        + len(application).to_bytes(4, "big")
        + application
    )
    return encode_public_key(key_type, payload, comment)


def build_ssh_public_key(spec, enrollment):
    kind = spec.get("kind")
    key_type, encoded, comment = split_public_key(enrollment)
    blob = base64.b64decode(encoded)
    if kind == "truncate-base64":
        characters = spec.get("characters")
        if not isinstance(characters, int) or characters <= 0:
            raise SigningFailure("truncate-base64 needs a positive character count")
        if characters >= len(encoded):
            raise SigningFailure("truncate-base64 character count is too large")
        return " ".join([key_type, encoded[:-characters]] + comment)
    if kind == "trailing-wire":
        return encode_public_key(key_type, blob + bytes(4), comment)
    if kind == "invalid-point":
        point_end = SSH_SK_P256_POINT_OFFSET + SSH_SK_P256_POINT_LENGTH
        if len(blob) < point_end:
            raise SigningFailure("the fixture SSH public key blob is too short")
        modified = bytearray(blob)
        for index in range(SSH_SK_P256_POINT_OFFSET + 1, point_end):
            modified[index] = 0
        return encode_public_key(key_type, bytes(modified), comment)
    if kind == "nul-application":
        return with_application(enrollment, b"ssh:\x00fixture")
    if kind in ("application", "large-application"):
        size = spec.get("bytes")
        if not isinstance(size, int) or size < len(b"ssh:"):
            raise SigningFailure("%s needs a byte count of at least 4" % kind)
        return with_application(enrollment, b"ssh:" + b"a" * (size - len(b"ssh:")))
    if kind == "unpadded-partial":
        unpadded = encoded[:-2] if encoded.endswith("==") else encoded.rstrip("=")
        return " ".join([key_type, unpadded] + comment)
    raise SigningFailure("unknown sshPublicKeySpec kind %r" % kind)


def case_ssh_public_key(case, enrollment):
    spec = case.get("sshPublicKeySpec")
    if spec is not None:
        return build_ssh_public_key(spec, enrollment)
    overrides = case.get("overrides", {})
    if "sshPublicKey" in overrides:
        return overrides["sshPublicKey"]
    return enrollment["sshPublicKey"]


def evaluation_expression(repo, fixture_name, ssh_public_key, projection):
    declaration = os.path.join(repo, FIXTURE_DIR, "declaration.nix")
    return """
let
  repo = %s;
  flake = builtins.getFlake repo;
  host = flake.darwinConfigurations.%s;
  fixture = host.extendModules {
    modules = [
      (import (/. + %s) {
        case = %s;
        sshPublicKey = %s;
      })
    ];
  };
  config = fixture.config.home-manager.users.%s;
in
%s
""" % (
        nix_string(repo),
        nix_string(HOST_NAME),
        nix_string(declaration),
        nix_string(fixture_name),
        nix_string(ssh_public_key),
        nix_string(USER_NAME),
        projection,
    )


def run_nix(nix_bin, expression, repo, timeout):
    argv = [
        nix_bin,
        "eval",
        "--raw",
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
            raise SigningFailure("cannot start nix %r: %s" % (nix_bin, error))
        try:
            status = process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
            raise SigningFailure("nix evaluation timed out after %g seconds" % timeout)
        if status < 0:
            raise SigningFailure(
                "nix evaluation was terminated by signal %d" % (-status)
            )
        return status, read_tail(stdout_file), read_tail(stderr_file)


def parse_json_object(stdout, label):
    try:
        payload = json.loads(stdout)
    except ValueError as error:
        raise SigningFailure(
            "the %s evaluator did not return JSON (%s): %s"
            % (label, error, excerpt(stdout) or "no stdout")
        )
    if not isinstance(payload, dict):
        raise SigningFailure(
            "the %s projection must be a JSON object: %s"
            % (label, excerpt(stdout) or "no stdout")
        )
    return payload


def expected_control_signing(enrollment):
    return {
        "enable": True,
        "identityLabel": enrollment["identityLabel"],
        "ctkPublicKeyHash": enrollment["ctkPublicKeyHash"],
        "stateDir": enrollment["stateDir"],
    }


def validate_control(status, stdout, stderr, enrollment):
    reject_unrelated(stderr)
    if status != 0:
        raise SigningFailure(
            "the valid control failed with status %d; the evaluator boundary is "
            "broken\nstderr:\n%s" % (status, excerpt(stderr) or "no stderr")
        )
    payload = parse_json_object(stdout, "valid control")
    drv_path = payload.get("drvPath")
    if (
        not isinstance(drv_path, str)
        or not drv_path.startswith("/nix/store/")
        or not drv_path.endswith(".drv")
    ):
        raise SigningFailure(
            "the valid control did not project a host toplevel drvPath: %r"
            % (drv_path,)
        )
    expected = expected_control_signing(enrollment)
    signing = payload.get("signing")
    if signing != expected:
        raise SigningFailure(
            "the valid control signing projection was %r, expected %r"
            % (signing, expected)
        )


def missing_diagnostics(case, stderr):
    return [token for token in case["required"] if token not in stderr]


def forbidden_diagnostics(case, stderr):
    return [
        token
        for token in case.get("forbidden", [])
        if re.search(token, stderr, re.IGNORECASE)
    ]


def validate_rejection(case, status, stdout, stderr):
    if status == 0:
        raise SigningFailure(
            "the invalid fixture %r unexpectedly succeeded: %s"
            % (case["fixture"], excerpt(stdout) or "no stdout")
        )
    reject_unrelated(stderr)
    missing = missing_diagnostics(case, stderr)
    if missing:
        raise SigningFailure(
            "the required diagnostic(s) %s are absent for %r\nstderr:\n%s"
            % (", ".join(missing), case["fixture"], excerpt(stderr) or "no stderr")
        )
    forbidden = forbidden_diagnostics(case, stderr)
    if forbidden:
        raise SigningFailure(
            "the forbidden diagnostic(s) %s are present for %r\nstderr:\n%s"
            % (", ".join(forbidden), case["fixture"], excerpt(stderr) or "no stderr")
        )
    return {
        "suite": SUITE,
        "case": case["case"],
        "actual": {
            "status": status,
            "signal": None,
            "diagnostic": case["required"][0],
            "required": list(case["required"]),
            "forbidden": list(case.get("forbidden", [])),
        },
    }


def collect_observations(repo, nix_bin, timeout):
    data = load_cases(repo)
    enrollment = data["fixtureEnrollment"]
    control = control_case(data)
    status, stdout, stderr = run_nix(
        nix_bin,
        evaluation_expression(
            repo,
            control["fixture"],
            case_ssh_public_key(control, enrollment),
            CONTROL_PROJECTION,
        ),
        repo,
        timeout,
    )
    validate_control(status, stdout, stderr, enrollment)

    observations = []
    for case in negative_cases(data):
        status, stdout, stderr = run_nix(
            nix_bin,
            evaluation_expression(
                repo,
                case["fixture"],
                case_ssh_public_key(case, enrollment),
                REJECTION_PROJECTION,
            ),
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
        raise SigningFailure("cannot write observation %s: %s" % (output, error))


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
        raise SigningFailure("NIXTEST_TIMEOUT is not a number: %r" % raw)


def parse_args(argv):
    parser = argparse.ArgumentParser(
        description="Evaluate the fixed root Git MCP signing diagnostics."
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
        except SigningFailure as error:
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
            raise SigningFailure(
                "%s is not a nix-config checkout (missing flake.nix); run from the "
                "repository root" % repo
            )
        observations = collect_observations(repo, args.nix, args.timeout)
        write_observation(observations, args.output)
    except SigningFailure as error:
        remove_output(args.output)
        print("nixtest-eval-root-git-mcp-signing: %s" % error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
