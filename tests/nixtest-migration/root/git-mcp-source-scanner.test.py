#!/usr/bin/env python3
"""Offline cases for the root Git MCP source-contract scanner (task 2.10).

The scanner tokenizes Nix source with real string, comment, indented-string,
interpolation, and heredoc semantics, then extracts the direct git-mcp
runCommand binding from `checks = forAllSystems (...)`. These cases pin the
ported baseline controls against fixed fixtures without evaluating a host or
running any legacy runtime command.
"""

import importlib.util
import json
import os
import pathlib
import shutil
import subprocess
import unittest

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parents[2]
SCANNER = pathlib.Path(
    os.environ.get("NIXTEST_ROOT_GIT_MCP_SOURCE_SCANNER")
    or REPO / "checks" / "lib" / "nixtest-root-git-mcp-source.py"
)
FIXTURES = pathlib.Path(
    os.environ.get("NIXTEST_ROOT_GIT_MCP_SOURCE_FIXTURES")
    or REPO / "tests" / "nixtest-migration" / "root" / "fixtures" / "git-mcp-source"
)
BASELINE = pathlib.Path(
    os.environ.get("NIXTEST_ROOT_GIT_MCP_SOURCE_BASELINE")
    or REPO / "tests" / "git-mcp" / "hm-render.test.js"
)
ACTUAL_SOURCE = pathlib.Path(
    os.environ.get("NIXTEST_ROOT_GIT_MCP_SOURCE_SOURCE")
    or REPO / "flake" / "outputs.nix"
)


def load_scanner():
    spec = importlib.util.spec_from_file_location(
        "nixtest_root_git_mcp_source", str(SCANNER)
    )
    if spec is None or spec.loader is None:
        raise RuntimeError("cannot load scanner from %s" % SCANNER)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


SOURCE = load_scanner()


def fixture_data():
    return json.loads((FIXTURES / SOURCE.CASES_FILE).read_text())


def fixtures():
    return fixture_data()["cases"]


def read_fixture(name):
    with open(FIXTURES / name, "r", encoding="utf-8", newline="") as handle:
        return handle.read()


class FixtureWiringTests(unittest.TestCase):
    def test_fixture_table_is_locked_and_unique(self):
        data = fixture_data()
        self.assertEqual(data["schemaVersion"], 1)
        self.assertEqual(data["suite"], "root/git-mcp-source")
        self.assertTrue(data["nativeBuildInputs"])
        self.assertTrue(data["commands"])
        names = [case["fixture"] for case in data["cases"]]
        self.assertEqual(len(names), len(set(names)), "fixture names must be unique")
        self.assertEqual(
            len([case["name"] for case in data["cases"]]),
            len({case["name"] for case in data["cases"]}),
            "case names must be unique",
        )

    def test_every_fixture_is_present(self):
        for case in fixtures():
            with self.subTest(case=case["name"]):
                self.assertTrue(
                    (FIXTURES / case["fixture"]).is_file(),
                    "missing %s" % case["fixture"],
                )

    def test_every_case_name_appears_in_the_baseline_suite(self):
        baseline = BASELINE.read_text()
        dynamic = {
            "git-mcp check extraction ignores a complete block-comment decoy":
                "test(`git-mcp check extraction ignores a complete ${context} decoy`",
            "git-mcp check extraction ignores a complete double-string interpolation decoy":
                "test(`git-mcp check extraction ignores a complete ${context} decoy`",
            "git-mcp check extraction ignores a complete indented-string interpolation decoy":
                "test(`git-mcp check extraction ignores a complete ${context} decoy`",
            "git-mcp check extraction ignores a valid dotted nested decoy":
                "test(`git-mcp check extraction ignores a valid ${context} decoy`",
            "git-mcp check extraction ignores a valid local-let decoy":
                "test(`git-mcp check extraction ignores a valid ${context} decoy`",
        }
        derived = {
            "git-mcp check extraction preserves exact heredoc tab terminators",
        }
        for case in fixtures():
            name = case["name"]
            if name in derived:
                continue
            with self.subTest(case=name):
                needle = dynamic.get(name, "test('%s'" % name)
                self.assertIn(needle, baseline)

    def test_actual_and_parse_case_names_are_absent_from_fixtures(self):
        data = fixture_data()
        names = {case["name"] for case in data["cases"]}
        self.assertNotIn(data["actualCase"], names)
        self.assertNotIn(data["parseCase"], names)

    def test_parse_fixtures_are_declared_fixture_files(self):
        data = fixture_data()
        declared = {case["fixture"] for case in data["cases"]}
        for name in data["parseFixtures"]:
            with self.subTest(fixture=name):
                self.assertIn(name, declared)


class ExtractionTests(unittest.TestCase):
    def test_actual_source_uses_go_before_node_and_keeps_direct_inputs(self):
        data = fixture_data()
        result = SOURCE.assert_git_mcp_check_wiring(
            ACTUAL_SOURCE.read_text(), fixture_data()["commands"]
        )
        self.assertEqual(result["nativeBuildInputs"], data["nativeBuildInputs"])
        self.assertEqual(result["commands"], data["commands"])
        go_commands = [index for index, command in enumerate(result["commands"])
                       if command.startswith("go -C ")]
        node_commands = [index for index, command in enumerate(result["commands"])
                         if command.startswith("node --test ")]
        self.assertEqual(len(go_commands), 2)
        self.assertLess(go_commands[0], go_commands[1])
        self.assertLess(go_commands[1], min(node_commands))
        self.assertEqual(
            result["commands"][go_commands[0]],
            "go -C flakes/mcp/scripts/git-mcp-secure-enclave-signer test ./...",
        )
        self.assertEqual(
            result["commands"][go_commands[1]],
            "go -C flakes/mcp/tests/git-mcp/fixtures test ./...",
        )
        self.assertEqual(
            result["commands"][node_commands[0]],
            "node --test flakes/mcp/tests/git-mcp/fixtures/signing-tools.test.js",
        )
        self.assertEqual(
            result["commands"][node_commands[1]],
            "node --test flakes/mcp/tests/git-mcp/signer-adapter.test.js",
        )
        self.assertEqual(
            result["commands"][node_commands[2]],
            "node --test tests/git-mcp/hm-render.test.js",
        )

    def test_accepted_fixtures_scan_with_the_declared_expectation(self):
        data = fixture_data()
        for case in fixtures():
            if case["mode"] != "sequence":
                continue
            with self.subTest(case=case["name"]):
                result = SOURCE.assert_git_mcp_check_wiring(
                    read_fixture(case["fixture"]), data["commands"]
                )
                self.assertEqual(result["nativeBuildInputs"], data["nativeBuildInputs"])
                self.assertEqual(result["commands"], data["commands"])
                self.assertNotIn("git-mcp-check-decoy", result["shellBody"])

    def test_extract_fixtures_keep_their_executable_line_controls(self):
        for case in fixtures():
            if case["mode"] != "extract":
                continue
            with self.subTest(case=case["name"]):
                result = SOURCE.git_mcp_check(read_fixture(case["fixture"]))
                lines = SOURCE.executable_shell_lines(result["shellBody"])
                self.assertEqual(lines, case["shellLines"])

    def test_rejected_fixtures_fail_with_the_declared_diagnostic(self):
        for case in fixtures():
            if case["mode"] != "reject":
                continue
            with self.subTest(case=case["name"]):
                with self.assertRaisesRegex(
                    SOURCE.SourceContractFailure, case["diagnostic"]
                ):
                    SOURCE.assert_git_mcp_check_wiring(
                        read_fixture(case["fixture"]), fixture_data()["commands"]
                    )

    def test_lexical_decoys_are_not_selected(self):
        decoys = [
            case
            for case in fixtures()
            if case["fixture"].startswith("decoy-")
            and case["mode"] in ("sequence", "extract")
        ]
        self.assertEqual(len(decoys), 5)
        for case in decoys:
            with self.subTest(case=case["name"]):
                result = SOURCE.git_mcp_check(read_fixture(case["fixture"]))
                self.assertNotIn("git-mcp-check-decoy", result["shellBody"])


class HeredocTests(unittest.TestCase):
    def test_strip_tabs_heredoc_terminator_is_executable(self):
        lines = SOURCE.executable_shell_lines("\n: <<-END\n\tignored\n\tEND\necho after\n")
        self.assertEqual(lines, ["", ": <<-END", "echo after", ""])

    def test_exact_heredoc_terminator_keeps_tabbed_lines_as_data(self):
        lines = SOURCE.executable_shell_lines("\n: <<END\n\tignored\n\tEND\necho after\n")
        self.assertEqual(lines, ["", ": <<END"])

    def test_space_indented_terminator_does_not_close_a_heredoc(self):
        lines = SOURCE.executable_shell_lines(
            "\n: <<END\n  END\necho after\n"
        )
        self.assertEqual(lines, ["", ": <<END"])

    def test_commented_out_heredoc_delimiter_is_not_a_delimiter(self):
        lines = SOURCE.executable_shell_lines("\n# : <<END\necho after\n")
        self.assertEqual(lines, ["", "# : <<END", "echo after", ""])


class LexicalTests(unittest.TestCase):
    def test_tokenizer_skips_strings_comments_and_interpolations(self):
        tokens = SOURCE.nix_tokens(
            '# git-mcp\n/* git-mcp */ "git-mcp" \'\'git-mcp ${"}"}\'\'\ngit-mcp'
        )
        identifiers = [token["value"] for token in tokens if token["type"] == "identifier"]
        self.assertEqual(identifiers, ["git-mcp"])

    def test_indented_string_escapes_keep_the_string_terminated(self):
        result = SOURCE.assert_git_mcp_check_wiring(
            read_fixture("decoy-indented-string-interpolation.nix.txt"),
            fixture_data()["commands"],
        )
        self.assertNotIn("git-mcp-check-decoy", result["shellBody"])
        self.assertIn("touch $out", result["shellBody"])


class ParseControlTests(unittest.TestCase):
    def test_parse_fixtures_are_valid_nix_source(self):
        nix_instantiate = shutil.which("nix-instantiate")
        if nix_instantiate is None:
            self.skipTest("nix-instantiate is required")
        for name in fixture_data()["parseFixtures"]:
            with self.subTest(fixture=name):
                result = subprocess.run(
                    [nix_instantiate, "--parse", str(FIXTURES / name)],
                    capture_output=True,
                    text=True,
                )
                self.assertEqual(
                    result.returncode, 0, result.stderr or result.stdout
                )


if __name__ == "__main__":
    unittest.main()
