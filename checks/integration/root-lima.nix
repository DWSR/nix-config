# Focused root Lima contract check (spec nixtest-root-contracts, task 2.2;
# Requirements 1.1-1.4, 2.1-2.4, 3.1-3.3, 4.1-4.4, 5.1-5.4).
#
# The check evaluates the standalone Mac-guest fixture that the baseline renders
# from the locked `home-manager`/`nixpkgs` inputs and the real
# `lima-mac-guest.nix` module. The personal host no longer instantiates a Lima
# guest, so the module is rendered directly. It never starts or stops Lima and
# never runs a service command. The check runs the pinned Nixtest CLI and writes
# an output derivation so `.drvPath` evaluation and real execution stay
# distinct.
{
  pkgs,
  nixtest,
  lib ? pkgs.lib,
}:
{
  homeManager,
  nixpkgs,
  unstableOverlay,
  macGuestModule,
  guestSystem,
}:
let
  adapter = import ../../flakes/nixtest-support/lib/nixtest.nix { inherit pkgs nixtest lib; };

  guestPkgs = import nixpkgs {
    system = guestSystem;
    overlays = [ unstableOverlay ];
  };

  macGuestUser = "macguest-test";
  macGuestHome = "/Users/${macGuestUser}";

  mkGuest =
    extraModule:
    (homeManager.lib.homeManagerConfiguration {
      pkgs = guestPkgs;
      modules = [
        macGuestModule
        {
          home = {
            username = macGuestUser;
            homeDirectory = macGuestHome;
            stateVersion = "26.05";
          };
        }
        extraModule
      ];
    }).config;

  disabledGuest = mkGuest (_: { });
  enabledGuest = mkGuest (_: {
    virtualisation.limaMacGuest.enable = true;
  });

  selector = "root/lima";
  manifest = adapter.mkManifest {
    inherit selector;
    modules = [ ../../tests/nixtest-migration/root/lima.nix ];
    args = {
      inherit
        disabledGuest
        enabledGuest
        guestSystem
        pkgs
        lib
        ;
    };
  };
  manifestFile = pkgs.writeText "nixtest-root-lima-manifest.json" manifest.json;
  runner = adapter.mkRunner { inherit selector; };
in
pkgs.runCommand "nixtest-root-lima" { } ''
  ${runner} ${manifestFile}
  touch $out
''
