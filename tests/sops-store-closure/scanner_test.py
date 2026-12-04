#!/usr/bin/env python3
"""Fixture tests for the SOPS store-closure scanner."""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import scanner


def store(name, hash_char="a"):
    return "/nix/store/%s-%s" % (hash_char * 32, name)


def manifest(path, text="", context=None, path_context=None):
    return {
        "path": path,
        "pathContext": [path_context or (path + ".drv")],
        "text": text,
        "context": list(context or []),
    }


def artifact(field, text, context=None, manifests=None):
    return {
        "field": field,
        "text": text,
        "context": list(context or []),
        "manifests": list(manifests or []),
    }


def host(name="fixture", main=None, users=None, sops_files=None, artifacts=None):
    return {
        "host": name,
        "manifests": {"main": main, "users": users},
        "sopsFiles": list(sops_files or []),
        "artifacts": list(artifacts or []),
    }


def inventory(*hosts):
    return {"schema": 1, "hosts": list(hosts)}


def keys(diagnostics):
    return [
        (item["host"], item["field"], item["kind"], item["path"], item["missing"])
        for item in diagnostics
    ]


class StoreClosureScannerTests(unittest.TestCase):
    def setUp(self):
        self.copied = store("remote-builder.yaml", "a")
        self.source = store("source", "b")
        self.source_file = self.source + "/secrets/remote-builder.yaml"
        self.unrelated = store("hello", "c")
        self.manifest_path = store("manifest.json", "d")
        self.manifest_context = self.manifest_path + ".drv"
        self.sops_file = {
            "name": "demo",
            "neededForUsers": False,
            "path": self.copied,
            "context": [self.copied],
        }
        self.main = manifest(
            self.manifest_path,
            text=self.copied,
            context=[self.copied],
            path_context=self.manifest_context,
        )

    def assert_findings(self, data, expected):
        self.assertEqual(keys(scanner.scan_inventory(data)), expected)

    def test_copied_file_with_manifest_and_installer_passes(self):
        data = inventory(
            host(
                main=self.main,
                sops_files=[self.sops_file],
                artifacts=[
                    artifact(
                        "system.build.sops-nix-manifest.text",
                        self.copied,
                        [self.copied],
                    ),
                    artifact(
                        "systemd.services.sops-install-secrets.preStart",
                        "test -s %s" % self.copied,
                        [self.copied],
                    ),
                    artifact(
                        "systemd.services.sops-install-secrets.serviceConfig.ExecStart",
                        "installer %s %s" % (self.manifest_path, self.copied),
                        [self.manifest_context, self.copied],
                        ["main"],
                    ),
                ],
            )
        )
        self.assert_findings(data, [])

    def test_ciphertext_dependency_matching(self):
        field = "systemd.services.sops-install-secrets.preStart"
        cases = [
            (
                "to-string source path",
                self.source_file,
                [self.unrelated],
                [(self.source_file, [self.source])],
            ),
            (
                "unrelated context",
                self.copied,
                [self.unrelated],
                [(self.copied, [self.copied])],
            ),
            ("source context", self.source_file, [self.source], []),
            ("copied context", self.copied, [self.copied], []),
            (
                "runtime paths",
                "cat /run/secrets/demo /var/lib/sops-nix/key.txt %s"
                % (store("sops-install-secrets", "f") + "/bin/sops-install-secrets"),
                [],
                [],
            ),
        ]
        for label, text, context, expected in cases:
            with self.subTest(label=label):
                data = inventory(
                    host(
                        main=self.main,
                        sops_files=[self.sops_file],
                        artifacts=[artifact(field, "test -s %s" % text, context)],
                    )
                )
                self.assert_findings(
                    data,
                    [("fixture", field, "ciphertext", path, missing) for path, missing in expected],
                )

    def test_contextual_to_file_fallback_passes(self):
        fallback = store("unprovisioned-secrets.yaml", "e")
        sops_file = dict(self.sops_file, path=fallback, context=[fallback])
        data = inventory(
            host(
                main=manifest(
                    self.manifest_path,
                    text=fallback,
                    context=[fallback],
                    path_context=self.manifest_context,
                ),
                sops_files=[sops_file],
                artifacts=[
                    artifact(
                        "systemd.services.sops-install-secrets.preStart",
                        "test -s %s" % fallback,
                        [fallback],
                    )
                ],
            )
        )
        self.assert_findings(data, [])

    def test_installer_must_reference_its_manifest(self):
        data = inventory(
            host(
                main=self.main,
                sops_files=[self.sops_file],
                artifacts=[
                    artifact(
                        "systemd.services.sops-install-secrets.serviceConfig.ExecStart",
                        "installer %s" % self.copied,
                        [self.copied],
                        ["main"],
                    )
                ],
            )
        )
        self.assert_findings(
            data,
            [
                (
                    "fixture",
                    "systemd.services.sops-install-secrets.serviceConfig.ExecStart",
                    "manifest",
                    self.manifest_path,
                    [self.manifest_context],
                )
            ],
        )

    def test_per_secret_override_needs_its_own_dependency(self):
        override = store("override.yaml", "e")
        main = manifest(
            self.manifest_path,
            text=self.copied + " " + override,
            context=[self.copied, override],
            path_context=self.manifest_context,
        )
        data = inventory(
            host(
                main=main,
                sops_files=[
                    self.sops_file,
                    {
                        "name": "override",
                        "neededForUsers": False,
                        "path": override,
                        "context": [override],
                    },
                ],
                artifacts=[
                    artifact(
                        "systemd.services.sops-install-secrets.preStart",
                        "test -s %s %s" % (self.copied, override),
                        [self.copied, self.unrelated],
                    )
                ],
            )
        )
        self.assert_findings(
            data,
            [
                (
                    "fixture",
                    "systemd.services.sops-install-secrets.preStart",
                    "ciphertext",
                    override,
                    [override],
                )
            ],
        )

    def test_manifest_must_name_and_reference_the_effective_sops_file(self):
        field = "system.build.sops-nix-main-manifest.text"
        cases = [
            ("missing entry", manifest(self.manifest_path, context=[self.copied])),
            (
                "missing context",
                manifest(self.manifest_path, text=self.copied, context=[]),
            ),
        ]
        for label, main in cases:
            with self.subTest(label=label):
                data = inventory(host(main=main, sops_files=[self.sops_file]))
                self.assert_findings(
                    data,
                    [("fixture", field, "sops-file", self.copied, [self.copied])],
                )

    def test_users_manifest_and_installer_are_checked(self):
        users_file = store("users.yaml", "f")
        users_manifest_path = store("manifest-for-users.json", "e")
        users_manifest_context = users_manifest_path + ".drv"
        users_manifest = manifest(
            users_manifest_path,
            text=users_file,
            context=[users_file],
            path_context=users_manifest_context,
        )
        users_sops_file = {
            "name": "users-secret",
            "neededForUsers": True,
            "path": users_file,
            "context": [users_file],
        }
        passing = inventory(
            host(
                users=users_manifest,
                sops_files=[users_sops_file],
                artifacts=[
                    artifact(
                        "system.activationScripts.setupSecretsForUsers.text",
                        "installer %s %s" % (users_manifest_path, users_file),
                        [users_manifest_context, users_file],
                        ["users"],
                    )
                ],
            )
        )
        self.assert_findings(passing, [])

        failing = inventory(
            host(
                users=users_manifest,
                sops_files=[users_sops_file],
                artifacts=[
                    artifact(
                        "system.activationScripts.setupSecretsForUsers.text",
                        "installer %s %s" % (users_manifest_path, users_file),
                        [users_manifest_context, self.unrelated],
                        ["users"],
                    )
                ],
            )
        )
        self.assert_findings(
            failing,
            [
                (
                    "fixture",
                    "system.activationScripts.setupSecretsForUsers.text",
                    "ciphertext",
                    users_file,
                    [users_file],
                )
            ],
        )


if __name__ == "__main__":
    unittest.main()
