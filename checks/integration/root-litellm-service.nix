# Focused root LiteLLM service render contract check (spec
# nixtest-root-contracts, task 2.7; Requirements 1.1-1.4, 2.1, 3.1-3.3, 4.1-4.4,
# 5.1-5.3).
#
# The check evaluates the real `flakes/litellm/home-manager.nix` module through
# a Home Manager fixture built from the locked `home-manager`/nixpkgs inputs,
# the fixed-packages overlay, and a stand-in `home.mcp.keychainSecrets` option.
# It asserts the actual launchd agent, wrapper, rendered settings, activation,
# and the `fabro-vm` guest service projection. No service starts, no host is
# activated, and no secret value is read. The three negative evaluator cases
# are owned by the lazy companion app `nixtest-eval-root-litellm-service`.
{
  pkgs,
  nixtest,
  lib ? pkgs.lib,
}:
{
  homeManager,
  nixpkgs,
  fixedPackagesOverlay,
  litellmModule,
  root,
  guest,
}:
let
  adapter = import ../../flakes/nixtest-support/lib/nixtest.nix { inherit pkgs nixtest lib; };

  homePkgs = import nixpkgs {
    system = pkgs.stdenv.hostPlatform.system;
    overlays = [ fixedPackagesOverlay ];
  };

  fakeMcp =
    { lib, ... }:
    {
      options.home.mcp.keychainSecrets = lib.mkOption {
        type = lib.types.attrsOf lib.types.str;
        default = { };
      };
    };

  litellmUser = "litellm-test";

  baseModule =
    { pkgs, lib, ... }:
    {
      home.username = litellmUser;
      home.homeDirectory = "/Users/${litellmUser}";
      home.stateVersion = "26.05";
      home.packages = lib.mkForce [ ];
      programs.litellm.package = pkgs.writeShellScriptBin "litellm" "exit 0";
    };

  mkHome =
    {
      extraModules ? [ ],
      keychainSecrets ? {
        "litellm-master-key" = "fixture-placeholder";
      },
    }:
    (homeManager.lib.homeManagerConfiguration {
      pkgs = homePkgs;
      modules = [
        litellmModule
        fakeMcp
        baseModule
        {
          home.mcp.keychainSecrets = keychainSecrets;
        }
      ]
      ++ extraModules;
    }).config;

  selector = "root/litellm-service";
  manifest = adapter.mkManifest {
    inherit selector;
    modules = [ ../../tests/nixtest-migration/root/litellm-service.nix ];
    args = {
      inherit
        lib
        root
        guest
        mkHome
        ;
    };
  };
  manifestFile = pkgs.writeText "nixtest-root-litellm-service-manifest.json" manifest.json;
  runner = adapter.mkRunner { inherit selector; };
in
pkgs.runCommand "nixtest-root-litellm-service" { } ''
  ${runner} ${manifestFile}
  touch $out
''
