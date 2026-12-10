#!/usr/bin/env python3
"""Unit cases for the Linux builder README companion app.

The conformance check cannot evaluate the documented expression inside its
sandbox, so these cases exercise the app's parse/validation boundary with a
synthetic runbook and script: section scoping, invocation extraction, the
required expression wiring, unexpected output, nonzero status, unrelated
store/daemon errors, spawn errors, timeouts, signals, and `--output` cleanup.
The separate live app run evaluates the real README expression with normal
store access.
"""

import importlib.util
import io
import json
import os
import pathlib
import subprocess
import tempfile
import unittest
from contextlib import redirect_stderr
from unittest import mock

APP = pathlib.Path(
    os.environ.get("NIXTEST_ROOT_README_APP")
    or pathlib.Path(__file__).resolve().parents[3] / "checks" / "lib" / "nixtest-root-readme.py"
)

README = """# Secrets

## Linux builder host store (NixOS remote builder)

The builder sync refreshes both stores.

```sh
nix shell --impure --expr 'let
  flake = builtins.getFlake (toString ./.);
  pkgs = import flake.inputs.nixpkgs {
    system = builtins.currentSystem;
    config.allowUnfree = true;
  };
in import ./flakes/builders/scripts/linux-builder-sync-from-1password.nix { inherit pkgs; }' \\
  -c linux-builder-sync-from-1password
```

## Next section

Unrelated text.
"""

SCRIPT = """{ pkgs }: pkgs.writeShellApplication {
  name = "linux-builder-sync-from-1password";
  text = "";
}
"""

EXPRESSION_SCRIPT = "./flakes/builders/scripts/linux-builder-sync-from-1password.nix"


def load_app():
    spec = importlib.util.spec_from_file_location("nixtest_root_readme", str(APP))
    if spec is None or spec.loader is None:
        raise RuntimeError("cannot load README app from %s" % APP)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


README_APP = load_app()


class ParseTests(unittest.TestCase):
    def test_parses_the_documented_invocation(self):
        metadata = README_APP.static_metadata(README, SCRIPT)
        self.assertEqual(metadata["invocation"]["program"], "linux-builder-sync-from-1password")
        self.assertIn(EXPRESSION_SCRIPT, metadata["invocation"]["expression"])
        self.assertIn("builtins.getFlake", metadata["invocation"]["expression"])
        self.assertNotIn("## Next section", metadata["section"])

    def test_missing_section_fails(self):
        with self.assertRaisesRegex(README_APP.ReadmeFailure, "Linux builder host store"):
            README_APP.linux_builder_section("# Secrets\n\nNothing here.\n")

    def test_missing_invocation_fails(self):
        section = "## Linux builder host store\n\nNo sync command.\n"
        with self.assertRaisesRegex(README_APP.ReadmeFailure, "nix shell --impure --expr"):
            README_APP.builder_sync_invocation(section)

    def test_wrong_program_fails(self):
        readme = README.replace(
            "-c linux-builder-sync-from-1password", "-c something-else"
        )
        with self.assertRaisesRegex(README_APP.ReadmeFailure, "expected"):
            README_APP.static_metadata(readme, SCRIPT)

    def test_expression_must_import_the_checked_in_script(self):
        readme = README.replace(EXPRESSION_SCRIPT, "./flakes/other/script.nix")
        with self.assertRaisesRegex(README_APP.ReadmeFailure, "checked-in script"):
            README_APP.static_metadata(readme, SCRIPT)

    def test_expression_must_resolve_the_flake(self):
        readme = README.replace("builtins.getFlake", "builtins.fetchTree")
        with self.assertRaisesRegex(README_APP.ReadmeFailure, "builtins.getFlake"):
            README_APP.static_metadata(readme, SCRIPT)

    def test_expression_must_allow_unfree(self):
        readme = README.replace("allowUnfree = true", "allowUnfree = false")
        with self.assertRaisesRegex(README_APP.ReadmeFailure, "allowUnfree"):
            README_APP.static_metadata(readme, SCRIPT)

    def test_documented_nix_run_fails(self):
        readme = README.replace(
            "The builder sync refreshes both stores.",
            "Or run `nix run '.#linux-builder-sync-from-1password'`.",
        )
        with self.assertRaisesRegex(README_APP.ReadmeFailure, "nix run"):
            README_APP.static_metadata(readme, SCRIPT)

    def test_script_must_produce_the_program(self):
        script = SCRIPT.replace("linux-builder-sync-from-1password", "other-program", 1)
        with self.assertRaisesRegex(README_APP.ReadmeFailure, "must produce"):
            README_APP.static_metadata(README, script)


class ResultTests(unittest.TestCase):
    def test_expected_resolution_emits_the_observation(self):
        with mock.patch.object(README_APP, "load_document", return_value=(README, SCRIPT)):
            with mock.patch.object(
                README_APP,
                "run_nix",
                return_value=(0, "linux-builder-sync-from-1password\n", ""),
            ):
                observations = README_APP.collect_observations("/repo", "nix", 5.0)
        self.assertEqual(len(observations), 1)
        self.assertEqual(observations[0]["suite"], "root/linux-builder")
        self.assertEqual(
            observations[0]["case"],
            "the documented builder sync command resolves to the checked-in script",
        )
        self.assertEqual(
            observations[0]["actual"]["metaMainProgram"],
            "linux-builder-sync-from-1password",
        )

    def test_unexpected_output_fails(self):
        with mock.patch.object(README_APP, "load_document", return_value=(README, SCRIPT)):
            with mock.patch.object(
                README_APP, "run_nix", return_value=(0, "other-program\n", "")
            ):
                with self.assertRaisesRegex(README_APP.ReadmeFailure, "expected"):
                    README_APP.collect_observations("/repo", "nix", 5.0)

    def test_nonzero_status_fails(self):
        with mock.patch.object(README_APP, "load_document", return_value=(README, SCRIPT)):
            with mock.patch.object(
                README_APP, "run_nix", return_value=(1, "", "error: evaluation failed")
            ):
                with self.assertRaisesRegex(README_APP.ReadmeFailure, "status 1"):
                    README_APP.collect_observations("/repo", "nix", 5.0)

    def test_unrelated_store_error_fails(self):
        with mock.patch.object(README_APP, "load_document", return_value=(README, SCRIPT)):
            with mock.patch.object(
                README_APP,
                "run_nix",
                return_value=(1, "", "error: cannot connect to daemon"),
            ):
                with self.assertRaisesRegex(README_APP.ReadmeFailure, "unrelated"):
                    README_APP.collect_observations("/repo", "nix", 5.0)

    def test_spawn_error_fails(self):
        with self.assertRaisesRegex(README_APP.ReadmeFailure, "cannot start nix"):
            README_APP.run_nix("/nonexistent/nix", "true", ".", 5.0)

    def test_timeout_fails(self):
        process = mock.Mock()
        process.wait.side_effect = [subprocess.TimeoutExpired("nix", 1), 0]
        with mock.patch.object(README_APP.subprocess, "Popen", return_value=process):
            with self.assertRaisesRegex(README_APP.ReadmeFailure, "timed out"):
                README_APP.run_nix("nix", "true", ".", 1.0)
        process.kill.assert_called_once()

    def test_signal_fails(self):
        process = mock.Mock()
        process.wait.return_value = -9
        with mock.patch.object(README_APP.subprocess, "Popen", return_value=process):
            with self.assertRaisesRegex(README_APP.ReadmeFailure, "signal 9"):
                README_APP.run_nix("nix", "true", ".", 5.0)


class OutputTests(unittest.TestCase):
    def observation(self):
        return [
            {
                "suite": "root/linux-builder",
                "case": "the documented builder sync command resolves to the checked-in script",
                "actual": {"metaMainProgram": "linux-builder-sync-from-1password"},
            }
        ]

    def run_main(self, output, workdir, **overrides):
        repo = pathlib.Path(workdir) / "repo"
        repo.mkdir()
        (repo / "flake.nix").write_text("{}\n")
        patches = {
            "collect_observations": mock.Mock(return_value=self.observation()),
        }
        patches.update(overrides)
        with mock.patch.multiple(README_APP, **patches):
            return README_APP.main(
                ["--repo", str(repo), "--nix", "nix", "--output", str(output)]
            )

    def test_main_writes_the_output_file(self):
        with tempfile.TemporaryDirectory(prefix="nixtest-readme-app-test-") as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            self.assertEqual(self.run_main(output, workdir), 0)
            self.assertEqual(json.loads(output.read_text()), self.observation())

    def test_main_removes_the_output_file_on_failure(self):
        with tempfile.TemporaryDirectory(prefix="nixtest-readme-app-test-") as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            output.write_text("stale")
            stderr = io.StringIO()
            with redirect_stderr(stderr):
                self.assertEqual(
                    self.run_main(
                        output,
                        workdir,
                        collect_observations=mock.Mock(
                            side_effect=README_APP.ReadmeFailure("declared failure")
                        ),
                    ),
                    1,
                )
            self.assertFalse(output.exists(), "a failed app must not leave output")
            self.assertIn(
                "nixtest-eval-root-linux-builder-readme: declared failure",
                stderr.getvalue(),
            )
            self.assertNotIn("Traceback", stderr.getvalue())

    def test_repo_without_flake_fails(self):
        with tempfile.TemporaryDirectory(prefix="nixtest-readme-app-test-") as workdir:
            output = pathlib.Path(workdir) / "observation.json"
            stderr = io.StringIO()
            with redirect_stderr(stderr):
                code = README_APP.main(
                    ["--repo", workdir, "--nix", "nix", "--output", str(output)]
                )
            self.assertEqual(code, 1)
            self.assertIn("not a nix-config checkout", stderr.getvalue())


if __name__ == "__main__":
    unittest.main()
