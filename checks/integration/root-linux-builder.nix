# Focused root Linux builder contract check (spec nixtest-root-contracts, task
# 2.1; Requirements 1.1-1.4, 2.1-2.4, 3.1-3.3, 4.1-4.4, 5.1-5.4).
#
# The check evaluates the actual `linux-builder` NixOS configuration and the
# actual personal Darwin configuration (with the committed fixture host-key pin)
# through the root Nixtest case module. Negative cases extend those same hosts
# with fixed fixtures. The check runs the pinned Nixtest CLI and writes an
# output derivation so `.drvPath` evaluation and real execution stay distinct.
{
  pkgs,
  nixtest,
  lib ? pkgs.lib,
}:
{
  builder,
  personal,
  withBuilderFixture,
  withPersonalFixture,
  src,
}:
let
  adapter = import ../lib/nixtest.nix { inherit pkgs nixtest lib; };
  selector = "root/linux-builder";
  manifest = adapter.mkManifest {
    inherit selector;
    modules = [ ../../tests/nixtest-migration/root/linux-builder.nix ];
    args = {
      inherit
        builder
        personal
        withBuilderFixture
        withPersonalFixture
        src
        pkgs
        lib
        ;
    };
  };
  manifestFile = pkgs.writeText "nixtest-root-linux-builder-manifest.json" manifest.json;
  runner = adapter.mkRunner { inherit selector; };
in
pkgs.runCommand "nixtest-root-linux-builder" { } ''
  ${runner} ${manifestFile}
  touch $out
''
