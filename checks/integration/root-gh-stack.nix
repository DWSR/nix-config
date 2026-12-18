# Focused root GH Stack registration contract check (spec
# nixtest-root-contracts, task 2.14; Requirements 1.1-1.4, 2.1, 2.4,
# 3.1-3.3, 4.1, 4.2, 4.4, 5.1-5.4).
#
# The subject is the actual personal Home Manager configuration and the actual
# `flake/outputs.nix` composition source. The check reads the declared
# `home.mcp.extraServers` entry, the installed gh-stack extension metadata, the
# rendered mcpproxy configuration, and the preserved GitHub upstream.
# Proxy routing, timeout, loopback, package executable, and
# runbook behavior stay in the legacy `gh-stack-mcp` runtime suite.
{
  pkgs,
  nixtest,
  lib ? pkgs.lib,
}:
{
  personal,
  src,
}:
let
  adapter = import ../../flakes/nixtest-support/lib/nixtest.nix { inherit pkgs nixtest lib; };
  selector = "root/gh-stack";
  manifest = adapter.mkManifest {
    inherit selector;
    modules = [ ../../tests/nixtest-migration/root/gh-stack.nix ];
    args = {
      inherit
        lib
        personal
        src
        ;
    };
  };
  manifestFile = pkgs.writeText "nixtest-root-gh-stack-manifest.json" manifest.json;
  runner = adapter.mkRunner { inherit selector; };
in
pkgs.runCommand "nixtest-root-gh-stack" { } ''
  ${runner} ${manifestFile}
  touch $out
''
