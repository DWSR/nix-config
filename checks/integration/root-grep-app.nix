# Focused root grep.app registration contract check (spec
# nixtest-root-contracts, task 2.14; Requirements 1.1-1.4, 2.1, 2.4,
# 3.1-3.3, 4.1, 4.2, 4.4, 5.1-5.4).
#
# The subject is the actual personal Home Manager configuration. The check
# reads the rendered mcpproxy server list and the OpenCode wrapper entry. It
# never activates the host, builds or executes the grep-app package binary,
# starts mcpproxy, runs a search request, or reads a secret value. Package
# metadata and built executable output stay in the legacy `grep-app-mcp`
# runtime suite.
{
  pkgs,
  nixtest,
  lib ? pkgs.lib,
}:
{
  personal,
}:
let
  adapter = import ../lib/nixtest.nix { inherit pkgs nixtest lib; };
  selector = "root/grep-app";
  manifest = adapter.mkManifest {
    inherit selector;
    modules = [ ../../tests/nixtest-migration/root/grep-app.nix ];
    args = {
      inherit
        lib
        personal
        ;
    };
  };
  manifestFile = pkgs.writeText "nixtest-root-grep-app-manifest.json" manifest.json;
  runner = adapter.mkRunner { inherit selector; };
in
pkgs.runCommand "nixtest-root-grep-app" { } ''
  ${runner} ${manifestFile}
  touch $out
''
