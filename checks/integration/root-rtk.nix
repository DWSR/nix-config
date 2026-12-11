# Focused root RTK host-wiring contract check (spec nixtest-root-contracts,
# task 2.13; Requirements 1.1-1.4, 2.1, 2.4, 3.1-3.3, 4.1, 4.2, 4.4,
# 5.1-5.4).
#
# The subjects are the actual personal Home Manager configuration and the same
# host extended with `programs.opencode-rtk.defaultEnabled = false`. The check
# reads the declared RTK package, plugin, metadata, operator guide, wrapper
# commands, and smoke package. The legacy `rtk-opencode-tests` runtime suite
# keeps the peer assertion negative and wrapper-resolver execution, and the
# area `rtk-opencode-fixture` keeps plugin startup/rewrite behavior.
{
  pkgs,
  nixtest,
  lib ? pkgs.lib,
}:
{
  personal,
  defaultDisabled,
  src,
}:
let
  adapter = import ../lib/nixtest.nix { inherit pkgs nixtest lib; };
  selector = "root/rtk";
  manifest = adapter.mkManifest {
    inherit selector;
    modules = [ ../../tests/nixtest-migration/root/rtk.nix ];
    args = {
      inherit
        lib
        personal
        defaultDisabled
        src
        ;
    };
  };
  manifestFile = pkgs.writeText "nixtest-root-rtk-manifest.json" manifest.json;
  runner = adapter.mkRunner { inherit selector; };
in
pkgs.runCommand "nixtest-root-rtk" { } ''
  ${runner} ${manifestFile}
  touch $out
''
