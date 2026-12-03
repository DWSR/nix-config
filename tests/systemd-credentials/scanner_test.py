#!/usr/bin/env python3
"""Fixture tests for the systemd SOPS-path scanner and baseline comparison."""

import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import scanner


def make_inventory(
    host="fixture",
    secrets=None,
    templates=None,
    units=None,
    scripts=None,
    user_units=None,
    user_scripts=None,
    projections=None,
):
    return {
        "schema": 1,
        "hosts": [
            {
                "host": host,
                "sops": {
                    "secrets": [
                        {"name": name, "path": path}
                        for name, path in (secrets or {}).items()
                    ],
                    "templates": [
                        {"name": name, "path": path}
                        for name, path in (templates or {}).items()
                    ],
                },
                "managers": {
                    "system": {
                        "units": [
                            {"unit": name, "text": text}
                            for name, text in (units or [])
                        ],
                        "scripts": [
                            {"unit": name, "field": field, "text": text}
                            for name, field, text in (scripts or [])
                        ],
                    },
                    "user": {
                        "units": [
                            {"unit": name, "text": text}
                            for name, text in (user_units or [])
                        ],
                        "scripts": [
                            {"unit": name, "field": field, "text": text}
                            for name, field, text in (user_scripts or [])
                        ],
                    },
                },
                "projections": [
                    {"unit": unit, "field": field, "text": text}
                    for unit, field, text in (projections or [])
                ],
            }
        ],
    }


def findings(inventory):
    return dict(scanner.scan_inventory(inventory))


def key(host, manager, unit, field, path):
    return (host, manager, unit, field, path)


class ScannerTests(unittest.TestCase):
    def test_literal_and_optional_environment_file(self):
        inventory = make_inventory(
            units=[
                (
                    "app.service",
                    "[Service]\nEnvironmentFile=-/run/secrets/example/key\n"
                    "EnvironmentFile=-/run/secrets-backup/example/key\n",
                )
            ]
        )
        self.assertEqual(
            findings(inventory),
            {
                key(
                    "fixture",
                    "system",
                    "app.service",
                    "Service.EnvironmentFile",
                    "/run/secrets/example/key",
                ): 1
            },
        )

    def test_custom_aliased_path(self):
        inventory = make_inventory(
            secrets={"fixture-secret": "/srv/fixture/secret"},
            units=[
                (
                    "app.service",
                    "[Service]\nEnvironment=FIXTURE=/srv/fixture/secret\n",
                )
            ],
        )
        self.assertEqual(
            findings(inventory),
            {
                key(
                    "fixture",
                    "system",
                    "app.service",
                    "Service.Environment",
                    "/srv/fixture/secret",
                ): 1
            },
        )

    def test_rendered_template_and_root_descendant(self):
        inventory = make_inventory(
            templates={"fixture-env": "/run/secrets/rendered/fixture-env"},
            units=[
                (
                    "app.service",
                    "[Service]\nEnvironmentFile=/run/secrets/rendered/fixture-env\n",
                ),
                (
                    "other.service",
                    "[Service]\nEnvironmentFile=/run/secrets/undeclared\n",
                ),
            ],
        )
        self.assertEqual(
            findings(inventory),
            {
                key(
                    "fixture",
                    "system",
                    "app.service",
                    "Service.EnvironmentFile",
                    "/run/secrets/rendered/fixture-env",
                ): 1,
                key(
                    "fixture",
                    "system",
                    "other.service",
                    "Service.EnvironmentFile",
                    "/run/secrets/undeclared",
                ): 1,
            },
        )

    def test_lifecycle_script_read(self):
        inventory = make_inventory(
            secrets={"fixture-secret": "/run/secrets/fixture-secret"},
            scripts=[
                (
                    "app.service",
                    "preStart",
                    "install -m 0600 /run/secrets/fixture-secret /tmp/secret\n",
                )
            ],
        )
        self.assertEqual(
            findings(inventory),
            {
                key(
                    "fixture",
                    "system",
                    "app.service",
                    "preStart",
                    "/run/secrets/fixture-secret",
                ): 1
            },
        )

    def test_valid_load_credential_operand_passes(self):
        inventory = make_inventory(
            secrets={"fixture-secret": "/run/secrets/fixture-secret"},
            units=[
                (
                    "app.service",
                    "[Service]\n"
                    "LoadCredential=fixture-secret:/run/secrets/fixture-secret\n",
                )
            ],
        )
        self.assertEqual(findings(inventory), {})

    def test_direct_read_beside_valid_load_credential_fails(self):
        inventory = make_inventory(
            secrets={"fixture-secret": "/run/secrets/fixture-secret"},
            units=[
                (
                    "app.service",
                    "[Service]\n"
                    "LoadCredential=fixture-secret:/run/secrets/fixture-secret\n"
                    "ExecStart=/bin/sh -c 'cat /run/secrets/fixture-secret'\n",
                )
            ],
        )
        self.assertEqual(
            findings(inventory),
            {
                key(
                    "fixture",
                    "system",
                    "app.service",
                    "Service.ExecStart",
                    "/run/secrets/fixture-secret",
                ): 1
            },
        )

    def test_comments_metadata_and_deny_rules_ignored(self):
        inventory = make_inventory(
            secrets={"fixture-secret": "/run/secrets/fixture-secret"},
            units=[
                (
                    "app.service",
                    "[Unit]\n"
                    "# EnvironmentFile=/run/secrets/fixture-secret\n"
                    "Description=mentions /run/secrets/fixture-secret in prose\n"
                    "Documentation=https://example.invalid/run/secrets/fixture-secret\n"
                    "[Service]\n"
                    "InaccessiblePaths=/run/secrets/fixture-secret\n",
                )
            ],
            scripts=[
                (
                    "app.service",
                    "script",
                    "# see /run/secrets/fixture-secret\n"
                    "echo ok\n",
                )
            ],
        )
        self.assertEqual(findings(inventory), {})

    def test_flag_and_bind_mount_forms(self):
        inventory = make_inventory(
            secrets={"fixture-secret": "/run/secrets/fixture-secret"},
            units=[
                (
                    "app.service",
                    "[Service]\n"
                    "ExecStart=/bin/example --token=/run/secrets/fixture-secret\n"
                    "BindReadOnlyPaths=/run/secrets/fixture-secret:/target/secret\n",
                )
            ],
        )
        self.assertEqual(
            findings(inventory),
            {
                key(
                    "fixture",
                    "system",
                    "app.service",
                    "Service.ExecStart",
                    "/run/secrets/fixture-secret",
                ): 1,
                key(
                    "fixture",
                    "system",
                    "app.service",
                    "Service.BindReadOnlyPaths",
                    "/run/secrets/fixture-secret",
                ): 1,
            },
        )

    def test_repeated_assignments_and_continuation(self):
        inventory = make_inventory(
            secrets={"fixture-secret": "/run/secrets/fixture-secret"},
            units=[
                (
                    "app.service",
                    "[Service]\n"
                    "EnvironmentFile=/run/secrets/fixture-secret\n"
                    "EnvironmentFile=/run/secrets/fixture-secret\n"
                    "ExecStart=/bin/example \\\n"
                    "  --token /run/secrets/fixture-secret\n",
                )
            ],
        )
        self.assertEqual(
            findings(inventory),
            {
                key(
                    "fixture",
                    "system",
                    "app.service",
                    "Service.EnvironmentFile",
                    "/run/secrets/fixture-secret",
                ): 2,
                key(
                    "fixture",
                    "system",
                    "app.service",
                    "Service.ExecStart",
                    "/run/secrets/fixture-secret",
                ): 1,
            },
        )

    def test_user_unit_and_projection(self):
        inventory = make_inventory(
            secrets={"fixture-secret": "/run/secrets/fixture-secret"},
            user_units=[
                (
                    "user.service",
                    "[Service]\nExecStart=/bin/example /run/secrets/fixture-secret\n",
                )
            ],
            projections=[
                (
                    "nix-daemon.service",
                    "nix.buildMachines.sshKey",
                    "/run/secrets/fixture-secret",
                )
            ],
        )
        self.assertEqual(
            findings(inventory),
            {
                key(
                    "fixture",
                    "user",
                    "user.service",
                    "Service.ExecStart",
                    "/run/secrets/fixture-secret",
                ): 1,
                key(
                    "fixture",
                    "system",
                    "nix-daemon.service",
                    "nix.buildMachines.sshKey",
                    "/run/secrets/fixture-secret",
                ): 1,
            },
        )

    def test_lookalike_paths_pass(self):
        inventory = make_inventory(
            units=[
                (
                    "app.service",
                    "[Service]\n"
                    "Environment=A=/run/secrets-backup/key\n"
                    "Environment=B=/run/secrets.d-backup/key\n"
                    "Environment=C=/run/secrets-for-users-other/key\n",
                )
            ]
        )
        self.assertEqual(findings(inventory), {})

    def test_extra_occurrence_in_baselined_field_fails(self):
        inventory = make_inventory(
            secrets={"fixture-secret": "/run/secrets/fixture-secret"},
            units=[
                (
                    "app.service",
                    "[Service]\n"
                    "EnvironmentFile=/run/secrets/fixture-secret\n"
                    "EnvironmentFile=/run/secrets/fixture-secret\n",
                )
            ],
        )
        baseline = {
            key(
                "fixture",
                "system",
                "app.service",
                "Service.EnvironmentFile",
                "/run/secrets/fixture-secret",
            ): 1
        }
        diagnostics = scanner.compare(baseline, scanner.scan_inventory(inventory))
        self.assertEqual(len(diagnostics), 1)
        self.assertEqual(diagnostics[0]["kind"], "increased")
        self.assertEqual(diagnostics[0]["expected"], 1)
        self.assertEqual(diagnostics[0]["actual"], 2)

    def test_removed_occurrence_makes_entry_stale(self):
        inventory = make_inventory()
        baseline = {
            key(
                "fixture",
                "system",
                "app.service",
                "Service.EnvironmentFile",
                "/run/secrets/fixture-secret",
            ): 1
        }
        diagnostics = scanner.compare(baseline, scanner.scan_inventory(inventory))
        self.assertEqual(len(diagnostics), 1)
        self.assertEqual(diagnostics[0]["kind"], "stale")
        self.assertEqual(diagnostics[0]["expected"], 1)
        self.assertEqual(diagnostics[0]["actual"], 0)

    def test_new_finding_fails(self):
        inventory = make_inventory(
            units=[
                (
                    "app.service",
                    "[Service]\nEnvironmentFile=/run/secrets/fixture-secret\n",
                )
            ]
        )
        diagnostics = scanner.compare({}, scanner.scan_inventory(inventory))
        self.assertEqual(len(diagnostics), 1)
        self.assertEqual(diagnostics[0]["kind"], "new")
        self.assertEqual(diagnostics[0]["expected"], 0)
        self.assertEqual(diagnostics[0]["actual"], 1)

    def test_baseline_rejects_duplicates(self):
        entry = {
            "host": "fixture",
            "manager": "system",
            "unit": "app.service",
            "field": "Service.EnvironmentFile",
            "path": "/run/secrets/fixture-secret",
            "count": 1,
        }
        with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as handle:
            json.dump({"schema": 1, "entries": [entry, entry]}, handle)
            name = handle.name
        try:
            with self.assertRaises(scanner.BaselineError):
                scanner.load_baseline(name)
        finally:
            os.unlink(name)

    def test_baseline_rejects_wildcards_and_malformed_entries(self):
        cases = [
            {
                "host": "fixture",
                "manager": "system",
                "unit": "app.service",
                "field": "Service.EnvironmentFile",
                "path": "/run/secrets/*",
                "count": 1,
            },
            {
                "host": "fixture",
                "manager": "system",
                "unit": "app.service",
                "field": "Service.EnvironmentFile",
                "path": "/run/secrets/fixture-secret",
                "count": 0,
            },
            {
                "host": "fixture",
                "manager": "system",
                "unit": "app.service",
                "field": "Service.EnvironmentFile",
                "path": "/run/secrets/fixture-secret",
                "count": 1,
                "exempt": True,
            },
            {
                "host": "fixture",
                "manager": "system",
                "unit": "app.service",
                "field": "Service.EnvironmentFile",
                "path": "/run/secrets/../secrets/fixture-secret",
                "count": 1,
            },
        ]
        for entry in cases:
            with self.subTest(entry=entry):
                with tempfile.NamedTemporaryFile(
                    "w", suffix=".json", delete=False
                ) as handle:
                    json.dump({"schema": 1, "entries": [entry]}, handle)
                    name = handle.name
                try:
                    with self.assertRaises(scanner.BaselineError):
                        scanner.load_baseline(name)
                finally:
                    os.unlink(name)


if __name__ == "__main__":
    unittest.main()
