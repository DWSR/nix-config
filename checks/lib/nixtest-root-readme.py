#!/usr/bin/env python3
"""Evaluate the documented Linux builder sync invocation.

The secrets runbook documents the builder sync as a `nix shell --impure
--expr '...' -c linux-builder-sync-from-1password` invocation because the flake
does not register that command as an app. This companion app parses that exact
invocation out of the runbook's `## Linux builder host store` section, checks
the documented wiring against the checked-in script, and then evaluates the
documented expression's `meta.mainProgram` with normal store access.

It never activates a host, reads a secret value, updates a lock, or runs a
nested build: only `.meta.mainProgram` is forced. Spawn errors, timeouts,
signals, missing invocations, unexpected output, and unrelated Nix/store/
daemon diagnostics are failures, not silent passes.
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
SECTION_MARKER = "\n## Linux builder host store"
NEXT_SECTION_MARKER = "\n## "
README_PATH = "secrets/README.md"
SCRIPT_PATH = "flakes/builders/scripts/linux-builder-sync-from-1password.nix"
PROGRAM = "linux-builder-sync-from-1password"
SUITE = "root/linux-builder"
CASE = "the documented builder sync command resolves to the checked-in script"
INVOCATION = re.compile(
    r"nix shell --impure --expr '(?P<expression>.*?)'\s*\\\s*\n\s*-c (?P<program>\S+)",
    re.DOTALL,
)
FORBIDDEN_NIX_RUN = re.compile(
    r"nix run ['\"]?\.#linux-builder-sync-from-1password"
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


class ReadmeFailure(Exception):
    """A reported failure that should not include a traceback."""


def required_environment(name):
    value = os.environ.get(name)
    if not value:
        raise ReadmeFailure("missing required environment variable %s" % name)
    return value


def read_text(path, label):
    try:
        with open(path, "r", encoding="utf-8") as handle:
            return handle.read()
    except OSError as error:
        raise ReadmeFailure("cannot read %s at %s: %s" % (label, path, error))


def linux_builder_section(readme):
    start = readme.find(SECTION_MARKER)
    if start == -1:
        raise ReadmeFailure(
            "secrets/README.md must contain a '## Linux builder host store' section"
        )
    section_start = start + 1
    end = readme.find(NEXT_SECTION_MARKER, section_start + len(SECTION_MARKER))
    return readme[section_start:] if end == -1 else readme[section_start:end]


def builder_sync_invocation(section):
    match = INVOCATION.search(section)
    if match is None:
        raise ReadmeFailure(
            "the Linux builder runbook must document the sync command as a "
            "`nix shell --impure --expr` invocation ending in `-c <program>`"
        )
    return {
        "expression": match.group("expression").strip(),
        "program": match.group("program"),
    }


def validate_invocation(invocation, readme, script):
    program = invocation["program"]
    expression = invocation["expression"]
    if program != PROGRAM:
        raise ReadmeFailure(
            "the documented command runs %r, expected %r" % (program, PROGRAM)
        )
    if SCRIPT_PATH not in expression:
        raise ReadmeFailure(
            "the documented expression must import the checked-in script %s"
            % SCRIPT_PATH
        )
    if "builtins.getFlake" not in expression:
        raise ReadmeFailure(
            "the documented expression must resolve the flake inputs with builtins.getFlake"
        )
    if "allowUnfree = true" not in expression:
        raise ReadmeFailure(
            "the documented expression needs allowUnfree = true for the _1password-cli runtime input"
        )
    if FORBIDDEN_NIX_RUN.search(readme):
        raise ReadmeFailure(
            "the flake does not register a linux-builder-sync-from-1password app; "
            "the runbook must not document `nix run` for it"
        )
    if re.search(r'name\s*=\s*"linux-builder-sync-from-1password";', script) is None:
        raise ReadmeFailure(
            "flakes/builders/scripts/linux-builder-sync-from-1password.nix must "
            "produce linux-builder-sync-from-1password"
        )


def load_document(repo):
    readme = read_text(os.path.join(repo, README_PATH), "the secrets runbook")
    script = read_text(os.path.join(repo, SCRIPT_PATH), "the builder sync script")
    return readme, script


def static_metadata(readme, script):
    section = linux_builder_section(readme)
    invocation = builder_sync_invocation(section)
    validate_invocation(invocation, readme, script)
    return {"section": section, "invocation": invocation}


def evaluation_expression(expression):
    return "(%s).meta.mainProgram" % expression


def run_nix(nix_bin, expression, repo, timeout):
    argv = [
        nix_bin,
        "eval",
        "--raw",
        "--impure",
        "--no-write-lock-file",
        "--extra-experimental-features",
        "nix-command flakes",
        "--expr",
        evaluation_expression(expression),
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
            raise ReadmeFailure("cannot start nix %r: %s" % (nix_bin, error))
        try:
            status = process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
            raise ReadmeFailure("nix evaluation timed out after %g seconds" % timeout)
        if status < 0:
            raise ReadmeFailure("nix evaluation was terminated by signal %d" % (-status))
        return status, read_tail(stdout_file), read_tail(stderr_file)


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


def validate_result(program, status, stdout, stderr):
    if status != 0:
        unrelated = [
            pattern.pattern for pattern in UNRELATED_REGEXES if pattern.search(stderr)
        ]
        if unrelated:
            raise ReadmeFailure(
                "the documented expression hit an unrelated Nix/store/daemon error: %s\nstderr:\n%s"
                % (", ".join(unrelated), excerpt(stderr) or "no stderr")
            )
        raise ReadmeFailure(
            "the documented expression failed with status %d\nstderr:\n%s"
            % (status, excerpt(stderr) or "no stderr")
        )
    resolved = stdout.strip()
    if resolved != program:
        raise ReadmeFailure(
            "the documented expression resolved meta.mainProgram to %r, expected %r"
            % (resolved, program)
        )
    return resolved


def collect_observations(repo, nix_bin, timeout):
    readme, script = load_document(repo)
    metadata = static_metadata(readme, script)
    invocation = metadata["invocation"]
    status, stdout, stderr = run_nix(nix_bin, invocation["expression"], repo, timeout)
    resolved = validate_result(invocation["program"], status, stdout, stderr)
    return [
        {
            "suite": SUITE,
            "case": CASE,
            "actual": {
                "program": invocation["program"],
                "metaMainProgram": resolved,
                "expression": invocation["expression"],
                "script": SCRIPT_PATH,
                "readme": README_PATH,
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
        raise ReadmeFailure("cannot write observation %s: %s" % (output, error))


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
        raise ReadmeFailure("NIXTEST_TIMEOUT is not a number: %r" % raw)


def parse_args(argv):
    parser = argparse.ArgumentParser(
        description="Evaluate the documented Linux builder sync expression."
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
        except ReadmeFailure as error:
            parser.error(str(error))
    if args.timeout <= 0:
        parser.error("--timeout must be positive")
    return args


def main(argv=None):
    args = parse_args(argv)
    repo = os.path.abspath(args.repo)
    try:
        if not os.path.isfile(os.path.join(repo, "flake.nix")):
            raise ReadmeFailure(
                "%s is not a nix-config checkout (missing flake.nix); run from the repository root"
                % repo
            )
        observations = collect_observations(repo, args.nix, args.timeout)
        write_observation(observations, args.output)
    except ReadmeFailure as error:
        remove_output(args.output)
        print("nixtest-eval-root-linux-builder-readme: %s" % error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
