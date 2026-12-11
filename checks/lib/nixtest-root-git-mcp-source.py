#!/usr/bin/env python3
"""Extract the root Git MCP source contract from Nix source (task 2.10).

The actual `flake/outputs.nix` defines a direct `git-mcp = pkgs.runCommand
"git-mcp"` binding inside `checks = forAllSystems (...)`. This scanner
tokenizes the Nix source with real string, comment, indented-string,
interpolation, and shell-heredoc semantics, selects that direct binding (never
a decoy in a string, comment, let shadow, dotted path, or nested attrset),
reads its direct `nativeBuildInputs` list, and compares the executable shell
command sequence.

The CLI scans the actual source plus the fixed fixture controls and writes
Nixtest observation JSON. It never evaluates a host, runs a legacy runtime
command, or reads a secret. Parse controls use `nix-instantiate --parse` on
fixtures that the baseline asserted as valid Nix.
"""

import argparse
import json
import os
import re
import subprocess
import sys

CASES_FILE = "cases.json"
SUITE = "root/git-mcp-source"
REQUIRED_NATIVE_BUILD_INPUTS = ("pkgs.go", "pkgs.stdenv.cc", "pkgs.apple-sdk")
IDENTIFIER_START = re.compile(r"[A-Za-z_]")
IDENTIFIER_CHARACTER = re.compile(r"[A-Za-z0-9_'-]")
HEREDOC_DELIMITER_END = re.compile(r"[\s;|&()<>]")
DECOY_MARKER = "git-mcp-check-decoy"


class SourceContractFailure(Exception):
    """A source-contract failure reported without a traceback."""


def token_value(tokens, index):
    if not 0 <= index < len(tokens):
        return None
    return tokens[index].get("value")


def skip_nix_line_comment(source, start):
    end = source.find("\n", start + 1)
    return len(source) if end == -1 else end + 1


def skip_nix_block_comment(source, start):
    end = source.find("*/", start + 2)
    if end == -1:
        raise SourceContractFailure("flake contains an unterminated block comment")
    return end + 2


def skip_nix_double_string(source, start):
    index = start + 1
    while index < len(source):
        if source[index] == "\\":
            index += 2
        elif source.startswith("$$", index):
            index += 2
        elif source.startswith("${", index):
            index = skip_nix_interpolation(source, index)
        elif source[index] == '"':
            return index + 1
        else:
            index += 1
    raise SourceContractFailure("flake contains an unterminated double-quoted string")


def skip_nix_indented_string(source, start):
    index = start + 2
    while index < len(source):
        if source.startswith("$$", index):
            index += 2
        elif source.startswith("''", index):
            following = source[index + 2] if index + 2 < len(source) else ""
            if following == "\\":
                index += 4
            elif following in ("$", "'"):
                index += 3
            else:
                return index + 2
        elif source.startswith("${", index):
            index = skip_nix_interpolation(source, index)
        else:
            index += 1
    raise SourceContractFailure("flake contains an unterminated indented string")


def skip_nix_interpolation(source, start):
    depth = 1
    index = start + 2
    while index < len(source):
        if source[index] == "#":
            index = skip_nix_line_comment(source, index)
        elif source.startswith("/*", index):
            index = skip_nix_block_comment(source, index)
        elif source[index] == '"':
            index = skip_nix_double_string(source, index)
        elif source.startswith("''", index):
            index = skip_nix_indented_string(source, index)
        elif source[index] == "{":
            depth += 1
            index += 1
        elif source[index] == "}":
            depth -= 1
            index += 1
            if depth == 0:
                return index
        else:
            index += 1
    raise SourceContractFailure("flake contains an unterminated string interpolation")


def nix_tokens(source):
    tokens = []
    index = 0
    while index < len(source):
        start = index
        character = source[index]
        if character.isspace():
            index += 1
        elif character == "#":
            index = skip_nix_line_comment(source, index)
        elif source.startswith("/*", index):
            index = skip_nix_block_comment(source, index)
        elif character == '"':
            index = skip_nix_double_string(source, index)
            tokens.append(
                {
                    "type": "string",
                    "value": source[start + 1 : index - 1],
                    "start": start,
                    "end": index,
                }
            )
        elif source.startswith("''", index):
            index = skip_nix_indented_string(source, index)
            tokens.append(
                {"type": "indented-string", "start": start, "end": index}
            )
        elif IDENTIFIER_START.match(character):
            index += 1
            while index < len(source) and IDENTIFIER_CHARACTER.match(source[index]):
                index += 1
            tokens.append(
                {
                    "type": "identifier",
                    "value": source[start:index],
                    "start": start,
                    "end": index,
                }
            )
        else:
            index += 1
            tokens.append(
                {
                    "type": "punctuation",
                    "value": character,
                    "start": start,
                    "end": index,
                }
            )
    return tokens


def matching_delimiter_end(tokens, start, opening, closing):
    depth = 0
    for index in range(start, len(tokens)):
        token = tokens[index]
        if token["type"] != "punctuation":
            continue
        if token["value"] == opening:
            depth += 1
        if token["value"] == closing:
            depth -= 1
            if depth == 0:
                return index
    return -1


def matching_delimiter_start(tokens, end, opening, closing):
    depth = 0
    for index in range(end, -1, -1):
        token = tokens[index]
        if token["type"] != "punctuation":
            continue
        if token["value"] == closing:
            depth += 1
        if token["value"] == opening:
            depth -= 1
            if depth == 0:
                return index
    return -1


def matching_attrset_end(tokens, start):
    return matching_delimiter_end(tokens, start, "{", "}")


def direct_native_build_inputs(tokens, attrset_start, attrset_end):
    candidates = []
    brace_depth = 0
    parenthesis_depth = 0
    bracket_depth = 0
    let_depth = 0

    for index in range(attrset_start + 1, attrset_end):
        token = tokens[index]

        if token["type"] == "punctuation":
            if token["value"] == "{":
                brace_depth += 1
            if token["value"] == "}":
                brace_depth -= 1
            if token["value"] == "(":
                parenthesis_depth += 1
            if token["value"] == ")":
                parenthesis_depth -= 1
            if token["value"] == "[":
                bracket_depth += 1
            if token["value"] == "]":
                bracket_depth -= 1
            continue

        if token["type"] == "identifier" and token["value"] == "let":
            let_depth += 1
            continue
        if token["type"] == "identifier" and token["value"] == "in" and let_depth > 0:
            let_depth -= 1
            continue

        name = token
        equals = tokens[index + 1] if index + 1 < len(tokens) else {}
        opening = tokens[index + 2] if index + 2 < len(tokens) else {}
        if (
            brace_depth != 0
            or parenthesis_depth != 0
            or bracket_depth != 0
            or let_depth != 0
            or token_value(tokens, index - 1) == "."
            or name.get("type") != "identifier"
            or name.get("value") != "nativeBuildInputs"
            or equals.get("value") != "="
            or opening.get("value") != "["
        ):
            continue

        end = matching_delimiter_end(tokens, index + 2, "[", "]")
        if end == -1:
            raise SourceContractFailure(
                "git-mcp check has a balanced direct nativeBuildInputs list"
            )
        if token_value(tokens, end + 1) != ";":
            raise SourceContractFailure(
                "git-mcp check terminates its direct nativeBuildInputs list"
            )
        candidates.append({"start": index + 2, "end": end})

    if len(candidates) != 1:
        raise SourceContractFailure(
            "git-mcp check has exactly one direct nativeBuildInputs list"
        )
    return candidates[0]


def direct_list_package_entries(source, tokens, package_list):
    entries = []
    for index in range(package_list["start"] + 1, package_list["end"]):
        token = tokens[index]
        if token["type"] != "identifier" or token["value"] != "pkgs":
            continue
        line_start = source.rfind("\n", 0, token["start"]) + 1
        line_end = source.find("\n", token["end"])
        line = source[line_start : len(source) if line_end == -1 else line_end]
        entries.append(line.lstrip(" \t"))
    return entries


def checks_result_attrset(tokens):
    checks_bindings = []
    for index in range(0, len(tokens) - 3):
        checks, equals, for_all_systems, opening = tokens[index : index + 4]
        if (
            checks.get("type") == "identifier"
            and checks.get("value") == "checks"
            and equals.get("value") == "="
            and for_all_systems.get("type") == "identifier"
            and for_all_systems.get("value") == "forAllSystems"
            and opening.get("value") == "("
        ):
            closing = matching_delimiter_end(tokens, index + 3, "(", ")")
            if closing == -1:
                raise SourceContractFailure(
                    "checks = forAllSystems has balanced parentheses"
                )
            checks_bindings.append({"opening": index + 3, "closing": closing})

    if len(checks_bindings) != 1:
        raise SourceContractFailure(
            "flake defines exactly one checks = forAllSystems binding"
        )

    opening = checks_bindings[0]["opening"]
    closing = checks_bindings[0]["closing"]
    candidates = []
    for index in range(opening + 1, closing):
        token = tokens[index]
        if token["type"] != "punctuation" or token["value"] != "{":
            continue
        end = matching_delimiter_end(tokens, index, "{", "}")
        if end != -1 and defines_direct_git_mcp_check(tokens, index, end):
            candidates.append({"start": index, "end": end})

    if len(candidates) != 1:
        raise SourceContractFailure(
            "checks = forAllSystems has exactly one attrset with a direct git-mcp check"
        )
    return candidates[0]


def defines_direct_git_mcp_check(tokens, start, end):
    brace_depth = 0
    let_depth = 0
    for index in range(start + 1, end):
        token = tokens[index]
        if token["type"] == "punctuation":
            if token["value"] == "{":
                brace_depth += 1
            elif token["value"] == "}":
                brace_depth -= 1
            continue
        if token.get("value") == "let":
            let_depth += 1
            continue
        if token.get("value") == "in" and let_depth > 0:
            let_depth -= 1
            continue
        if (
            brace_depth == 0
            and let_depth == 0
            and token_value(tokens, index - 1) != "."
            and token.get("value") == "git-mcp"
            and token_value(tokens, index + 1) == "="
            and token_value(tokens, index + 2) == "pkgs"
            and token_value(tokens, index + 3) == "."
            and token_value(tokens, index + 4) == "runCommand"
            and token_value(tokens, index + 5) == "git-mcp"
            and token_value(tokens, index + 6) == "{"
        ):
            return True
    return False


def git_mcp_check(source):
    tokens = nix_tokens(source)
    result_attrset = checks_result_attrset(tokens)
    candidates = []
    brace_depth = 0
    parenthesis_depth = 0
    bracket_depth = 0
    let_depth = 0

    for index in range(result_attrset["start"] + 1, result_attrset["end"]):
        token = tokens[index]

        if token["type"] == "punctuation":
            if token["value"] == "{":
                brace_depth += 1
            if token["value"] == "}":
                brace_depth -= 1
            if token["value"] == "(":
                parenthesis_depth += 1
            if token["value"] == ")":
                parenthesis_depth -= 1
            if token["value"] == "[":
                bracket_depth += 1
            if token["value"] == "]":
                bracket_depth -= 1
            continue

        if token["type"] == "identifier" and token["value"] == "let":
            let_depth += 1
            continue
        if token["type"] == "identifier" and token["value"] == "in" and let_depth > 0:
            let_depth -= 1
            continue

        binding = token
        equals = tokens[index + 1] if index + 1 < len(tokens) else {}
        pkgs = tokens[index + 2] if index + 2 < len(tokens) else {}
        dot = tokens[index + 3] if index + 3 < len(tokens) else {}
        run_command = tokens[index + 4] if index + 4 < len(tokens) else {}
        name = tokens[index + 5] if index + 5 < len(tokens) else {}
        attrset = tokens[index + 6] if index + 6 < len(tokens) else {}
        if (
            brace_depth != 0
            or parenthesis_depth != 0
            or bracket_depth != 0
            or let_depth != 0
            or token_value(tokens, index - 1) == "."
            or binding.get("type") != "identifier"
            or binding.get("value") != "git-mcp"
            or equals.get("value") != "="
            or pkgs.get("type") != "identifier"
            or pkgs.get("value") != "pkgs"
            or dot.get("value") != "."
            or run_command.get("type") != "identifier"
            or run_command.get("value") != "runCommand"
            or name.get("type") != "string"
            or name.get("value") != "git-mcp"
            or attrset.get("value") != "{"
        ):
            continue

        attrset_end = matching_attrset_end(tokens, index + 6)
        if attrset_end == -1:
            raise SourceContractFailure(
                "git-mcp check has a balanced runCommand attribute set"
            )
        shell = tokens[attrset_end + 1] if attrset_end + 1 < len(tokens) else {}
        terminator = tokens[attrset_end + 2] if attrset_end + 2 < len(tokens) else {}

        if shell.get("type") != "indented-string":
            raise SourceContractFailure(
                "git-mcp check has a runCommand shell string"
            )
        if terminator.get("value") != ";":
            raise SourceContractFailure(
                "git-mcp check has its runCommand terminator"
            )
        candidates.append(
            {
                "nativeBuildInputs": direct_list_package_entries(
                    source,
                    tokens,
                    direct_native_build_inputs(tokens, index + 6, attrset_end),
                ),
                "shellBody": source[shell["start"] + 2 : shell["end"] - 2],
            }
        )

    if len(candidates) == 0:
        raise SourceContractFailure("checks result defines a direct git-mcp check")
    if len(candidates) != 1:
        raise SourceContractFailure("checks result has an ambiguous git-mcp check")
    return candidates[0]


def shell_heredoc_delimiters(line):
    delimiters = []
    index = 0
    quote = None

    while index < len(line):
        character = line[index]

        if quote is not None:
            if quote == '"' and character == "\\":
                index += 2
            elif character == quote:
                quote = None
                index += 1
            else:
                index += 1
            continue

        if character == "\\":
            index += 2
            continue
        if character in ("'", '"'):
            quote = character
            index += 1
            continue
        if character == "#":
            break
        if not line.startswith("<<", index):
            index += 1
            continue

        index += 2
        strip_tabs = index < len(line) and line[index] == "-"
        if strip_tabs:
            index += 1
        while index < len(line) and line[index].isspace():
            index += 1

        delimiter_quote = line[index] if index < len(line) else ""
        if delimiter_quote in ("'", '"'):
            delimiter_start = index + 1
            index = delimiter_start
            while index < len(line) and line[index] != delimiter_quote:
                index += 1
            if index == len(line):
                raise SourceContractFailure(
                    "git-mcp check has a terminated heredoc delimiter"
                )
            delimiters.append(
                {"value": line[delimiter_start:index], "stripTabs": strip_tabs}
            )
            index += 1
            continue

        delimiter_start = index
        while index < len(line) and not HEREDOC_DELIMITER_END.match(line[index]):
            index += 1
        if index > delimiter_start:
            delimiters.append(
                {"value": line[delimiter_start:index], "stripTabs": strip_tabs}
            )

    return delimiters


def leading_whitespace(line):
    return len(line) - len(line.lstrip(" \t"))


def nix_indented_string_lines(shell_body):
    lines = shell_body.split("\n")
    indentation = None
    for line in lines:
        if not line.strip():
            continue
        current = leading_whitespace(line)
        if indentation is None or current < indentation:
            indentation = current
    if indentation is None:
        return lines
    return [line[min(indentation, leading_whitespace(line)) :] for line in lines]


def executable_shell_lines(shell_body):
    lines = []
    heredoc_delimiters = []

    for line in nix_indented_string_lines(shell_body):
        if heredoc_delimiters:
            strip_tabs = heredoc_delimiters[0]["stripTabs"]
            value = heredoc_delimiters[0]["value"]
            terminator = re.sub(r"^\t+", "", line) if strip_tabs else line
            if terminator == value:
                heredoc_delimiters.pop(0)
            continue

        lines.append(line)
        heredoc_delimiters.extend(shell_heredoc_delimiters(line))

    return lines


def executable_commands(shell_body):
    commands = []
    for line in executable_shell_lines(shell_body):
        line = line.lstrip(" \t")
        if line != "" and not line.startswith("#"):
            commands.append(line)
    return commands


def assert_check_command_sequence(shell_body, commands):
    actual = executable_commands(shell_body)
    if actual != commands:
        raise SourceContractFailure(
            "git-mcp check has an exact executable command sequence"
        )


def assert_git_mcp_check_wiring(source, commands):
    check = git_mcp_check(source)
    native_build_inputs = check["nativeBuildInputs"]
    if not all(entry in native_build_inputs for entry in REQUIRED_NATIVE_BUILD_INPUTS):
        raise SourceContractFailure(
            "git-mcp check has required direct nativeBuildInputs entries"
        )
    assert_check_command_sequence(check["shellBody"], commands)
    return {
        "nativeBuildInputs": native_build_inputs,
        "shellBody": check["shellBody"],
        "commands": executable_commands(check["shellBody"]),
    }


def read_text(path, label):
    try:
        with open(path, "r", encoding="utf-8", newline="") as handle:
            return handle.read()
    except OSError as error:
        raise SourceContractFailure("cannot read %s at %s: %s" % (label, path, error))


def load_cases(fixtures_dir):
    path = os.path.join(fixtures_dir, CASES_FILE)
    try:
        with open(path, "r", encoding="utf-8") as handle:
            data = json.load(handle)
    except OSError as error:
        raise SourceContractFailure("cannot read fixture table %s: %s" % (path, error))
    except ValueError as error:
        raise SourceContractFailure("fixture table %s is not valid JSON: %s" % (path, error))

    if data.get("schemaVersion") != 1:
        raise SourceContractFailure("fixture table %s has an unsupported schemaVersion" % path)
    for key in ("suite", "actualCase", "parseCase", "nativeBuildInputs", "commands", "cases", "parseFixtures"):
        if key not in data:
            raise SourceContractFailure("fixture table %s is missing %s" % (path, key))
    if data["suite"] != SUITE:
        raise SourceContractFailure("fixture table suite is %r, expected %r" % (data["suite"], SUITE))
    return data


def sequence_actual(source, commands):
    result = assert_git_mcp_check_wiring(source, commands)
    return {
        "outcome": "accepted",
        "nativeBuildInputs": result["nativeBuildInputs"],
        "commands": result["commands"],
        "decoyMarkerSelected": DECOY_MARKER in result["shellBody"],
    }


def parse_nix(nix_instantiate, path):
    try:
        result = subprocess.run(
            [nix_instantiate, "--parse", path],
            capture_output=True,
            text=True,
            timeout=120,
        )
    except OSError as error:
        raise SourceContractFailure("cannot start %s: %s" % (nix_instantiate, error))
    except subprocess.TimeoutExpired:
        raise SourceContractFailure("nix-instantiate --parse timed out for %s" % path)
    if result.returncode != 0:
        detail = (result.stderr or result.stdout).strip()
        raise SourceContractFailure(
            "fixture %s is not valid Nix source: %s" % (os.path.basename(path), detail)
        )
    return True


def collect_observations(source_path, fixtures_dir, nix_instantiate):
    data = load_cases(fixtures_dir)
    suite = data["suite"]
    commands = data["commands"]
    observations = []

    actual_source = read_text(source_path, "the actual composition source")
    observations.append(
        {
            "suite": suite,
            "case": data["actualCase"],
            "actual": sequence_actual(actual_source, commands),
        }
    )

    parses = []
    for fixture in data["parseFixtures"]:
        path = os.path.join(fixtures_dir, fixture)
        parse_nix(nix_instantiate, path)
        parses.append({"fixture": fixture, "parses": True})
    observations.append(
        {
            "suite": suite,
            "case": data["parseCase"],
            "actual": {"parses": parses},
        }
    )

    for case in data["cases"]:
        path = os.path.join(fixtures_dir, case["fixture"])
        source = read_text(path, "fixture %s" % case["fixture"])
        mode = case.get("mode")
        if mode == "sequence":
            actual = sequence_actual(source, commands)
        elif mode == "extract":
            check = git_mcp_check(source)
            actual = {
                "outcome": "extracted",
                "shellLines": executable_shell_lines(check["shellBody"]),
            }
        elif mode == "reject":
            try:
                assert_git_mcp_check_wiring(source, commands)
            except SourceContractFailure as error:
                actual = {"outcome": "rejected", "diagnostic": str(error)}
            else:
                raise SourceContractFailure(
                    "fixture %s unexpectedly satisfied the source contract"
                    % case["fixture"]
                )
        else:
            raise SourceContractFailure(
                "fixture %s has unknown mode %r" % (case["fixture"], mode)
            )
        observations.append(
            {"suite": suite, "case": case["name"], "actual": actual}
        )

    return observations


def write_observations(observations, output):
    payload = json.dumps(observations, ensure_ascii=True) + "\n"
    if output is None:
        sys.stdout.write(payload)
        return
    try:
        with open(output, "w", encoding="utf-8") as handle:
            handle.write(payload)
    except OSError as error:
        raise SourceContractFailure("cannot write observations to %s: %s" % (output, error))


def remove_output(output):
    if output is None:
        return
    try:
        os.remove(output)
    except OSError:
        pass


def parse_args(argv):
    parser = argparse.ArgumentParser(
        description="Extract the root Git MCP source contract and emit observations."
    )
    parser.add_argument("--source", required=True, help="actual composition source")
    parser.add_argument(
        "--fixtures",
        default=os.environ.get(
            "NIXTEST_ROOT_GIT_MCP_SOURCE_FIXTURES",
            "tests/nixtest-migration/root/fixtures/git-mcp-source",
        ),
        help="fixture directory containing cases.json",
    )
    parser.add_argument(
        "--nix-instantiate",
        default=os.environ.get("NIXTEST_NIX_INSTANTIATE", "nix-instantiate"),
        help="nix-instantiate executable for parse controls",
    )
    parser.add_argument("--output", default=None, help="observation JSON file")
    return parser.parse_args(argv)


def main(argv=None):
    args = parse_args(argv)
    try:
        observations = collect_observations(
            args.source, args.fixtures, args.nix_instantiate
        )
        write_observations(observations, args.output)
    except SourceContractFailure as error:
        remove_output(args.output)
        print("nixtest-root-git-mcp-source: %s" % error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
