# Focused root Fly source-input contract check (spec nixtest-root-contracts,
# task 2.16; Requirements 1.1-1.4, 2.1, 2.4, 3.1-3.3, 4.1, 4.2, 4.4,
# 5.1-5.4).
#
# The subjects are the actual `tests/fly-app/deploy.test.js` source, the
# actual consumer fixture and root lock files, and the actual
# `flake/outputs.nix` composition. The check reads those sources only.
# Loopback deployment, credential handling, publication, reconciliation, stub
# deploy execution, and Fly runtime behavior stay in the native Linux runtime
# lane; this check does not evaluate a deployment script, start a loopback
# server, build a package, or read a secret value.
{
  pkgs,
  nixtest,
  lib ? pkgs.lib,
}:
{
  nixpkgsRev,
  nixpkgsNarHash,
  src,
}:
let
  adapter = import ../../flakes/nixtest-support/lib/nixtest.nix { inherit pkgs nixtest lib; };
  selector = "root/fly-source";
  manifest = adapter.mkManifest {
    inherit selector;
    modules = [ ../../tests/nixtest-migration/root/fly-source.nix ];
    args = {
      inherit
        lib
        src
        nixpkgsRev
        nixpkgsNarHash
        ;
    };
  };
  manifestFile = pkgs.writeText "nixtest-root-fly-source-manifest.json" manifest.json;
  runner = adapter.mkRunner { inherit selector; };
in
pkgs.runCommand "nixtest-root-fly-source" { } ''
  ${runner} ${manifestFile}
  touch $out
''
