# Fixed Git MCP signing declaration for one root contract case (spec
# nixtest-root-contracts, task 2.8; Requirements 1.1-1.4, 2.1-2.4, 5.1-5.4).
#
# The module extends the actual personal Darwin host with the locked fixture
# enrollment and the named case overrides. It never supplies key material or
# activates the host; the signer and admin packages stay the production
# option defaults unless a negative case replaces them with a raw value to
# exercise the option type check.
{
  case,
  sshPublicKey ? null,
}:
{ lib, ... }:
let
  fixture = builtins.fromJSON (builtins.readFile ./cases.json);
  matching = builtins.filter (candidate: candidate.fixture == case) fixture.cases;
  caseData =
    if matching == [ ] then
      throw "git-mcp-signing fixture case '${case}' is not declared"
    else
      builtins.head matching;
  overrides = caseData.overrides or { };
  rawPackages = caseData.rawPackages or { };
  declaration =
    fixture.fixtureEnrollment
    // overrides
    // (if sshPublicKey == null then { } else { inherit sshPublicKey; })
    // rawPackages;
in
{
  home-manager.users.brandonmcnama.home.mcp.enable = caseData.mcpEnabled or true;
  home-manager.users.brandonmcnama.home.mcp.gitMcpSigning = lib.mkForce declaration;
}
