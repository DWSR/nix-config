# Focused root mac-builder contract check (spec nixtest-root-contracts, task
# 2.2; Requirements 1.1-1.4, 2.1-2.4, 3.1-3.3, 4.1-4.4, 5.1-5.4).
#
# The check evaluates the actual `mac-builder` Darwin configuration and the
# actual personal Home Manager projection through the root Nixtest case module.
# Negative cache-policy cases extend the real host with fixed fixture modules.
# The check runs the pinned Nixtest CLI and writes an output derivation so
# `.drvPath` evaluation and real execution stay distinct.
{
  pkgs,
  nixtest,
  lib ? pkgs.lib,
}:
{
  builder,
  withBuilderFixture,
  personal,
  src,
}:
let
  adapter = import ../lib/nixtest.nix { inherit pkgs nixtest lib; };
  selector = "root/mac-builder";
  manifest = adapter.mkManifest {
    inherit selector;
    modules = [ ../../tests/nixtest-migration/root/mac-builder.nix ];
    args = {
      inherit
        builder
        withBuilderFixture
        personal
        src
        pkgs
        lib
        ;
    };
  };
  manifestFile = pkgs.writeText "nixtest-root-mac-builder-manifest.json" manifest.json;
  runner = adapter.mkRunner { inherit selector; };
in
pkgs.runCommand "nixtest-root-mac-builder" { } ''
  ${runner} ${manifestFile}
  touch $out
''
