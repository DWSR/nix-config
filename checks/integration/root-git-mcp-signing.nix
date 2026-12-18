# Focused root Git MCP signing contract check (spec nixtest-root-contracts,
# task 2.8; Requirements 1.1-1.4, 2.1-2.4, 3.1-3.3, 4.1-4.4, 5.1-5.4).
#
# The check evaluates the actual personal Darwin Home Manager configuration
# and the same host extended with the fixed signing fixture declarations. It
# asserts the enrollment marker, production signer/admin package defaults, the
# exact git-mcp-only signing environment, the adjacent Git/SSH configuration,
# and the accepted 16 KiB SSH-SK application. No host is activated, no admin
# CLI runs, and no secret or private key material is read. The 23 fixed
# negative declarations are evaluated by the lazy companion app
# `nixtest-eval-root-git-mcp-signing`.
{
  pkgs,
  nixtest,
  lib ? pkgs.lib,
}:
{
  personal,
  withSigningFixture,
}:
let
  adapter = import ../../flakes/nixtest-support/lib/nixtest.nix { inherit pkgs nixtest lib; };
  selector = "root/git-mcp-signing";
  manifest = adapter.mkManifest {
    inherit selector;
    modules = [ ../../tests/nixtest-migration/root/git-mcp-signing.nix ];
    args = {
      inherit
        personal
        withSigningFixture
        lib
        ;
    };
  };
  manifestFile = pkgs.writeText "nixtest-root-git-mcp-signing-manifest.json" manifest.json;
  runner = adapter.mkRunner { inherit selector; };
in
pkgs.runCommand "nixtest-root-git-mcp-signing" { } ''
  ${runner} ${manifestFile}
  touch $out
''
