#!/usr/bin/env python3
"""Offline tests for the flake/compat.nix compatibility merger.

Each case evaluates a small Nix expression with the available evaluator; the
merger uses only builtins, so no nixpkgs source, store build, or network access
is needed. Name discovery must never force a value. Duplicate selectors and
missing expected selectors fail by name, and duplicate errors name every
claiming origin.
"""

import argparse
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

import baseline_check

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parents[1]
DEFAULT_COMPAT = REPO / "flake" / "compat.nix"
DEFAULT_OUTPUTS = REPO / "modules" / "publish.nix"
DEFAULT_MODULES = REPO / "modules"
DEFAULT_ROOT_FLAKE = REPO / "flake.nix"
NIX_TIMEOUT = 60


def evaluator_env(base):
    home = base / "home"
    conf = base / "nix-conf"
    tmp = base / "tmp"
    for path in (home, conf, tmp):
        path.mkdir(parents=True, exist_ok=True)
    return dict(
        os.environ,
        HOME=str(home),
        NIX_CONF_DIR=str(conf),
        NIX_USER_CONF_FILES="",
        TMPDIR=str(tmp),
        XDG_CACHE_HOME=str(home / ".cache"),
        NIX_CONFIG="experimental-features = nix-command\n"
        "substituters =\n"
        "max-jobs = 0\n",
    )


class CompatTests(unittest.TestCase):
    nix = "nix"
    compat_source = DEFAULT_COMPAT
    compat_path = DEFAULT_COMPAT
    flake_source = DEFAULT_OUTPUTS
    modules_source = DEFAULT_MODULES
    root_flake_source = DEFAULT_ROOT_FLAKE
    env = {}
    store = None

    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.tmp.cleanup)
        base = pathlib.Path(cls.tmp.name).resolve()
        cls.env = evaluator_env(base)
        cls.store = "local?root=%s" % (base / "store")
        cls.compat_path = base / "compat.nix"
        shutil.copyfile(cls.compat_source, cls.compat_path)

    def run_eval(self, expression):
        return subprocess.run(
            [
                self.nix,
                "--store",
                self.store,
                "eval",
                "--impure",
                "--json",
                "--offline",
                "--expr",
                expression,
            ],
            cwd=str(HERE),
            env=self.env,
            capture_output=True,
            text=True,
            timeout=NIX_TIMEOUT,
        )

    def eval_ok(self, expression):
        result = self.run_eval(expression)
        self.assertEqual(result.returncode, 0, result.stderr)
        return json.loads(result.stdout)

    def eval_fails(self, expression):
        result = self.run_eval(expression)
        self.assertNotEqual(result.returncode, 0, result.stdout)
        return result.stderr

    def test_name_discovery_does_not_force_values(self):
        names = self.eval_ok(
            f"""
            let
              compat = import {self.compat_path};
              merged = compat.merge {{
                root = {{
                  stable = 1;
                  exploding = throw "forced by name discovery";
                }};
                area-fly = {{ fly = 2; }};
              }};
            in
            builtins.attrNames merged
            """
        )
        self.assertEqual(names, ["exploding", "fly", "stable"])

    def test_selecting_a_value_forces_only_that_value(self):
        stderr = self.eval_fails(
            f"""
            let
              compat = import {self.compat_path};
              merged = compat.merge {{
                root = {{
                  stable = 1;
                  exploding = throw "forced by value selection";
                }};
                area-fly = {{ fly = 2; }};
              }};
            in
            merged.exploding
            """
        )
        self.assertIn("forced by value selection", stderr)

    def test_duplicate_selector_fails_with_both_origins(self):
        stderr = self.eval_fails(
            f"""
            let
              compat = import {self.compat_path};
              merged = compat.merge {{
                root = {{
                  shared-check = throw "root value must stay lazy";
                  root-only = throw "root value must stay lazy";
                }};
                area-fly = {{
                  shared-check = throw "area value must stay lazy";
                  fly-only = throw "area value must stay lazy";
                }};
              }};
            in
            builtins.deepSeq (builtins.attrNames merged) true
            """
        )
        self.assertIn("duplicate selector", stderr)
        self.assertIn("shared-check", stderr)
        self.assertIn("area-fly, root", stderr)
        self.assertNotIn("must stay lazy", stderr)

    def test_missing_expected_selector_fails_by_name(self):
        stderr = self.eval_fails(
            f"""
            let
              compat = import {self.compat_path};
              merged = compat.compose {{
                origins = {{
                  root = {{
                    present = throw "present value must stay lazy";
                  }};
                }};
                expected = [ "present" "published-alias" ];
              }};
            in
            builtins.deepSeq (builtins.attrNames merged) true
            """
        )
        self.assertIn("missing required selector", stderr)
        self.assertIn("published-alias", stderr)
        self.assertNotIn("must stay lazy", stderr)

    def test_compose_name_discovery_does_not_force_values(self):
        names = self.eval_ok(
            f"""
            let
              compat = import {self.compat_path};
              merged = compat.compose {{
                origins = {{
                  root = {{
                    stable = 1;
                    exploding = throw "forced by compose name discovery";
                  }};
                  area-fly = {{ fly = 2; }};
                }};
                expected = [ "stable" "exploding" "fly" ];
              }};
            in
            builtins.attrNames merged
            """
        )
        self.assertEqual(names, ["exploding", "fly", "stable"])

    def test_compose_preserves_values_for_composed_names(self):
        value = self.eval_ok(
            f"""
            let
              compat = import {self.compat_path};
              merged = compat.compose {{
                origins = {{
                  root = {{ a = {{ n = 1; }}; }};
                  area-fly = {{ b = {{ n = 2; }}; }};
                }};
                expected = [ "a" "b" ];
              }};
            in
            [ merged.a merged.b ]
            """
        )
        self.assertEqual(value, [{"n": 1}, {"n": 2}])

    def test_root_composition_duplicate_fails_with_origins(self):
        # Mirrors the root check composition: the incumbent block is origin
        # `legacy`, and an area export is another named origin. A collision
        # must name the selector and both origins instead of shadowing one.
        stderr = self.eval_fails(
            f"""
            let
              compat = import {self.compat_path};
              legacyChecks = rec {{
                shared-check = throw "legacy value must stay lazy";
                legacy-only = throw "legacy value must stay lazy";
              }};
              root = compat.composeRoot {{
                legacy = legacyChecks;
                origins = {{
                  nixvim = {{
                    shared-check = throw "area value must stay lazy";
                    nixvim-only = throw "area value must stay lazy";
                  }};
                }};
              }};
            in
            builtins.deepSeq (builtins.attrNames root) true
            """
        )
        self.assertIn("duplicate selector", stderr)
        self.assertIn("shared-check", stderr)
        self.assertIn("legacy, nixvim", stderr)
        self.assertNotIn("must stay lazy", stderr)

    def test_root_composition_keeps_recursive_legacy_values(self):
        value = self.eval_ok(
            f"""
            let
              compat = import {self.compat_path};
              legacyChecks = rec {{
                legacy-only = legacy-source + 1;
                legacy-source = 41;
              }};
              root = compat.composeRoot {{
                legacy = legacyChecks;
                origins = {{ nixvim = {{ nixvim-only = 2; }}; }};
              }};
            in
            [ root.legacy-only root.nixvim-only ]
            """
        )
        self.assertEqual(value, [42, 2])

    def test_root_composition_shape_defers_missing_outputs_to_baseline(self):
        # The root intentionally omits `expected`; the flake-layout-baseline
        # inventory comparison is the missing-published-output gate.
        names = self.eval_ok(
            f"""
            let
              compat = import {self.compat_path};
              root = compat.composeRoot {{
                legacy = {{ retained = 1; }};
                origins = {{ nixvim = {{ nixvim-check = 2; }}; }};
              }};
            in
            builtins.attrNames root
            """
        )
        self.assertEqual(names, ["nixvim-check", "retained"])
        report = baseline_check.compare(
            {
                "schemaVersion": 1,
                "systems": ["aarch64-darwin"],
                "selectors": {
                    "checks": {
                        "aarch64-darwin": [
                            "retained",
                            "published-alias",
                        ]
                    }
                },
            },
            {
                "system": "aarch64-darwin",
                "selectors": {"checks": names},
            },
        )
        self.assertEqual(report["status"], "fail")
        self.assertIn("selectors.checks.aarch64-darwin.published-alias", report["failures"])

    def test_root_flake_is_thin_composition_entry(self):
        root = self.root_flake_source.read_text()
        modules_default = self.modules_source / "default.nix"
        publisher = (self.modules_source / "publish.nix").read_text()
        self.assertLessEqual(
            len(root.splitlines()),
            1000,
            "flake.nix must stay at or under the 1,000-line root cap",
        )
        self.assertIn(
            "mkFlake",
            root,
            "flake.nix must evaluate the root through flake-parts mkFlake",
        )
        self.assertIn(
            "./modules",
            root,
            "flake.nix must import the explicit root module entry",
        )
        self.assertNotIn(
            "flake/outputs.nix",
            root,
            "flake.nix must not delegate to the retired legacy outputs assembler",
        )
        self.assertNotIn(
            "runCommand",
            root,
            "flake.nix must not contain inline test suites",
        )
        uncommented = re.sub(r"/\*.*?\*/", "", root, flags=re.DOTALL)
        uncommented = re.sub(r"(?m)#.*$", "", uncommented)
        assembly = re.search(
            r"(?m)^[ \t]*(?:apps|checks|darwinConfigurations|devShells|"
            r"homeConfigurations|nixosConfigurations|overlays|packages)[ \t]*=",
            uncommented,
        )
        self.assertIsNone(
            assembly,
            "flake.nix must not assemble root outputs; "
            "feature modules contribute and the publisher assembles selectors",
        )
        imported = re.search(r"(?s)imports\s*=\s*\[(.*?)\];", modules_default.read_text())
        assert imported is not None, "modules/default.nix must declare explicit imports"
        imports = imported.group(1)
        for name in (
            "schema.nix",
            "publish.nix",
            "hosts.nix",
            "features/host-base.nix",
            "features/builders.nix",
            "features/fabro.nix",
            "features/desktop.nix",
            "features/agents.nix",
            "features/services.nix",
            "features/fly.nix",
            "features/tooling.nix",
        ):
            self.assertIn(f"./{name}", imports)
        self.assertNotIn("builtins.readDir", imports, "imports must be explicit")
        self.assertNotIn("self", imports, "imports must resolve statically")
        self.assertIn("compat.merge", publisher, "publisher must use the checked merger")
        self.assertIn("flake =", publisher, "publisher alone assigns published outputs")

    def test_root_check_composition_wires_named_origins(self):
        modules_dir = self.modules_source
        publisher = (self.modules_source / "publish.nix").read_text()
        self.assertIn("compat.merge", publisher)
        self.assertNotIn("compat.composeRoot {", publisher)
        for category in ("checks", "apps", "devShells", "packages"):
            self.assertIn(f'mergePerSystem "{category}"', publisher)
        for category in ("formatter", "overlays", "lib", "nixosConfigurations", "darwinConfigurations"):
            self.assertIn(f'mergeGlobal "{category}"', publisher)
        for feature in (
            "host-base",
            "builders",
            "fabro",
            "desktop",
            "agents",
            "services",
            "fly",
            "tooling",
        ):
            source = (modules_dir / "features" / f"{feature}.nix").read_text()
            self.assertIn("config.repo.exports.", source, feature)
            self.assertNotRegex(
                source,
                r"(?m)^\s*(?:config\.)?flake\.[A-Za-z]+\s*=",
                f"{feature} must not assign published flake outputs directly",
            )
            self.assertNotIn("perSystem", source, f"{feature} must not publish perSystem")

    def test_root_shape_gated_origin_collision_fails_with_origins(self):
        # Models the actual root composition: a system-gated origin and an
        # area origin both claim the same selector. The merger must report the
        # selector and both origins instead of letting `//` shadow one.
        stderr = self.eval_fails(
            f"""
            let
              compat = import {self.compat_path};
              gatedChecks = {{
                shared-check = throw "gated value must stay lazy";
                gated-only = throw "gated value must stay lazy";
              }};
              areaChecks = {{
                shared-check = throw "area value must stay lazy";
                area-only = throw "area value must stay lazy";
              }};
              root = compat.composeRoot {{
                legacy = {{ legacy-only = throw "legacy value must stay lazy"; }};
                origins = {{
                  darwin = gatedChecks;
                  nixvim = areaChecks;
                }};
              }};
            in
            builtins.deepSeq (builtins.attrNames root) true
            """
        )
        self.assertIn("duplicate selector", stderr)
        self.assertIn("shared-check", stderr)
        self.assertIn("darwin, nixvim", stderr)
        self.assertNotIn("must stay lazy", stderr)

    def test_re_export_and_root_composition_preserve_derivation_identity(self):
        paths = self.eval_ok(
            f"""
            let
              compat = import {self.compat_path};
              mk = name: builtins.derivation {{
                inherit name;
                system = builtins.currentSystem;
                builder = "/bin/sh";
              }};
              source = {{
                root-check = mk "root-check";
                area-check = mk "area-check";
              }};
              exported = compat.reExport {{
                origin = "area-nixvim";
                names = [ "area-check" ];
                source = source;
              }};
              root = compat.composeRoot {{
                legacy = {{ root-check = source.root-check; }};
                origins = {{ nixvim = exported; }};
              }};
              composed = compat.compose {{
                origins = {{
                  legacy = {{ root-check = source.root-check; }};
                  nixvim = exported;
                }};
              }};
            in
            {{
              sourceRoot = source.root-check.drvPath;
              sourceArea = source.area-check.drvPath;
              reExportedArea = exported.area-check.drvPath;
              rootLegacy = root.root-check.drvPath;
              rootArea = root.area-check.drvPath;
              composedLegacy = composed.root-check.drvPath;
              composedArea = composed.area-check.drvPath;
            }}
            """
        )
        self.assertEqual(paths["reExportedArea"], paths["sourceArea"])
        self.assertEqual(paths["rootLegacy"], paths["sourceRoot"])
        self.assertEqual(paths["rootArea"], paths["sourceArea"])
        self.assertEqual(paths["composedLegacy"], paths["sourceRoot"])
        self.assertEqual(paths["composedArea"], paths["sourceArea"])

    def test_re_export_selects_names_without_forcing_values(self):
        names = self.eval_ok(
            f"""
            let
              compat = import {self.compat_path};
              source = {{
                keep = 1;
                exploding = throw "forced by unselected re-export";
                unlisted = throw "unlisted value must not be re-exported";
              }};
              exported = compat.reExport {{
                origin = "area-fly";
                names = [ "keep" "exploding" ];
                source = source;
              }};
            in
            builtins.attrNames exported
            """
        )
        self.assertEqual(names, ["exploding", "keep"])
        stderr = self.eval_fails(
            f"""
            let
              compat = import {self.compat_path};
              exported = compat.reExport {{
                origin = "area-fly";
                names = [ "keep" "exploding" ];
                source = {{
                  keep = 1;
                  exploding = throw "forced by unselected re-export";
                }};
              }};
            in
            exported.exploding
            """
        )
        self.assertIn("forced by unselected re-export", stderr)

    def test_re_export_missing_name_fails_with_origin(self):
        stderr = self.eval_fails(
            f"""
            let
              compat = import {self.compat_path};
              exported = compat.reExport {{
                origin = "area-fly";
                names = [ "keep" "absent-alias" ];
                source = {{ keep = throw "keep value must stay lazy"; }};
              }};
            in
            builtins.deepSeq (builtins.attrNames exported) true
            """
        )
        self.assertIn("area-fly", stderr)
        self.assertIn("absent-alias", stderr)
        self.assertNotIn("must stay lazy", stderr)

    def test_registry_inputs_reserve_area_names(self):
        names = self.eval_ok(
            f"""
            let
              compat = import {self.compat_path};
            in
            builtins.attrNames (compat.registryInputs {{
              nixpkgs = {{ _type = "flake"; }};
              self = {{ _type = "flake"; }};
              my-area = {{ _type = "flake"; }};
              "area-fly" = {{ _type = "flake"; }};
              "area-opencode" = throw "area input value was forced";
              nixtest = throw "test-only input value was forced";
              "nixtest-other" = {{ _type = "flake"; }};
              not-a-flake = {{ }};
            }})
            """
        )
        self.assertEqual(names, ["my-area", "nixpkgs", "nixtest-other", "self"])


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--nix", default=os.environ.get("NIX", "nix"))
    parser.add_argument("--compat", default=str(DEFAULT_COMPAT))
    parser.add_argument("--flake", default=str(DEFAULT_OUTPUTS))
    parser.add_argument("--modules", default=str(DEFAULT_MODULES))
    parser.add_argument("--root-flake", default=str(DEFAULT_ROOT_FLAKE))
    args, remaining = parser.parse_known_args(argv)
    CompatTests.nix = args.nix
    CompatTests.compat_source = pathlib.Path(args.compat).resolve()
    CompatTests.flake_source = pathlib.Path(args.flake).resolve()
    CompatTests.modules_source = pathlib.Path(args.modules).resolve()
    CompatTests.root_flake_source = pathlib.Path(args.root_flake).resolve()
    unittest.main(argv=[sys.argv[0]] + remaining)


if __name__ == "__main__":
    main()
