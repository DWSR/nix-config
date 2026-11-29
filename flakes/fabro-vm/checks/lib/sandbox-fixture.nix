# Neutral NixOS instantiation of the exported sandbox modules
# (flakes/fabro-vm/sandbox-image.nix and sandbox.nix) for the standalone
# rules and loader fixtures. No root guest, machine config, credentials, or
# personal host values are imported: the fixture supplies its own packages,
# sops template path, flake-input sources, and image builder.
{ pkgs, nixpkgs }:
let
  inherit (pkgs) lib;

  neutralCatalog = {
    defaultModel = "fabro-fixture-model";
    models = {
      fabro-fixture-model = {
        name = "Fabro Fixture Model";
      };
    };
  };

  fixtureSource = pkgs.runCommand "sandbox-fixture-source" { } ''
    mkdir -p "$out"
  '';

  fixtureOverlay = final: _prev: {
    fabro = final.runCommand "fabro-fixture" { meta.mainProgram = "fabro"; } ''
      mkdir -p "$out/bin"
      printf '#!/bin/sh\nexit 0\n' >"$out/bin/fabro"
      chmod +x "$out/bin/fabro"
    '';
    kiro-spec = final.runCommand "kiro-spec-fixture" { } ''
      mkdir -p "$out/bin"
      printf '#!/bin/sh\nexit 0\n' >"$out/bin/kiro-spec"
      chmod +x "$out/bin/kiro-spec"
    '';
    # A stand-in image builder captures the arguments the sandbox-image
    # module passes (name, tag, config, copyToRoot) without fetching the
    # pinned nix-snapshotter graph. The root real-guest subject exercises
    # the actual builder; the area fixture proves the module wiring.
    nix-snapshotter = {
      buildImage =
        args:
        final.runCommand "nix-image-fixture.tar"
          {
            passthru.imageArgs = args;
          }
          ''
            mkdir -p "$out"
          '';
    };
  };

  fixturePkgs = import nixpkgs {
    system = "aarch64-linux";
    config.allowUnfree = true;
    overlays = [ fixtureOverlay ];
  };

  fixture =
    (nixpkgs.lib.nixosSystem {
      system = "aarch64-linux";
      specialArgs = {
        flakeInputSources = [ fixtureSource ];
        litellmFabroCatalog = neutralCatalog;
      };
      modules = [
        ../../sandbox-image.nix
        ../../sandbox.nix
        ../../fabro.nix
        {
          options.sops.templates."fabro-env".path = lib.mkOption {
            type = lib.types.str;
          };

          config = {
            nixpkgs.pkgs = fixturePkgs;
            system.stateVersion = "26.05";

            # The root guest gets this option from sops-nix; the fixture only
            # needs a declared, neutral rendered-env path.
            sops.templates."fabro-env".path = "/run/secrets/fabro-env";

            fabro.server = {
              webUrl = "https://fabro-fixture.invalid";
              githubAllowedUsernames = [ "fixture-user" ];
            };
          };
        }
      ];
    }).config;

  subject = import ../../lib/sandbox-subject.nix {
    inherit lib;
    pkgs = fixturePkgs;
    config = fixture;
  };
in
{
  inherit subject;
  report = pkgs.writeText "sandbox-fixture-subject.json" (builtins.toJSON subject);
}
