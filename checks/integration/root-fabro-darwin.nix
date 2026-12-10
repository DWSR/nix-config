# Focused root Fabro Darwin contract check (spec nixtest-root-contracts, task
# 2.2; Requirements 1.1-1.4, 2.1-2.4, 3.1-3.3, 4.1-4.4, 5.1-5.4).
#
# The check evaluates the actual `fabro-vm` NixOS configuration and the actual
# `mac-builder` Darwin configuration through the root Nixtest case module. The
# disabled-dispatch case extends the real guest with a fixed fixture module.
# The live validator and sandbox sources are read as static source contracts;
# no renderer, smoke command, validator, or auth wrapper is executed. The check
# runs the pinned Nixtest CLI and writes an output derivation so `.drvPath`
# evaluation and real execution stay distinct.
{
  pkgs,
  nixtest,
  lib ? pkgs.lib,
}:
{
  guest,
  withGuestFixture,
  builder,
  tailscaleDefaultPackage,
  macBuilderDeploy,
  macBuilderReadiness,
  src,
}:
let
  adapter = import ../lib/nixtest.nix { inherit pkgs nixtest lib; };
  selector = "root/fabro-darwin";
  manifest = adapter.mkManifest {
    inherit selector;
    modules = [ ../../tests/nixtest-migration/root/fabro-darwin.nix ];
    args = {
      inherit
        guest
        withGuestFixture
        builder
        tailscaleDefaultPackage
        macBuilderDeploy
        macBuilderReadiness
        src
        pkgs
        lib
        ;
    };
  };
  manifestFile = pkgs.writeText "nixtest-root-fabro-darwin-manifest.json" manifest.json;
  runner = adapter.mkRunner { inherit selector; };
in
pkgs.runCommand "nixtest-root-fabro-darwin" { } ''
  ${runner} ${manifestFile}
  touch $out
''
