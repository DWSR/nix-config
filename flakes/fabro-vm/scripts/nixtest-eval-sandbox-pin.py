#!/usr/bin/env python3
"""Evaluate the pinned sandbox wrapper against the fixed lock fixtures.

The sandbox pin contract cannot assert the wrapper's failure diagnostics inside
its sandboxed check: ``builtins.tryEval`` collapses the named ``Throw`` message
into an unsuccessful evaluation. This owner-scoped app runs the same pure
``nix-instantiate`` evaluation the baseline used outside the derivation
sandbox, against the area's fixed fixture locks and the same fabricated
``pkgs.lib.runCommand`` shape, and emits three collector-compatible
observations.

The app never reads a root host, the root lock, or another area's fixture. It
evaluates the valid renamed and follows controls first so a failing evaluation
boundary cannot masquerade as the expected negative cases, then evaluates each
invalid lock fixture and accepts only a nonzero exit that carries that
fixture's intended named message. Start errors, timeouts, signals, unexpected
success, a different fixture's message, and unrelated Nix/store/daemon failures
are all failures.

Observed streams are preserved verbatim up to a bounded tail. The observation
shape is a JSON list of ``{suite, case, actual}`` entries whose ``actual`` has
``status``, ``signal``, ``stdout``, ``stderr``, and ``diagnostic`` members.
"""

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile

SUITE = "fabro-vm/sandbox-pin"
PINNED_REV = "8e875fb8eeb28947e2b4c3e7552f511d8d1f405a"
PINNED_NAR_HASH = "sha256-uPdgkgNV4nOKeGRH2Ucy0XlR0pVgfxvi7w55GfBVo3A="
PINNED_NODE = "nix-snapshotter_2"
PINNED_NAME = "fabro-sandbox-pinned"
CONTROLS = (
    "flake.lock.renamed",
    "flake.lock.follows",
)
INVALID_CASES = (
    (
        "flake.lock.unpinned",
        "the pinned wrapper rejects an unpinned node with the named message",
        "fabro-sandbox-pinned: the node 'nix-snapshotter_2' resolved from "
        "flake.lock root.inputs.nix-snapshotter is unpinned",
    ),
    (
        "flake.lock.missing",
        "the pinned wrapper rejects a lock without the root edge with the named message",
        "fabro-sandbox-pinned: flake.lock has no root.inputs.nix-snapshotter edge",
    ),
    (
        "flake.lock.dangling",
        "the pinned wrapper rejects a dangling root edge with the named message",
        "fabro-sandbox-pinned: flake.lock root.inputs.nix-snapshotter edge is dangling",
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


def fixture_lock(area_root, name):
    return os.path.join(area_root, "tests", "sandbox", "fixtures", name)


def build_expression(area_root, lock_name):
    check_path = os.path.join(area_root, "scripts", "fabro-sandbox-pinned.nix")
    lock_file = fixture_lock(area_root, lock_name)
    return """
let
  lib = { assertMsg = cond: msg: if cond then true else throw msg; };
  pkgs = {
    inherit lib;
    runCommand = name: env: text: {
      inherit name env text;
      passthru = env.passthru or { };
    };
  };
in
import %s {
  inherit pkgs;
  lockFile = %s;
}
""" % (
        nix_string(check_path),
        nix_string(lock_file),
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


def run_eval(nix_bin, expression, env, work_dir, timeout):
    argv = [
        nix_bin,
        "--eval",
        "--strict",
        "--json",
        "--store",
        "dummy://",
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
            raise EvalAppFailure("cannot start nix-instantiate %r: %s" % (nix_bin, error))
        try:
            status = process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
            raise EvalAppFailure(
                "nix-instantiate evaluation timed out after %g seconds" % timeout
            )
        if status < 0:
            raise EvalAppFailure(
                "nix-instantiate evaluation was terminated by signal %d" % (-status)
            )
        return status, read_tail(stdout_file), read_tail(stderr_file)


def excerpt(text, limit=2000):
    text = text.strip()
    if len(text) > limit:
        return "..." + text[-limit:]
    return text


def evaluate_control(args, env, work_dir, lock_name):
    status, stdout, stderr = run_eval(
        args.nix_bin,
        build_expression(args.area_root, lock_name),
        env,
        work_dir,
        args.timeout,
    )
    if status != 0:
        raise EvalAppFailure(
            "control fixture %s failed with status %d: %s"
            % (lock_name, status, excerpt(stderr) or "no stderr")
        )
    try:
        rendered = json.loads(stdout)
    except ValueError as error:
        raise EvalAppFailure(
            "control fixture %s did not return JSON (%s): %s"
            % (lock_name, error, excerpt(stdout) or "no stdout")
        )
    if not isinstance(rendered, dict):
        raise EvalAppFailure("control fixture %s result is not a JSON object" % lock_name)
    if rendered.get("name") != PINNED_NAME:
        raise EvalAppFailure(
            "control fixture %s rendered an unexpected derivation name: %s"
            % (lock_name, excerpt(str(rendered.get("name"))))
        )
    passthru = rendered.get("passthru")
    if not isinstance(passthru, dict) or passthru.get("node") != PINNED_NODE:
        raise EvalAppFailure(
            "control fixture %s rendered an unexpected wrapper node" % lock_name
        )
    env_attrs = rendered.get("env")
    if not isinstance(env_attrs, dict):
        raise EvalAppFailure("control fixture %s rendered no environment" % lock_name)
    if env_attrs.get("rev") != PINNED_REV:
        raise EvalAppFailure(
            "control fixture %s rendered an unexpected locked revision" % lock_name
        )
    if env_attrs.get("narHash") != PINNED_NAR_HASH:
        raise EvalAppFailure(
            "control fixture %s rendered an unexpected locked narHash" % lock_name
        )


def find_diagnostic(stderr, required_fragment):
    for line in stderr.splitlines():
        if required_fragment in line:
            return line
    return ""


def validate_invalid(lock_name, required_fragment, stderr):
    if required_fragment not in stderr:
        raise EvalAppFailure(
            "missing required diagnostic fragment for %s: %s"
            % (lock_name, required_fragment)
        )
    unrelated = [
        pattern.pattern
        for pattern in UNRELATED_REGEXES
        if pattern.search(stderr)
    ]
    if unrelated:
        raise EvalAppFailure(
            "unrelated evaluator failure appeared for %s: %s"
            % (lock_name, ", ".join(unrelated))
        )
    diagnostic = find_diagnostic(stderr, required_fragment)
    if diagnostic == "":
        raise EvalAppFailure(
            "missing required diagnostic line for %s with %r"
            % (lock_name, required_fragment)
        )
    return diagnostic


def collect_observations(args):
    for lock_name in CONTROLS:
        path = fixture_lock(args.area_root, lock_name)
        if not os.path.isfile(path):
            raise EvalAppFailure("missing locked fixture %s" % path)
    for lock_name, _case, _fragment in INVALID_CASES:
        path = fixture_lock(args.area_root, lock_name)
        if not os.path.isfile(path):
            raise EvalAppFailure("missing locked fixture %s" % path)
    observations = []
    with tempfile.TemporaryDirectory(prefix="nixtest-eval-sandbox-pin-") as work_dir:
        env = evaluation_environment(work_dir)
        for lock_name in CONTROLS:
            evaluate_control(args, env, work_dir, lock_name)
        for lock_name, case, required_fragment in INVALID_CASES:
            status, stdout, stderr = run_eval(
                args.nix_bin,
                build_expression(args.area_root, lock_name),
                env,
                work_dir,
                args.timeout,
            )
            if status == 0:
                raise EvalAppFailure(
                    "invalid fixture %s evaluated successfully; expected its named diagnostic"
                    % lock_name
                )
            diagnostic = validate_invalid(lock_name, required_fragment, stderr)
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
        description="Evaluate the fixed pinned sandbox wrapper lock fixtures."
    )
    parser.add_argument(
        "--area-root",
        default=os.environ.get("NIXTEST_AREA_ROOT"),
        help="Fabro VM area root containing the pin script and fixtures",
    )
    parser.add_argument(
        "--nix-bin",
        default=os.environ.get("NIXTEST_NIX_INSTANTIATE_BIN") or "nix-instantiate",
        help="nix-instantiate executable used for the probe",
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
        print("nixtest-eval-sandbox-pin: %s" % error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
