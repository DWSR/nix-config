"""Scan a metadata-only systemd/SOPS inventory for direct secret-path uses.

The inventory is produced by
``checks/integration/systemd-credentials/inventory.nix``. This module never
reads credential files, unit derivations, or runtime configuration: it only
looks at the declarative strings in that JSON document.
"""

from __future__ import annotations

import json
import posixpath
import re
from collections import Counter

SOPS_ROOTS = (
    "/run/secrets",
    "/run/secrets.d",
    "/run/secrets-for-users",
    "/run/secrets-for-users.d",
)

IGNORED_DIRECTIVE_KEYS = frozenset(
    {
        "description",
        "documentation",
        "inaccessiblepaths",
    }
)

SCRIPT_FIELDS = (
    "script",
    "preStart",
    "postStart",
    "reload",
    "preStop",
    "postStop",
)

# Literal absolute path tokens. The character class stops at whitespace,
# quotes, colons (BindReadOnlyPaths), equals, and shell punctuation, so common
# forms such as --flag=/path or EnvironmentFile=-/path keep the path intact.
_PATH_RE = re.compile(
    r"(?<![A-Za-z0-9._+@%])/[A-Za-z0-9._+@%=-]+(?:/[A-Za-z0-9._+@%=-]*)*"
)

_BASELINE_KEYS = frozenset(
    {"host", "manager", "unit", "field", "path", "count", "note"}
)
_WILDCARD_CHARS = frozenset("*?[]")


class BaselineError(ValueError):
    """The baseline file is malformed, duplicated, or uses wildcards."""


def normalize_path(path):
    """Return a normalized absolute path, or None for a non-path."""
    if not isinstance(path, str) or not path.startswith("/"):
        return None
    normalized = posixpath.normpath(path)
    if not normalized.startswith("/"):
        return None
    if normalized.startswith("//"):
        normalized = "/" + normalized.lstrip("/")
    return normalized


def path_under(path, root):
    """True when path is root or a descendant of root."""
    root = root.rstrip("/") or "/"
    return path == root or path.startswith(root + "/")


def sops_paths(host):
    """Every declared SOPS path plus the reserved SOPS roots for a host."""
    paths = set(SOPS_ROOTS)
    sops = host.get("sops") or {}
    for group in ("secrets", "templates"):
        for item in sops.get(group) or []:
            path = normalize_path(item.get("path"))
            if path is not None:
                paths.add(path)
    return paths


def extract_paths(text):
    """Extract normalized literal absolute paths from declarative text."""
    if not isinstance(text, str):
        return []
    found = []
    for match in _PATH_RE.finditer(text):
        path = normalize_path(match.group(0))
        if path is not None:
            found.append(path)
    return found


def _strip_shell_comment(line):
    """Drop a shell comment that starts at a token boundary outside quotes."""
    in_single = False
    in_double = False
    escaped = False
    for index, char in enumerate(line):
        if escaped:
            escaped = False
            continue
        if char == "\\" and not in_single:
            escaped = True
            continue
        if char == "'" and not in_double:
            in_single = not in_single
        elif char == '"' and not in_single:
            in_double = not in_double
        elif char == "#" and not in_single and not in_double:
            if index == 0 or line[index - 1].isspace():
                return line[:index]
    return line


def _strip_shell_comments(text):
    return "\n".join(
        _strip_shell_comment(line)
        for line in text.splitlines()
        if not line.lstrip().startswith("#")
    )


def iter_directives(text):
    """Yield (section, key, value) with comments and continuations handled."""
    if not isinstance(text, str):
        return
    section = ""
    pending = None
    for raw_line in text.splitlines():
        line = raw_line.rstrip("\r")
        if pending is not None:
            line = pending + " " + line.strip()
            pending = None
        stripped = line.strip()
        if not stripped:
            continue
        if stripped[0] in "#;":
            pending = None
            continue
        if stripped.endswith("\\"):
            pending = stripped[:-1].rstrip()
            continue
        if stripped.startswith("[") and stripped.endswith("]"):
            section = stripped[1:-1].strip()
            continue
        if "=" not in stripped:
            continue
        key, value = stripped.split("=", 1)
        key = key.strip()
        if key:
            yield section, key, value.strip()


def _load_credential_exemptions(value):
    """Paths in the file-source operand of a valid LoadCredential=ID:/path."""
    parts = value.strip().split(":", 1)
    if len(parts) != 2:
        return set()
    credential_id, source = parts[0].strip(), parts[1].strip()
    if not credential_id or credential_id.startswith("/"):
        return set()
    source = source.strip("\"'")
    path = normalize_path(source)
    return {path} if path is not None else set()


def _record(counts, host, manager, unit, field, path, allowed):
    if any(path_under(path, root) for root in allowed):
        counts[(host, manager, unit, field, path)] += 1


def scan_unit_text(text, host, manager, unit, allowed, counts):
    for section, key, value in iter_directives(text):
        lowered = key.lower()
        if lowered in IGNORED_DIRECTIVE_KEYS or lowered.startswith("x-"):
            continue
        candidates = extract_paths(value)
        if lowered == "loadcredential":
            exemptions = _load_credential_exemptions(value)
            candidates = [
                candidate
                for candidate in candidates
                if not any(path_under(candidate, exempt) for exempt in exemptions)
            ]
        field = "%s.%s" % (section, key) if section else key
        for path in candidates:
            _record(counts, host, manager, unit, field, path, allowed)


def scan_script_text(text, host, manager, unit, field, allowed, counts):
    for path in extract_paths(_strip_shell_comments(text)):
        _record(counts, host, manager, unit, field, path, allowed)


def scan_inventory(inventory):
    """Return a Counter keyed by (host, manager, unit, field, path)."""
    counts = Counter()
    allowed_by_host = {
        host.get("host"): sops_paths(host) for host in inventory.get("hosts") or []
    }
    for host_entry in inventory.get("hosts") or []:
        host = host_entry.get("host")
        allowed = allowed_by_host[host]
        managers = host_entry.get("managers") or {}
        for manager, manager_entry in managers.items():
            for unit in manager_entry.get("units") or []:
                scan_unit_text(
                    unit.get("text"), host, manager, unit.get("unit"), allowed, counts
                )
            for script in manager_entry.get("scripts") or []:
                scan_script_text(
                    script.get("text"),
                    host,
                    manager,
                    script.get("unit"),
                    script.get("field"),
                    allowed,
                    counts,
                )
        for projection in host_entry.get("projections") or []:
            scan_script_text(
                projection.get("text"),
                host,
                "system",
                projection.get("unit"),
                projection.get("field"),
                allowed,
                counts,
            )
    return counts


def _validate_entry(entry, index):
    if not isinstance(entry, dict):
        raise BaselineError("baseline entry %d is not an object" % index)
    unknown = set(entry) - _BASELINE_KEYS
    if unknown:
        raise BaselineError(
            "baseline entry %d has unknown key(s): %s"
            % (index, ", ".join(sorted(unknown)))
        )
    missing = {"host", "manager", "unit", "field", "path", "count"} - set(entry)
    if missing:
        raise BaselineError(
            "baseline entry %d is missing key(s): %s"
            % (index, ", ".join(sorted(missing)))
        )
    for name in ("host", "manager", "unit", "field", "path"):
        value = entry[name]
        if not isinstance(value, str) or not value:
            raise BaselineError(
                "baseline entry %d has an empty or non-string %s" % (index, name)
            )
        wildcard = sorted(set(value) & _WILDCARD_CHARS)
        if wildcard:
            raise BaselineError(
                "baseline entry %d uses wildcard character(s) %s in %s"
                % (index, "".join(wildcard), name)
            )
    if entry["manager"] not in ("system", "user"):
        raise BaselineError(
            "baseline entry %d has unsupported manager %r" % (index, entry["manager"])
        )
    path = entry["path"]
    if normalize_path(path) != path:
        raise BaselineError(
            "baseline entry %d path is not normalized: %r" % (index, path)
        )
    count = entry["count"]
    if isinstance(count, bool) or not isinstance(count, int) or count < 1:
        raise BaselineError(
            "baseline entry %d count must be a positive integer" % index
        )
    if "note" in entry and not isinstance(entry["note"], str):
        raise BaselineError("baseline entry %d note must be a string" % index)


def load_baseline(path):
    """Load and validate a baseline, returning key -> count."""
    with open(path, encoding="utf-8") as handle:
        document = json.load(handle)
    if not isinstance(document, dict):
        raise BaselineError("baseline must be a JSON object")
    if document.get("schema") not in (None, 1):
        raise BaselineError("unsupported baseline schema")
    entries = document.get("entries")
    if not isinstance(entries, list):
        raise BaselineError("baseline must contain an entries array")
    baseline = {}
    for index, entry in enumerate(entries):
        _validate_entry(entry, index)
        key = (
            entry["host"],
            entry["manager"],
            entry["unit"],
            entry["field"],
            entry["path"],
        )
        if key in baseline:
            raise BaselineError(
                "duplicate baseline entry %d for %s/%s/%s/%s/%s" % (index, *key)
            )
        baseline[key] = entry["count"]
    return baseline


def compare(baseline, actual):
    """Return sorted diagnostics for new, increased, or stale baseline entries."""
    diagnostics = []
    for key in sorted(set(actual) - set(baseline)):
        host, manager, unit, field, path = key
        diagnostics.append(
            {
                "kind": "new",
                "host": host,
                "manager": manager,
                "unit": unit,
                "field": field,
                "path": path,
                "expected": 0,
                "actual": actual[key],
            }
        )
    for key in sorted(baseline):
        host, manager, unit, field, path = key
        expected = baseline[key]
        actual_count = actual.get(key, 0)
        if actual_count == expected:
            continue
        diagnostics.append(
            {
                "kind": "stale" if actual_count < expected else "increased",
                "host": host,
                "manager": manager,
                "unit": unit,
                "field": field,
                "path": path,
                "expected": expected,
                "actual": actual_count,
            }
        )
    return sorted(
        diagnostics,
        key=lambda item: (
            item["host"],
            item["unit"],
            item["field"],
            item["path"],
            item["kind"],
        ),
    )


def format_diagnostics(diagnostics):
    """One diagnostic per line, never including the full unit or script text."""
    lines = []
    for item in diagnostics:
        lines.append(
            "%(host)s %(manager)s %(unit)s %(field)s %(path)s: %(kind)s "
            "(expected %(expected)d, found %(actual)d)" % item
        )
    return lines
