#!/usr/bin/env python3
"""Reusable invocation probe for the private iii sandbox engine.

The probe is the single call path shared by the disposable `iii-podman-sandbox`
fixture and the later public-RPC scenarios. It forwards a function path and a
JSON payload to the pinned `iii call` CLI, prints a successful contract result
as compact JSON, and turns the CLI's `invocation_failed` envelope into the
sandbox error code. `--expect-error CODE` makes a named sandbox error a passing
probe, which is how the fixture proves the router answers `S301` before the
adapter connects.

Exit status: 0 for a success or the expected sandbox error, 1 for an
unexpected sandbox error, and 2 for a transport, CLI, or parse failure.
"""

import argparse
import json
import os
import subprocess
import sys


class ProbeError(Exception):
    """A probe failure that is not a sandbox contract error."""


class UnexpectedSandboxError(ProbeError):
    """The engine answered with a sandbox error the probe did not expect."""


def envelope_json(text):
    """Return the first JSON object embedded in CLI diagnostics."""
    start = text.find("{")
    if start < 0:
        raise ProbeError(text.strip() or "the iii CLI produced no diagnostics")
    try:
        return json.loads(text[start:])
    except json.JSONDecodeError as error:
        raise ProbeError("the iii CLI produced malformed diagnostics: %s" % error)


def sandbox_error(stderr):
    """Return the sandbox error detail from an `iii call` failure."""
    envelope = envelope_json(stderr)
    message = envelope.get("message")
    detail = envelope
    if isinstance(message, str):
        nested = message.find("{")
        if nested >= 0:
            try:
                candidate = json.loads(message[nested:])
            except json.JSONDecodeError:
                candidate = None
            if isinstance(candidate, dict):
                detail = candidate
    code = detail.get("code") or envelope.get("code")
    if not isinstance(code, str) or not code:
        raise ProbeError("the iii CLI failure carries no sandbox error code")
    return code, detail


def run_call(args):
    payload = args.payload
    try:
        json.loads(payload)
    except json.JSONDecodeError as error:
        raise ProbeError("--json is not valid JSON: %s" % error)

    command = [
        args.iii_bin,
        "call",
        args.function,
        "--json",
        payload,
        "--engine",
        args.engine,
        "--namespace",
        args.namespace,
        "--timeout-ms",
        str(args.timeout_ms),
    ]
    timeout = max(1.0, (args.timeout_ms + 5000) / 1000.0)
    try:
        result = subprocess.run(
            command,
            capture_output=True,
            text=True,
            timeout=timeout,
        )
    except FileNotFoundError:
        raise ProbeError("the iii CLI is missing: %s" % args.iii_bin)
    except subprocess.TimeoutExpired:
        raise ProbeError(
            "the iii CLI did not answer %s within %d ms"
            % (args.function, args.timeout_ms + 5000)
        )

    if result.returncode == 0:
        try:
            value = json.loads(result.stdout)
        except json.JSONDecodeError as error:
            raise ProbeError(
                "the iii CLI returned non-JSON for %s: %s (%s)"
                % (args.function, error, result.stdout.strip())
            )
        print(json.dumps(value, sort_keys=True, separators=(",", ":")))
        return 0

    code, detail = sandbox_error(result.stderr)
    if args.expect_error is None:
        raise ProbeError(
            "call %s failed with %s: %s"
            % (args.function, code, json.dumps(detail, sort_keys=True))
        )
    if code != args.expect_error:
        raise UnexpectedSandboxError(
            "call %s failed with %s, expected %s: %s"
            % (
                args.function,
                code,
                args.expect_error,
                json.dumps(detail, sort_keys=True),
            )
        )
    print(code)
    return 0


def build_parser():
    parser = argparse.ArgumentParser(
        prog="probe.py",
        description="Invoke a public iii sandbox function through the pinned CLI.",
    )
    commands = parser.add_subparsers(dest="command", required=True)
    call = commands.add_parser("call", help="Call one function on the private engine.")
    call.add_argument("function", help="Public function path, e.g. sandbox::catalog::list")
    call.add_argument(
        "--json",
        dest="payload",
        default="{}",
        help="JSON object sent as the request payload (default: {})",
    )
    call.add_argument("--engine", required=True, help="Engine WebSocket URL, ws://host:port")
    call.add_argument(
        "--namespace",
        default="default",
        help="Namespace that owns the public function (default: default)",
    )
    call.add_argument("--timeout-ms", type=int, default=30000, help="CLI result timeout")
    call.add_argument(
        "--iii-bin",
        default=os.environ.get("III_BIN", "iii"),
        help="Path to the pinned iii CLI (default: $III_BIN or iii)",
    )
    call.add_argument(
        "--expect-error",
        metavar="CODE",
        help="Accept the named sandbox error code instead of failing",
    )
    call.set_defaults(handler=run_call)
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)
    try:
        return args.handler(args)
    except UnexpectedSandboxError as error:
        print("probe.py: %s" % error, file=sys.stderr)
        return 1
    except ProbeError as error:
        print("probe.py: %s" % error, file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
