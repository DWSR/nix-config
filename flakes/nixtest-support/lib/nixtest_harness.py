#!/usr/bin/env python3
"""Shared standard-library harness for Nixtest evaluator companion apps.

Root and area companion apps differ only in the fixture expression they
evaluate and the diagnostic they claim. Everything else -- the clean evaluator
environment, bounded stream capture, timeout and signal handling, observation
writing, and the common CLI flags -- lives here so every owner keeps the same
failure semantics without carrying a private copy.
"""

import json
import os
import subprocess
import sys
import tempfile

DEFAULT_TIMEOUT_SECONDS = 300.0
MAX_STREAM_CHARS = 65536


class EvalFailure(Exception):
    """A reported failure that should not include a traceback."""


def nix_string(value):
    return json.dumps(value, ensure_ascii=True)


def excerpt(text, limit=2000):
    text = text.strip()
    if len(text) > limit:
        return "..." + text[-limit:]
    return text


def read_tail(handle, limit=MAX_STREAM_CHARS):
    handle.seek(0, os.SEEK_END)
    size = handle.tell()
    handle.seek(max(0, size - limit))
    return handle.read().decode("utf-8", "replace")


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


def remove_output(output):
    if output is None:
        return
    try:
        os.remove(output)
    except OSError:
        pass


def write_observation(observations, output):
    payload = json.dumps(observations, ensure_ascii=True) + "\n"
    if output is None:
        sys.stdout.write(payload)
        return
    try:
        with open(output, "w", encoding="utf-8") as handle:
            handle.write(payload)
    except OSError as error:
        raise EvalFailure("cannot write observation %s: %s" % (output, error))


def default_timeout(default=DEFAULT_TIMEOUT_SECONDS):
    raw = os.environ.get("NIXTEST_TIMEOUT")
    if raw is None:
        return default
    try:
        return float(raw)
    except ValueError:
        raise EvalFailure("NIXTEST_TIMEOUT is not a number: %r" % raw)


def default_offline():
    raw = os.environ.get("NIXTEST_NIX_OFFLINE")
    if raw is None:
        return False
    return raw.strip().lower() in ("1", "true", "yes")


def matched_patterns(regexes, stderr):
    return [pattern.pattern for pattern in regexes if pattern.search(stderr)]


def add_common_arguments(
    parser, default_timeout_seconds=DEFAULT_TIMEOUT_SECONDS, offline=False
):
    parser.add_argument(
        "--timeout",
        type=float,
        default=None,
        help="evaluation timeout in seconds (default: %g)" % default_timeout_seconds,
    )
    if offline:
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


def resolve_timeout(parser, args, default_timeout_seconds=DEFAULT_TIMEOUT_SECONDS):
    if args.timeout is None:
        try:
            args.timeout = default_timeout(default_timeout_seconds)
        except EvalFailure as error:
            parser.error(str(error))
    if args.timeout <= 0:
        parser.error("--timeout must be positive")
    return args


def run_process(argv, cwd, env, timeout, label="nix", max_stream_chars=MAX_STREAM_CHARS):
    with tempfile.TemporaryFile() as stdout_file, tempfile.TemporaryFile() as stderr_file:
        try:
            process = subprocess.Popen(
                argv,
                cwd=cwd,
                env=env,
                stdin=subprocess.DEVNULL,
                stdout=stdout_file,
                stderr=stderr_file,
            )
        except OSError as error:
            raise EvalFailure("cannot start %s %r: %s" % (label, argv[0], error))
        try:
            status = process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
            raise EvalFailure("%s evaluation timed out after %g seconds" % (label, timeout))
        if status < 0:
            raise EvalFailure(
                "%s evaluation was terminated by signal %d" % (label, -status)
            )
        return (
            status,
            read_tail(stdout_file, max_stream_chars),
            read_tail(stderr_file, max_stream_chars),
        )
