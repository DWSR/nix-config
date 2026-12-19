{
  description = "Fabro VM guest area: boot/image and sandbox wiring, iii engine/worker catalog, Fabro service, shared Postgres, API bridge, and iii projects";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-26.11";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/nixpkgs-unstable";
    packages = {
      url = "path:../packages";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
    };
    # Test-only Nixtest runner source (spec nixtest-area-contracts, task 2.3).
    # Keep this standalone pin at the same immutable revision and `dir=lib`
    # as the root pin; the composed root edge follows the root `nixtest`.
    nixtest.url = "gitlab:TECHNOFAB/nixtest/c4ab29d7964ac1fabca4960aad12fe8c71242077?dir=lib";
    # Shared Nixtest evaluator harness (flakes/nixtest-support). Local input so
    # the area stays evaluable without the root repository.
    nixtest-support = {
      url = "path:../nixtest-support";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      nixpkgs,
      packages,
      nixtest,
      nixtest-support,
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

      # Task 1.1/1.2 package and offline reference image. The image artifacts
      # are the delivery platform's (`aarch64-linux`) even when evaluated from
      # darwin, and `image.nix` exposes the archive and its documented
      # manifest identity together.
      sandboxPodman = (pkgsFor "aarch64-linux").callPackage ./sandbox-podman/package.nix { };
      sandboxPodmanImage = (pkgsFor "aarch64-linux").callPackage ./sandbox-podman/image.nix {
        inherit sandboxPodman;
      };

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

      evaluatorApps = forAllSystems (
        system:
        let
          pkgs = import nixpkgs { inherit system; };
        in
        {
          nixtest-eval-sandbox-pin = {
            type = "app";
            program = "${import ./scripts/nixtest-eval-sandbox-pin.nix {
              inherit pkgs;
              areaRoot = ./.;
              harnessPath = nixtest-support.lib.pythonPath;
            }}";
          };
        }
      );
    in
    {
      inherit overlays;

      apps = evaluatorApps;

      packages.aarch64-linux = {
        sandbox-podman = sandboxPodman;
        sandbox-podman-image = sandboxPodmanImage.archive;
        sandbox-podman-image-digest = sandboxPodmanImage.digest;
      };

      nixosModules = {
        boot = ./boot.nix;
        image = ./image.nix;
        sandbox = ./sandbox.nix;
        sandbox-image = ./sandbox-image.nix;
        fabro = ./fabro.nix;
        fabro-api-bridge = ./api-bridge.nix;
        postgres = ./postgres.nix;
        iii = ./iii.nix;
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
        let
          pkgs = pkgsFor system;
        in
        import ./checks/default.nix {
          inherit nixpkgs;
          inherit pkgs;
          iiiOverlay = overlays.iii;
        }
        // {
          nixtest-sandbox-loader = import ./checks/nixtest-sandbox-loader.nix {
            inherit
              pkgs
              nixpkgs
              nixtest
              nixtest-support
              ;
          };
          nixtest-sandbox-pin = import ./checks/nixtest-sandbox-pin.nix {
            inherit
              pkgs
              nixpkgs
              nixtest
              nixtest-support
              ;
          };
          nixtest-sandbox-rules = import ./checks/nixtest-sandbox-rules.nix {
            inherit
              pkgs
              nixpkgs
              nixtest
              nixtest-support
              ;
          };
        }
      );
    };
}
