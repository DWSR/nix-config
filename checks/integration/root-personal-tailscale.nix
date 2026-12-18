# Focused root personal Tailscale contract check (spec nixtest-root-contracts,
# task 2.4; Requirements 1.1-1.4, 3.1-3.3, 4.1, 4.2, 4.4, 5.1-5.4).
#
# The check evaluates the actual personal Home Manager configuration
# (`darwinConfigurations."Brandons-MacBook-Pro"`) through the same common
# imports the legacy Node suite exercises. It asserts the dormant Tailscale
# Serve namespace without activating the host, running a service command, or
# reading a secret. The check runs the pinned Nixtest CLI and writes an output
# derivation so `.drvPath` evaluation and real execution stay distinct.
{
  pkgs,
  nixtest,
  lib ? pkgs.lib,
}:
{
  root,
  personal,
}:
let
  adapter = import ../../flakes/nixtest-support/lib/nixtest.nix { inherit pkgs nixtest lib; };
  selector = "root/personal-tailscale";
  manifest = adapter.mkManifest {
    inherit selector;
    modules = [ ../../tests/nixtest-migration/root/personal-tailscale.nix ];
    args = {
      inherit
        root
        personal
        lib
        ;
    };
  };
  manifestFile = pkgs.writeText "nixtest-root-personal-tailscale-manifest.json" manifest.json;
  runner = adapter.mkRunner { inherit selector; };
in
pkgs.runCommand "nixtest-root-personal-tailscale" { } ''
  ${runner} ${manifestFile}
  touch $out
''
