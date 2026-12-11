# Root-owned Git MCP source-contract Nixtest cases (spec
# nixtest-root-contracts, task 2.10; Requirements 1.1-1.4, 3.1-3.3, 4.1-4.4,
# 5.1-5.3).
#
# The subject is the actual `flake/outputs.nix` composition and the fixed
# source fixtures in `fixtures/git-mcp-source/`. The scanner tokenizes Nix
# source with real string, comment, indented-string, interpolation, and
# shell-heredoc semantics, selects the direct git-mcp runCommand binding, and
# records its direct nativeBuildInputs and executable command order. The
# legacy runtime command order stays in the existing `git-mcp` check; these
# cases never execute the Go or Node suites.
_:
let
  data = builtins.fromJSON (builtins.readFile ./fixtures/git-mcp-source/cases.json);

  sequenceExpected = {
    outcome = "accepted";
    inherit (data) nativeBuildInputs commands;
    decoyMarkerSelected = false;
  };

  expectedFor =
    case:
    if case.mode == "sequence" then
      sequenceExpected
    else if case.mode == "extract" then
      {
        outcome = "extracted";
        inherit (case) shellLines;
      }
    else if case.mode == "reject" then
      {
        outcome = "rejected";
        inherit (case) diagnostic;
      }
    else
      throw "root/git-mcp-source fixture ${case.fixture} has unknown mode ${case.mode}";

  fixtureCases = map (case: {
    inherit (case) name;
    type = "unit";
    expected = expectedFor case;
    actual = null;
  }) data.cases;
in
{
  suites."root/git-mcp-source".tests = [
    {
      name = data.actualCase;
      type = "unit";
      expected = sequenceExpected;
      actual = null;
    }
    {
      name = data.parseCase;
      type = "unit";
      expected = {
        parses = map (fixture: {
          inherit fixture;
          parses = true;
        }) data.parseFixtures;
      };
      actual = null;
    }
  ]
  ++ fixtureCases;
}
