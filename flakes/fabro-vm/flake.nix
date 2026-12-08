{
  description = "Fabro VM guest area: boot/image and sandbox wiring, iii engine/worker catalog, Fabro service, shared Postgres, API bridge, and iii projects";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/24fa04fa841017cb27eb4c30b116ab36c6bc399d";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/619c39f6eac5d1ed6b8f073a9414baf7034b2356";
    packages = {
      url = "path:../packages";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
    };
  };

  outputs =
    {
      nixpkgs,
      packages,
      ...
    }:
    let
      systems = [
        "aarch64-darwin"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;

      overlays = {
        iii = import ./overlays/iii.nix { };
      };

      sandboxArtifacts = import ./lib/sandbox-artifacts.nix;
      sandboxPins = import ./lib/sandbox-pins.nix;

      pkgsFor =
        system:
        import nixpkgs {
          inherit system;
          config.allowUnfree = true;
          overlays = [
            packages.overlays.unstable-packages
            overlays.iii
          ];
        };
    in
    {
      inherit overlays;

      nixosModules = {
        boot = ./boot.nix;
        image = ./image.nix;
        sandbox = ./sandbox.nix;
        sandbox-image = ./sandbox-image.nix;
        fabro = ./fabro.nix;
        fabro-api-bridge = ./api-bridge.nix;
        postgres = ./postgres.nix;
        iii = ./iii.nix;
        iii-console = ./iii-console.nix;
        iii-software-factory = ./iii-software-factory.nix;
      };

      lib = {
        mkIiiPackagesCheck = args: import ./checks/iii-packages.nix args;

        # Pure lock-edge resolution for the pinned sandbox image builder.
        inherit sandboxPins;

        # Shared constructors for the archive/digest/smoke/verify artifacts;
        # root's published package selectors and the area fixtures call these
        # instead of each re-importing the scripts.
        inherit (sandboxArtifacts) mkSandboxArtifacts mkSandboxSmoke mkSandboxVerify;

        # Neutral subject report and offline verify executable for the
        # sandbox checks. Root builds the same subject from the live guest.
        mkSandboxSubject =
          args:
          import ./lib/sandbox-subject.nix (
            {
              inherit (nixpkgs) lib;
            }
            // args
          );
        mkSandboxVerifyFixture = args: import ./checks/lib/sandbox-verify-fixture.nix args;
      };

      # Area-only Linux artifact for the private Podman sandbox adapter
      # (spec iii-podman-sandbox, task 1.1). The worker and its fixed guest
      # helper are built together; the output stays out of the official iii
      # worker catalog, the deployed guest, and the host configuration.
      packages = {
        aarch64-linux = {
          sandbox-podman = (pkgsFor "aarch64-linux").callPackage ./sandbox-podman/package.nix { };
        };
      };

      checks = forAllSystems (
        system:
        import ./checks/default.nix {
          inherit nixpkgs;
          pkgs = pkgsFor system;
          iiiOverlay = overlays.iii;
        }
      );
    };
}
