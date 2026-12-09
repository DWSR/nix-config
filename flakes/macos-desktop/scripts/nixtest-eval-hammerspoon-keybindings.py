#!/usr/bin/env python3
"""Evaluate the fixed Hammerspoon keybinding diagnostic fixtures.

The focused contract check cannot assert the renderer's failure text inside its
sandbox: ``builtins.tryEval`` collapses the named ``throw`` into an
unsuccessful evaluation. This owner-scoped app runs the same pure
``nix eval`` of the area renderer outside the derivation sandbox, against the
area's locked nixpkgs ``lib`` and the fixed fixture set, and emits one
collector-compatible observation per malformed fixture.

The app never reads a root host or another area's fixture. It evaluates the
valid ``validMulti`` control once up front so a failing evaluation boundary
cannot masquerade as an expected negative case, then evaluates each malformed
fixture and accepts only a nonzero exit that carries that fixture's intended
``hammerspoon-keybindings:`` message. Start errors, timeouts, signals,
unexpected success, missing or wrong diagnostics, and unrelated
Nix/store/daemon/flake failures are all failures.
"""

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile

SUITE = "macos-desktop/hammerspoon-keybindings"
CONTROL = "validMulti"
CONTROL_FRAGMENTS = (
    "hs.automaticallyCheckForUpdates(false)",
    "hs.hotkey.bind(",
)
CASES = (
    (
        "duplicate",
        'malformed set "duplicate" aborts renderer evaluation naming the offence (4.3)',
        "duplicate hotkey 'cmd+ctrl+a'",
    ),
    (
        "zeroAction",
        'malformed set "zeroAction" aborts renderer evaluation naming the offence (4.3)',
        "declares no action",
    ),
    (
        "twoAction",
        'malformed set "twoAction" aborts renderer evaluation naming the offence (4.3)',
        "declares 2 actions",
    ),
    (
        "emptyKey",
        'malformed set "emptyKey" aborts renderer evaluation naming the offence (4.3)',
        "is missing its key",
    ),
    (
        "badMod",
        'malformed set "badMod" aborts renderer evaluation naming the offence (4.3)',
        "unsupported modifier(s) hyper",
    ),
    (
        "badKey",
        'malformed set "badKey" aborts renderer evaluation naming the offence (4.3)',
        "unsupported key 'F21'",
    ),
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
    r"error: flake",
    r"does not provide attribute",
    r"is not a flake",
    r"error: getting status of",
    r"error: cannot (?:access|stat)",
)
UNRELATED_REGEXES = tuple(re.compile(pattern, re.IGNORECASE) for pattern in UNRELATED_PATTERNS)
MAX_STREAM_CHARS = 65536
DEFAULT_TIMEOUT_SECONDS = 120.0


class EvalAppFailure(Exception):
    """A reported failure that should not include a traceback."""


def nix_string(value):
    return json.dumps(value, ensure_ascii=True)


def fixture_path(area_root):
    return os.path.join(area_root, "tests", "hammerspoon-keybindings", "fixtures.nix")


def build_expression(area_root, nixpkgs_path, fixture):
    return """
let
  lib = (import %s { system = builtins.currentSystem; }).lib;
  fixtures = import %s;
  render = import %s { inherit lib; };
in
render fixtures.%s
""" % (
        nix_string(nixpkgs_path),
        nix_string(fixture_path(area_root)),
        nix_string(os.path.join(area_root, "modules", "hammerspoon-keybindings", "render.nix")),
        fixture,
    )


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


def run_nix(nix_bin, expression, env, work_dir, timeout):
    argv = [
        nix_bin,
        "eval",
        "--raw",
        "--impure",
        "--no-write-lock-file",
        "--expr",
        expression,
    ]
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
            raise EvalAppFailure("cannot start nix %r: %s" % (nix_bin, error))
        try:
            status = process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
            raise EvalAppFailure("nix evaluation timed out after %g seconds" % timeout)
        if status < 0:
            raise EvalAppFailure(
                "nix evaluation was terminated by signal %d" % (-status)
            )
        return status, read_tail(stdout_file), read_tail(stderr_file)


def excerpt(text, limit=2000):
    text = text.strip()
    if len(text) > limit:
        return "..." + text[-limit:]
    return text


def evaluate_control(args, env, work_dir):
    status, stdout, stderr = run_nix(
        args.nix_bin,
        build_expression(args.area_root, args.nixpkgs_path, CONTROL),
        env,
        work_dir,
        args.timeout,
    )
    if status != 0:
        raise EvalAppFailure(
            "control fixture failed with status %d: %s"
            % (status, excerpt(stderr) or "no stderr")
        )
    if stdout.strip() == "":
        raise EvalAppFailure("control fixture rendered an empty config")
    for fragment in CONTROL_FRAGMENTS:
        if fragment not in stdout:
            raise EvalAppFailure(
                "control fixture is missing %r in its rendered config" % fragment
            )


def find_diagnostic(stderr, message_fragment):
    for line in stderr.splitlines():
        if message_fragment in line:
            return line
    return ""


def validate_invalid(fixture, message_fragment, stderr):
    if "hammerspoon-keybindings:" not in stderr:
        raise EvalAppFailure(
            "case %r is missing the renderer's hammerspoon-keybindings: prefix" % fixture
        )
    if message_fragment not in stderr:
        raise EvalAppFailure(
            "case %r is missing required diagnostic fragment: %s"
            % (fixture, message_fragment)
        )
    unrelated = [
        pattern.pattern
        for pattern in UNRELATED_REGEXES
        if pattern.search(stderr)
    ]
    if unrelated:
        raise EvalAppFailure(
            "case %r has an unrelated evaluator failure: %s"
            % (fixture, ", ".join(unrelated))
        )
    diagnostic = find_diagnostic(stderr, message_fragment)
    if diagnostic == "":
        raise EvalAppFailure(
            "case %r is missing a diagnostic line with %r" % (fixture, message_fragment)
        )
    return diagnostic


def collect_observations(args):
    fixtures = fixture_path(args.area_root)
    if not os.path.isfile(fixtures):
        raise EvalAppFailure("missing locked fixture %s" % fixtures)
    observations = []
    with tempfile.TemporaryDirectory(prefix="nixtest-eval-hammerspoon-keybindings-") as work_dir:
        env = evaluation_environment(work_dir)
        evaluate_control(args, env, work_dir)
        for fixture, case, message_fragment in CASES:
            status, stdout, stderr = run_nix(
                args.nix_bin,
                build_expression(args.area_root, args.nixpkgs_path, fixture),
                env,
                work_dir,
                args.timeout,
            )
            if status == 0:
                raise EvalAppFailure(
                    "invalid fixture %s evaluated successfully; expected its diagnostic"
                    % fixture
                )
            diagnostic = validate_invalid(fixture, message_fragment, stderr)
            observations.append(
                {
                    "suite": SUITE,
                    "case": case,
                    "actual": {
                        "status": status,
                        "signal": None,
                        "stdout": stdout,
                        "stderr": stderr,
                        "diagnostic": diagnostic,
                    },
                }
            )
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
        raise EvalAppFailure("cannot write observation %s: %s" % (output, error))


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
        raise EvalAppFailure("NIXTEST_TIMEOUT is not a number: %r" % raw)


def parse_args(argv):
    parser = argparse.ArgumentParser(
        description="Evaluate the fixed Hammerspoon keybinding diagnostic fixtures."
    )
    parser.add_argument(
        "--area-root",
        default=os.environ.get("NIXTEST_AREA_ROOT"),
        help="macOS Desktop area root containing the renderer and fixtures",
    )
    parser.add_argument(
        "--nixpkgs-path",
        default=os.environ.get("NIXTEST_NIXPKGS_PATH"),
        help="locked nixpkgs source used for the renderer lib",
    )
    parser.add_argument(
        "--nix-bin",
        default=os.environ.get("NIXTEST_NIX_BIN") or "nix",
        help="nix executable used for the probe",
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
    if not args.area_root:
        parser.error(
            "--area-root is required (or set its NIXTEST_AREA_ROOT environment variable)"
        )
    if not args.nixpkgs_path:
        parser.error(
            "--nixpkgs-path is required (or set its NIXTEST_NIXPKGS_PATH environment variable)"
        )
    if args.timeout is None:
        try:
            args.timeout = default_timeout()
        except EvalAppFailure as error:
            parser.error(str(error))
    if args.timeout <= 0:
        parser.error("--timeout must be positive")
    return args


def main(argv=None):
    args = parse_args(argv)
    try:
        observations = collect_observations(args)
        write_observation(observations, args.output)
    except EvalAppFailure as error:
        remove_output(args.output)
        print("nixtest-eval-hammerspoon-keybindings: %s" % error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
