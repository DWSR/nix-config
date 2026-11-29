{
  description = "Fabro VM guest area: boot/image and sandbox wiring, iii engine/worker catalog, Fabro service, shared Postgres, API bridge, and iii projects";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/57f1c8965649ce5bcac5118a0d2e41f1fbdc56e5";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/4fe25e12eb9f4c744966dd3de5a05246cf098601";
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
