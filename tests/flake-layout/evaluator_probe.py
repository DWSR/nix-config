#!/usr/bin/env python3
"""Probe relative flake locks with a disposable stock-Nix evaluator.

The probe builds a throwaway Git fixture with a root flake (path:./flakes/a)
and a sibling area edge (path:../b), locks it with the supplied stock Nix
binary, then checks strict effective-lock equality, stale and truncated
captures, and a tracked source-only edit. Every Nix invocation uses a temporary
store, HOME, and configuration, so the host store, profile, and daemon are
untouched.

    python3 tests/flake-layout/evaluator_probe.py --nix /path/to/stock/nix

Exit codes are 0 for a pass, 1 for a failed case, and 2 when the native ARM
Linux runner or the stock evaluator is unavailable. A blocked run is never a
pass.
"""

import argparse
import hashlib
import json
import os
import pathlib
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import zlib

SCHEMA_VERSION = 1
MINIMUM_STOCK_NIX = (2, 26)
DEFAULT_RUNNER_LABEL = "ubuntu-24.04-arm"
DEFAULT_RUNNER_SYSTEM = "aarch64-linux"
NIX_TIMEOUT = 120
BASELINE_VALUE = "baseline\n"
EDITED_VALUE = "edited\n"
FIXTURE = pathlib.Path(__file__).resolve().parent / "fixtures" / "evaluator"


def blocker(identifier, kind, reason, command="", systems=()):
    return dict(id=identifier, kind=kind, reason=reason, command=command,
                systems=list(systems))


def parse_nix_version(text):
    match = re.search(
        r"^nix \((?P<variant>[^)]+)\) (?P<version>\d+\.\d+\.\d+)",
        text, re.MULTILINE)
    if not match:
        return None
    release = tuple(int(part) for part in match.group("version").split("."))
    variant = match.group("variant")
    return dict(variant=variant, version=match.group("version"),
                release=release, stock=variant == "Nix")


def gate_failure(identifier, reason):
    return dict(ok=False,
                blocker=blocker(identifier, "stock-nix", reason, "nix --version"))


def stock_nix_gate(text):
    info = parse_nix_version(text)
    if info is None:
        return gate_failure("stock-nix-unrecognized",
                            "nix --version did not identify a Nix or Lix release")
    if not info["stock"]:
        return gate_failure("stock-nix-not-stock",
                            "evaluator is %s, not stock Nix" % info["variant"])
    if info["release"] < MINIMUM_STOCK_NIX:
        return gate_failure("stock-nix-too-old",
                            "stock Nix %s is older than 2.26" % info["version"])
    return dict(ok=True, info=info)


def detect_system(machine, os_name):
    machine, os_name = machine.lower(), os_name.lower()
    architecture = {"arm64": "aarch64", "aarch64": "aarch64",
                    "x86_64": "x86_64", "amd64": "x86_64"}.get(machine, machine)
    return "%s-%s" % (architecture, os_name)


def runner_report(system, machine, runner_label=DEFAULT_RUNNER_LABEL,
                  runner_system=DEFAULT_RUNNER_SYSTEM):
    native = system == runner_system
    entry = None
    if not native:
        entry = blocker(
            "native-arm-linux-runner", "native-runner",
            "native ARM Linux evidence requires %s (%s); current platform is %s"
            % (runner_label, runner_system, system),
            "run tests/flake-layout/evaluator_probe.py on %s" % runner_label,
            (runner_system,))
    return dict(currentSystem=system, machine=machine,
                designatedRunner=runner_label, designatedSystem=runner_system,
                designatedShell="native %s shell" % runner_system,
                native=native, status="available" if native else "blocked",
                blocker=entry)


def canonical_json(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"))


def locks_equal(effective, stored):
    return canonical_json(effective) == canonical_json(stored)


def edge_errors(lock, expected):
    nodes = lock.get("nodes", {}) if isinstance(lock, dict) else {}
    errors = []
    for name, (path, parents) in expected.items():
        node = nodes.get(name)
        if not isinstance(node, dict):
            errors.append("missing %s node" % name)
            continue
        locked = node.get("locked", {})
        if locked.get("type") != "path":
            errors.append("%s is not a path edge" % name)
        if locked.get("path") != path:
            errors.append("%s path is %r, expected %r"
                          % (name, locked.get("path"), path))
        if node.get("parent") != parents:
            errors.append("%s parent is %r, expected %r"
                          % (name, node.get("parent"), parents))
    return nodes, errors


def root_lock_shape_errors(lock):
    nodes, errors = edge_errors(lock, {
        "a": ("./flakes/a", []), "b": ("../b", ["a"])})
    if nodes.get("root", {}).get("inputs", {}).get("a") != "a":
        errors.append("root does not map input a")
    if nodes.get("a", {}).get("inputs", {}).get("b") != "b":
        errors.append("area a does not map sibling b")
    return errors


def area_lock_shape_errors(lock):
    nodes, errors = edge_errors(lock, {"b": ("../b", [])})
    if nodes.get("root", {}).get("inputs", {}).get("b") != "b":
        errors.append("area root does not map sibling b")
    return errors


def stale_lock_detected(result, stored):
    if result["returncode"] is None:
        return False, "metadata did not complete"
    if result["returncode"] != 0:
        return True, "metadata rejected the lock file"
    if "not writing modified lock file" in result["stderr"]:
        return True, "metadata reported an out-of-date lock file"
    try:
        metadata = json.loads(result["stdout"])
    except json.JSONDecodeError:
        return True, "metadata did not return JSON"
    if not locks_equal(metadata.get("locks"), stored):
        return True, "effective lock differs from stored lock"
    return False, "effective lock matches stored lock"


def overall_status(cases, blockers):
    if any(case["status"] == "fail" for case in cases):
        return "fail"
    return "blocked" if blockers else "pass"


def sha256_file(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run_process(args, cwd, env, timeout=NIX_TIMEOUT):
    try:
        result = subprocess.run(
            [str(part) for part in args], cwd=str(cwd), env=env,
            capture_output=True, text=True, timeout=timeout)
    except (OSError, subprocess.TimeoutExpired) as error:
        return dict(returncode=None, stdout="", stderr=str(error))
    return dict(returncode=result.returncode, stdout=result.stdout,
                stderr=result.stderr)


def nix_env(base):
    home, conf, tmp = base / "home", base / "nix-conf", base / "tmp"
    for path in (home, conf, tmp):
        path.mkdir(parents=True, exist_ok=True)
    return dict(
        os.environ, HOME=str(home), NIX_CONF_DIR=str(conf),
        NIX_USER_CONF_FILES="", TMPDIR=str(tmp),
        XDG_CACHE_HOME=str(home / ".cache"),
        NIX_CONFIG="experimental-features = nix-command flakes\n"
                   "substituters =\nmax-jobs = 0\n")


def nix_run(nix, store, env, cwd, args):
    return run_process([nix, "--store", store] + list(args), cwd, env)


def run_lock(nix, store, env, cwd, target):
    return nix_run(nix, store, env, cwd, ["flake", "lock", "--offline", target])


def run_metadata(nix, store, env, cwd, target):
    return nix_run(nix, store, env, cwd, [
        "flake", "metadata", "--json", "--no-update-lock-file",
        "--no-write-lock-file", "--offline", target])


def run_eval(nix, store, env, cwd, target, attribute="value"):
    return nix_run(nix, store, env, cwd, [
        "eval", "--json", "--no-update-lock-file", "--no-write-lock-file",
        "--offline", "%s#%s" % (target, attribute)])


def error_text(result, limit=300):
    text = (result["stderr"] or result["stdout"]).strip().replace("\n", " ")
    return text[:limit] + "..." if len(text) > limit else text


def make_case(identifier, problems, message, **detail):
    problems = [problem for problem in problems if problem]
    case = dict(id=identifier, status="fail" if problems else "pass",
                message="; ".join(problems) if problems else message)
    case.update(detail)
    return case


def parse_json_output(result):
    try:
        return json.loads(result["stdout"])
    except (TypeError, json.JSONDecodeError):
        return None


def check_clean_context(name, nix, store, env, cwd, target, lock_path,
                        shape_check, expected):
    stored = json.loads(lock_path.read_text())
    shape_errors = shape_check(stored)
    before = sha256_file(lock_path)
    metadata = run_metadata(nix, store, env, cwd, target)
    effective = parse_json_output(metadata)
    if effective is not None:
        effective = effective.get("locks")
    evaluation = run_eval(nix, store, env, cwd, target)
    value = parse_json_output(evaluation)
    after = sha256_file(lock_path)

    problems = list(shape_errors)
    if metadata["returncode"] != 0:
        problems.append("metadata failed: %s" % error_text(metadata))
    elif not locks_equal(effective, stored):
        problems.append("effective lock differs from stored lock")
    if "not writing modified lock file" in metadata["stderr"]:
        problems.append("metadata reported an out-of-date lock")
    if evaluation["returncode"] != 0:
        problems.append("evaluation failed: %s" % error_text(evaluation))
    elif value != expected:
        problems.append("value %r does not match %r" % (value, expected))
    if "is dirty" in metadata["stderr"] or "is dirty" in evaluation["stderr"]:
        problems.append("capture is not clean")
    if before != after:
        problems.append("lock file changed during evaluation")

    return make_case(
        name, problems,
        "relative edges resolve and the effective lock matches the stored graph",
        lock=str(lock_path),
        effectiveLockMatches=metadata["returncode"] == 0
        and locks_equal(effective, stored),
        lockUnchanged=before == after, value=value)


def check_stale_context(name, nix, store, env, cwd, target, lock_path, mutate):
    stored = json.loads(lock_path.read_text())
    mutate(stored)
    lock_path.write_text(json.dumps(stored, indent=2) + "\n")
    mutated = json.loads(lock_path.read_text())
    before = sha256_file(lock_path)
    metadata = run_metadata(nix, store, env, cwd, target)
    detected, reason = stale_lock_detected(metadata, mutated)
    after = sha256_file(lock_path)

    problems = []
    if not detected:
        problems.append("stale lock was accepted: %s" % reason)
    if before != after:
        problems.append("stale check rewrote the lock file")
    return make_case(
        name, problems, "stale lock rejected: %s" % reason,
        lock=str(lock_path), detected=detected, lockUnchanged=before == after)


def check_truncated_capture(name, nix, store, env, cwd, target):
    evaluation = run_eval(nix, store, env, cwd, target)
    stderr = evaluation["stderr"]
    rejected = (isinstance(evaluation["returncode"], int)
                and evaluation["returncode"] != 0
                and ("b/flake.nix" in stderr or "does not exist" in stderr
                     or "forbidden" in stderr))
    problems = [] if rejected else [
        "truncated capture evaluated or failed without naming the sibling: %s"
        % error_text(evaluation)]
    return make_case(name, problems,
                     "truncated capture cannot resolve the sibling",
                     target=target, rejected=rejected)


def check_tracked_edit(name, nix, store, env, checkout, root_lock, area_lock):
    before = (sha256_file(root_lock), sha256_file(area_lock))
    first = run_eval(nix, store, env, checkout, ".")
    value_before = parse_json_output(first)
    (checkout / "flakes" / "b" / "value.txt").write_text(EDITED_VALUE)
    second = run_eval(nix, store, env, checkout, ".")
    value_after = parse_json_output(second)
    after = (sha256_file(root_lock), sha256_file(area_lock))

    problems = []
    if first["returncode"] != 0:
        problems.append("baseline evaluation failed: %s" % error_text(first))
    elif value_before != BASELINE_VALUE:
        problems.append("baseline value %r does not match" % (value_before,))
    if second["returncode"] != 0:
        problems.append("edited evaluation failed: %s" % error_text(second))
    elif value_after != EDITED_VALUE:
        problems.append("edited value %r does not match" % (value_after,))
    if before != after:
        problems.append("source edit rewrote a lock file")
    return make_case(
        name, problems,
        "tracked source edit changes evaluation without a lock rewrite",
        valueBefore=value_before, valueAfter=value_after,
        lockUnchanged=before == after)


def write_git_object(git_dir, kind, data):
    raw = kind.encode() + b" " + str(len(data)).encode() + b"\0" + data
    identifier = hashlib.sha1(raw).hexdigest()
    directory = git_dir / "objects" / identifier[:2]
    directory.mkdir(exist_ok=True)
    (directory / identifier[2:]).write_bytes(zlib.compress(raw))
    return identifier


def write_git_tree(git_dir, files):
    direct, directories = [], {}
    for path, identifier in files.items():
        parts = path.split("/")
        if len(parts) == 1:
            direct.append(("100644", parts[0], identifier))
        else:
            directories.setdefault(parts[0], {})["/".join(parts[1:])] = identifier
    entries = list(direct)
    for name, children in directories.items():
        entries.append(("40000", name, write_git_tree(git_dir, children)))
    entries.sort(key=lambda entry: entry[1] + ("/" if entry[0] == "40000" else ""))
    data = b"".join(
        mode.encode() + b" " + name.encode() + b"\0" + bytes.fromhex(identifier)
        for mode, name, identifier in entries)
    return write_git_object(git_dir, "tree", data)


def write_git_index(git_dir, files):
    body = b""
    for path in sorted(files):
        encoded = path.encode()
        entry = ((0).to_bytes(4, "big") * 6
                 + int("100644", 8).to_bytes(4, "big")
                 + (0).to_bytes(4, "big") * 3
                 + bytes.fromhex(files[path])
                 + len(encoded).to_bytes(2, "big") + encoded)
        body += entry + b"\0" * (8 - len(entry) % 8)
    data = (b"DIRC" + (2).to_bytes(4, "big")
            + len(files).to_bytes(4, "big") + body)
    (git_dir / "index").write_bytes(data + hashlib.sha1(data).digest())


def write_git_repository(root, timestamp=1700000000):
    git_dir = root / ".git"
    if git_dir.exists():
        shutil.rmtree(git_dir)
    (git_dir / "objects").mkdir(parents=True)
    (git_dir / "refs" / "heads").mkdir(parents=True)
    (git_dir / "HEAD").write_text("ref: refs/heads/main\n")
    (git_dir / "config").write_text(
        "[core]\n\trepositoryformatversion = 0\n\tfilemode = true\n\tbare = false\n")
    files = {}
    for path in sorted(root.rglob("*")):
        relative = path.relative_to(root)
        if ".git" not in relative.parts and path.is_file():
            files[relative.as_posix()] = write_git_object(
                git_dir, "blob", path.read_bytes())
    tree = write_git_tree(git_dir, files)
    identity = b"Probe <probe@example.com>"
    stamp = str(timestamp).encode()
    commit = write_git_object(
        git_dir, "commit",
        b"tree " + tree.encode() + b"\nauthor " + identity + b" " + stamp
        + b" +0000\ncommitter " + identity + b" " + stamp
        + b" +0000\n\nfixture baseline\n")
    (git_dir / "refs" / "heads" / "main").write_text(commit + "\n")
    write_git_index(git_dir, files)
    return commit


def copy_capture(source, destination):
    shutil.copytree(source, destination, ignore=shutil.ignore_patterns(".git"))


def resolve_nix(nix_path):
    if nix_path:
        return pathlib.Path(nix_path)
    candidate = os.environ.get("STOCK_NIX") or os.environ.get("NIX_STOCK_BIN")
    if candidate:
        return pathlib.Path(candidate)
    found = shutil.which("nix")
    return pathlib.Path(found) if found else None


def stock_nix_report(nix_path, env):
    if nix_path is None:
        return None, [blocker(
            "stock-nix-unavailable", "stock-nix",
            "no stock Nix binary was supplied or found on PATH",
            "python3 tests/flake-layout/evaluator_probe.py --nix <stock-nix>")]
    path = pathlib.Path(nix_path)
    if not path.is_file() or not os.access(str(path), os.X_OK):
        return dict(path=str(path)), [blocker(
            "stock-nix-unavailable", "stock-nix",
            "stock Nix binary is missing or not executable: %s" % path,
            "%s --version" % path)]
    result = run_process([path, "--version"], path.parent, env, timeout=30)
    gate = stock_nix_gate(result["stdout"])
    info = gate.get("info") or {}
    report = dict(path=str(path), version=info.get("version"),
                  variant=info.get("variant"), stock=bool(info.get("stock")),
                  supported=gate["ok"])
    if not gate["ok"]:
        gate["blocker"]["command"] = "%s --version" % path
        return report, [gate["blocker"]]
    return report, []


def remove_workdir(path):
    for root, directories, files in os.walk(path):
        for name in directories + files:
            target = os.path.join(root, name)
            if not os.path.islink(target):
                os.chmod(target, 0o700)
    os.chmod(path, 0o700)
    shutil.rmtree(path)


def finish(report):
    report["failures"] = ["%s: %s" % (case["id"], case["message"])
                          for case in report["cases"]
                          if case["status"] == "fail"]
    report["status"] = overall_status(report["cases"], report["blockers"])
    return report


def run_probe(nix_path=None, runner_label=DEFAULT_RUNNER_LABEL,
              runner_system=DEFAULT_RUNNER_SYSTEM, keep=False):
    machine, os_name = platform.machine(), platform.system()
    system = detect_system(machine, os_name)
    runner = runner_report(system, machine, runner_label, runner_system)
    report = dict(
        schemaVersion=SCHEMA_VERSION, status="blocked",
        platform=dict(system=system, machine=machine, os=os_name),
        stockNix=None, runner=runner, cases=[], blockers=[], failures=[],
        workdir=None)
    if runner["blocker"]:
        report["blockers"].append(runner["blocker"])
    base = pathlib.Path(tempfile.mkdtemp(prefix="flake-layout-probe-")).resolve()
    report["workdir"] = str(base) if keep else None
    try:
        env = nix_env(base)
        stock, stock_blockers = stock_nix_report(resolve_nix(nix_path), env)
        report["stockNix"] = stock
        report["blockers"].extend(stock_blockers)
        if stock_blockers:
            return finish(report)

        store, checkout = str(base / "store"), base / "checkout"
        shutil.copytree(FIXTURE, checkout)
        for target in (".", "path:%s?dir=flakes/a" % checkout):
            result = run_lock(resolve_nix(nix_path), store, env, checkout, target)
            if result["returncode"] != 0:
                report["blockers"].append(blocker(
                    "fixture-setup", "probe",
                    "lock generation for %s failed: %s"
                    % (target, error_text(result)),
                    "python3 tests/flake-layout/evaluator_probe.py --nix <stock-nix>"))
                return finish(report)

        nix = resolve_nix(nix_path)
        write_git_repository(checkout)
        cases = report["cases"]
        cases.append(check_clean_context(
            "clean-capture-root", nix, store, env, checkout, ".",
            checkout / "flake.lock", root_lock_shape_errors, BASELINE_VALUE))

        capture = base / "capture"
        copy_capture(checkout, capture)
        cases.append(check_clean_context(
            "clean-capture-area", nix, store, env, base,
            "path:%s?dir=flakes/a" % capture,
            capture / "flakes" / "a" / "flake.lock",
            area_lock_shape_errors, BASELINE_VALUE))

        stale_root = base / "stale-root"
        copy_capture(capture, stale_root)
        cases.append(check_stale_context(
            "stale-lock-root", nix, store, env, stale_root, ".",
            stale_root / "flake.lock",
            lambda lock: (lock["nodes"].pop("a", None),
                          lock["nodes"]["root"]["inputs"].pop("a", None))))

        stale_area = base / "stale-area"
        copy_capture(capture, stale_area)
        cases.append(check_stale_context(
            "stale-lock-area", nix, store, env, base,
            "path:%s?dir=flakes/a" % stale_area,
            stale_area / "flakes" / "a" / "flake.lock",
            lambda lock: (lock["nodes"].pop("b", None),
                          lock["nodes"]["root"]["inputs"].pop("b", None))))

        truncated = base / "truncated"
        (truncated / "flakes").mkdir(parents=True)
        shutil.copytree(capture / "flakes" / "a", truncated / "flakes" / "a")
        cases.append(check_truncated_capture(
            "truncated-capture-rejected", nix, store, env, base,
            "path:%s/flakes/a" % truncated))

        edit = base / "edit"
        shutil.copytree(checkout, edit)
        cases.append(check_tracked_edit(
            "tracked-source-edit", nix, store, env, edit,
            edit / "flake.lock", edit / "flakes" / "a" / "flake.lock"))
        return finish(report)
    finally:
        if not keep:
            remove_workdir(base)


def render(report):
    stock = report.get("stockNix") or {}
    runner = report["runner"]
    lines = [
        "flake-layout evaluator probe: %s" % report["status"].upper(),
        "  stock nix: %s (%s)" % (stock.get("path") or "unavailable",
                                 stock.get("version") or "-"),
        "  platform: %s (%s/%s)" % (
            report["platform"]["system"], report["platform"]["machine"],
            report["platform"]["os"]),
        "  pilot runner: %s (%s): %s" % (
            runner["designatedRunner"], runner["designatedSystem"],
            runner["status"]),
    ]
    lines.extend("  %s %s: %s" % (case["status"].upper(), case["id"],
                                  case["message"])
                 for case in report["cases"])
    lines.extend("  BLOCKED %s: %s" % (entry["id"], entry["reason"])
                 for entry in report["blockers"])
    if report["status"] == "pass":
        lines.append("  all evaluator cases passed on the native ARM Linux runner")
    elif report["status"] == "blocked":
        lines.append("  blocked, not passed")
    else:
        lines.append("  one or more evaluator cases failed")
    return "\n".join(lines)


def error_report(error, runner_label):
    machine, os_name = platform.machine(), platform.system()
    system = detect_system(machine, os_name)
    return dict(
        schemaVersion=SCHEMA_VERSION, status="blocked",
        platform=dict(system=system, machine=machine, os=os_name),
        stockNix=None,
        runner=runner_report(system, machine, runner_label),
        cases=[], blockers=[blocker(
            "probe-error", "probe", "probe failed unexpectedly: %s" % error,
            "python3 tests/flake-layout/evaluator_probe.py --nix <stock-nix>")],
        failures=[], workdir=None)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--nix", help="path to a stock Nix binary "
        "(default: STOCK_NIX, NIX_STOCK_BIN, or PATH)")
    parser.add_argument("--runner-label", default=DEFAULT_RUNNER_LABEL)
    parser.add_argument("--json", action="store_true", help="print the JSON report")
    parser.add_argument("--report", help="write the JSON report to this path")
    parser.add_argument("--keep", action="store_true",
                        help="keep the disposable work directory")
    args = parser.parse_args(argv)
    try:
        report = run_probe(args.nix, runner_label=args.runner_label,
                           keep=args.keep)
    except Exception as error:  # never report a pass after an unexpected failure
        report = error_report(error, args.runner_label)
    if args.report:
        pathlib.Path(args.report).write_text(
            json.dumps(report, indent=2, sort_keys=True) + "\n")
    if args.json:
        print(json.dumps(report, indent=2, sort_keys=True))
    else:
        print(render(report))
    return {"pass": 0, "fail": 1, "blocked": 2}[report["status"]]


if __name__ == "__main__":
    sys.exit(main())
