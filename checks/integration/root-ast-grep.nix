# Focused root ast-grep package and registration contract check (spec
# nixtest-root-contracts, task 2.15; Requirements 1.1-1.4, 2.1, 2.4,
# 3.1-3.3, 4.1, 4.2, 4.4, 5.1-5.4).
#
# The subjects are the actual personal Home Manager configuration, the actual
# root package selection, and the actual `flake/outputs.nix` composition
# source. The check reads the rendered mcpproxy server list, the declared
# `home.mcp.extraServers` entry, pure Nix package
# identity/source values, and the declarative `ast-grep-mcp` selector wiring.
# It never activates the host, builds or executes the package binary, runs
# `--help`, starts mcpproxy, or reads a secret value. Built executable output
# and the `--help` smoke path stay in the legacy `ast-grep-mcp` runtime suite.
{
  pkgs,
  nixtest,
  lib ? pkgs.lib,
}:
{
  personal,
  astGrepPackage,
  src,
}:
let
  adapter = import ../../flakes/nixtest-support/lib/nixtest.nix { inherit pkgs nixtest lib; };
  selector = "root/ast-grep";
  manifest = adapter.mkManifest {
    inherit selector;
    modules = [ ../../tests/nixtest-migration/root/ast-grep.nix ];
    args = {
      inherit
        lib
        personal
        astGrepPackage
        src
        ;
    };
  };
  manifestFile = pkgs.writeText "nixtest-root-ast-grep-manifest.json" manifest.json;
  runner = adapter.mkRunner { inherit selector; };
in
pkgs.runCommand "nixtest-root-ast-grep" { } ''
  ${runner} ${manifestFile}
  touch $out
''
