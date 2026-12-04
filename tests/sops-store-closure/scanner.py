#!/usr/bin/env python3
"""Metadata-only scanner for SOPS ciphertext references at boot or activation."""

from __future__ import annotations

import json
import posixpath
import re

_STORE_ROOT_RE = re.compile(r"^/nix/store/[A-Za-z0-9+._?=-]{32}-[^/]+$")
_PATH_RE = re.compile(
    r"(?<![A-Za-z0-9._+@%])/[A-Za-z0-9._+@%?=-]+(?:/[A-Za-z0-9._+@%?=-]*)*"
)
_COMMENT_PUNCTUATION = ".,;"


def normalize_path(path):
    if not isinstance(path, str) or not path.startswith("/"):
        return None
    normalized = posixpath.normpath(path)
    if not normalized.startswith("/"):
        return None
    if normalized.startswith("//"):
        normalized = "/" + normalized.lstrip("/")
    return normalized


def store_root(path):
    normalized = normalize_path(path)
    if normalized is None:
        return None
    parts = normalized.split("/")
    if len(parts) < 4:
        return None
    root = "/".join(parts[:4])
    return root if _STORE_ROOT_RE.match(root) else None


def path_under(path, root):
    root = root.rstrip("/") or "/"
    return path == root or path.startswith(root + "/")


def extract_store_paths(text):
    if not isinstance(text, str):
        return []
    found = []
    for match in _PATH_RE.finditer(text):
        token = match.group(0).rstrip(_COMMENT_PUNCTUATION)
        path = normalize_path(token)
        if path is None or not path.startswith("/nix/store/"):
            continue
        if path not in found:
            found.append(path)
    return found


def _strip_shell_comment(line):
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


def strip_shell_comments(text):
    return "\n".join(
        _strip_shell_comment(line)
        for line in text.splitlines()
        if not line.lstrip().startswith("#")
    )


def _context(value):
    return set(value or [])


def _diagnostic(kind, host, field, path, missing, message):
    return {
        "kind": kind,
        "host": host,
        "field": field,
        "path": path,
        "missing": sorted(set(missing)),
        "message": message,
    }


def _check_manifest_coverage(host_name, manifests, sops_files):
    diagnostics = []
    for kind in ("main", "users"):
        manifest = manifests.get(kind)
        if not manifest:
            continue
        text = manifest.get("text") or ""
        manifest_context = _context(manifest.get("context"))
        field = "system.build.sops-nix-%s-manifest.text" % kind
        for entry in sops_files:
            if bool(entry.get("neededForUsers")) != (kind == "users"):
                continue
            path = normalize_path(entry.get("path"))
            if path is None:
                continue
            if path not in text:
                diagnostics.append(
                    _diagnostic(
                        "sops-file",
                        host_name,
                        field,
                        path,
                        [path],
                        "manifest does not name the effective SOPS file",
                    )
                )
                continue
            entry_context = _context(entry.get("context"))
            if not entry_context or not entry_context & manifest_context:
                diagnostics.append(
                    _diagnostic(
                        "sops-file",
                        host_name,
                        field,
                        path,
                        entry_context or [path],
                        "manifest does not reference the SOPS file store object",
                    )
                )
    return diagnostics


def _check_artifact(host_name, manifests, sops_files, artifact):
    diagnostics = []
    field = artifact.get("field") or ""
    text = artifact.get("text") or ""
    if "manifest" not in field:
        text = strip_shell_comments(text)
    context = _context(artifact.get("context"))

    for kind in artifact.get("manifests") or []:
        manifest = manifests.get(kind)
        if not manifest:
            diagnostics.append(
                _diagnostic(
                    "manifest",
                    host_name,
                    field,
                    None,
                    ["%s manifest" % kind],
                    "installer has no active manifest",
                )
            )
            continue
        manifest_path = normalize_path(manifest.get("path"))
        manifest_context = _context(manifest.get("pathContext"))
        referenced = (manifest_path is not None and manifest_path in text) or bool(
            manifest_context & context
        )
        if not referenced:
            diagnostics.append(
                _diagnostic(
                    "manifest",
                    host_name,
                    field,
                    manifest.get("path"),
                    manifest_context or [manifest.get("path")],
                    "installer does not reference its manifest",
                )
            )

    for path in extract_store_paths(text):
        matches = []
        for entry in sops_files:
            entry_path = normalize_path(entry.get("path"))
            if entry_path is not None and path_under(path, entry_path):
                matches.append(entry)
        raw_source_path = "/secrets/" in path
        if not matches and not raw_source_path:
            continue
        required = set()
        root = store_root(path)
        if root is not None:
            required.add(root)
        for entry in matches:
            required.update(_context(entry.get("context")))
        if not required or required & context:
            continue
        diagnostics.append(
            _diagnostic(
                "ciphertext",
                host_name,
                field,
                path,
                required - context,
                "literal ciphertext path is not retained by this artifact",
            )
        )
    return diagnostics


def scan_host(host):
    host_name = host.get("host") or "?"
    manifests = host.get("manifests") or {}
    sops_files = host.get("sopsFiles") or []
    diagnostics = _check_manifest_coverage(host_name, manifests, sops_files)
    for artifact in host.get("artifacts") or []:
        diagnostics.extend(
            _check_artifact(host_name, manifests, sops_files, artifact)
        )
    return diagnostics


def scan_inventory(inventory):
    diagnostics = []
    for host in inventory.get("hosts") or []:
        diagnostics.extend(scan_host(host))
    return sorted(
        diagnostics,
        key=lambda item: (
            item["host"],
            item["field"],
            item["kind"],
            item["path"] or "",
            item["missing"],
        ),
    )


def format_diagnostic(item):
    missing = ", ".join(item["missing"]) or "(none)"
    if item["kind"] == "manifest":
        return "%(host)s %(field)s: %(message)s (%(path)s; missing %(missing)s)" % dict(
            item, missing=missing
        )
    return "%(host)s %(field)s: %(message)s at %(path)s; missing %(missing)s" % dict(
        item, missing=missing
    )


def load_inventory(path):
    with open(path, encoding="utf-8") as handle:
        return json.load(handle)
