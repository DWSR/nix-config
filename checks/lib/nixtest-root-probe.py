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
import subprocess
import sys
import tempfile

DEFAULT_TIMEOUT_SECONDS = 300.0
MAX_STREAM_CHARS = 65536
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


class ProbeFailure(Exception):
    """A reported failure that should not include a traceback."""


def nix_string(value):
    return json.dumps(value, ensure_ascii=True)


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


def evaluation_environment(work_dir):
    home = os.path.join(work_dir, "home")
    tmp = os.path.join(work_dir, "tmp")
    config = os.path.join(home, ".config")
    os.makedirs(tmp, exist_ok=True)
    os.makedirs(os.path.join(config, "nix"), exist_ok=True)
    env = dict(os.environ)
    for name in (
        "NIX_REMOTE",
        "NIX_STORE",
        "NIX_STORE_DIR",
        "NIX_STATE_DIR",
        "NIX_LOG_DIR",
        "NIX_DAEMON_SOCKET_PATH",
    ):
        env.pop(name, None)
    env.update(
        {
            "HOME": home,
            "TMPDIR": tmp,
            "XDG_CACHE_HOME": os.path.join(home, ".cache"),
            "XDG_CONFIG_HOME": config,
            "XDG_DATA_HOME": os.path.join(home, ".local", "share"),
            "XDG_STATE_HOME": os.path.join(home, ".local", "state"),
            "NIX_CONF_DIR": os.path.join(config, "nix"),
            "NIX_USER_CONF_FILES": "",
            "NIX_CONFIG": "experimental-features = nix-command flakes",
            "NIX_PATH": "",
            "LANG": "C.UTF-8",
            "LC_ALL": "C.UTF-8",
        }
    )
    return env


def read_tail(handle):
    handle.seek(0, os.SEEK_END)
    size = handle.tell()
    handle.seek(max(0, size - MAX_STREAM_CHARS))
    return handle.read().decode("utf-8", "replace")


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
    with tempfile.TemporaryFile() as stdout_file, tempfile.TemporaryFile() as stderr_file:
        try:
            process = subprocess.Popen(
                argv,
                cwd=work_dir,
                env=env,
                stdin=subprocess.DEVNULL,
                stdout=stdout_file,
                stderr=stderr_file,
            )
        except OSError as error:
            raise ProbeFailure("cannot start nix %r: %s" % (nix_bin, error))
        try:
            status = process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
            raise ProbeFailure(
                "nix evaluation timed out after %g seconds" % timeout
            )
        if status < 0:
            raise ProbeFailure(
                "nix evaluation was terminated by signal %d" % (-status)
            )
        return status, read_tail(stdout_file), read_tail(stderr_file)


def excerpt(text, limit=2000):
    text = text.strip()
    if len(text) > limit:
        return "..." + text[-limit:]
    return text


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
    unrelated = [
        pattern.pattern for pattern in UNRELATED_REGEXES if pattern.search(stderr)
    ]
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


def write_observation(observations, output):
    payload = json.dumps(observations, ensure_ascii=True) + "\n"
    if output is None:
        sys.stdout.write(payload)
        return
    try:
        with open(output, "w", encoding="utf-8") as handle:
            handle.write(payload)
    except OSError as error:
        raise ProbeFailure("cannot write observation %s: %s" % (output, error))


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
        raise ProbeFailure("NIXTEST_TIMEOUT is not a number: %r" % raw)


def default_offline():
    raw = os.environ.get("NIXTEST_NIX_OFFLINE")
    if raw is None:
        return False
    return raw.strip().lower() in ("1", "true", "yes")


def parse_args(argv):
    parser = argparse.ArgumentParser(
        description="Collect the declared root registration evaluator diagnostic."
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=None,
        help="evaluation timeout in seconds (default: %g)" % DEFAULT_TIMEOUT_SECONDS,
    )
    parser.add_argument(
        "--offline",
        action="store_true",
        default=default_offline(),
        help="pass --offline to the nested nix evaluation (or set NIXTEST_NIX_OFFLINE=1)",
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
        except ProbeFailure as error:
            parser.error(str(error))
    if args.timeout <= 0:
        parser.error("--timeout must be positive")
    return args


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
