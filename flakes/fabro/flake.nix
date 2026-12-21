{
  description = "Fabro CLI pin, Home Manager service module, sync/reconcile tools, and workflow skill";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-26.11";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/nixpkgs-unstable";
    home-manager = {
      url = "github:nix-community/home-manager/release-26.11";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    packages = {
      url = "path:../packages";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
    };
    # Test-only Nixtest runner source (spec nixtest-area-contracts, task 2.2).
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
      home-manager,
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
        fabro = import ./overlays/fabro.nix;
      };

      pkgsFor =
        system:
        import nixpkgs {
          inherit system;
          config.allowUnfree = true;
          overlays = [
            packages.overlays.fixed-packages
            packages.overlays.unstable-packages
            overlays.fabro
          ];
        };

      evaluatorApps = forAllSystems (
        system:
        let
          pkgs = import nixpkgs { inherit system; };
        in
        {
          nixtest-eval-fabro-service = {
            type = "app";
            program = "${import ./scripts/nixtest-eval-fabro-service.nix {
              inherit
                pkgs
                nixpkgs
                home-manager
                system
                ;
              areaRoot = ./.;
              companionPackage = nixtest-support.packages.${system}.nixtest-companion;
            }}";
          };
        }
      );
    in
    {
      inherit overlays;

      apps = evaluatorApps;

      homeManagerModules.fabro = ./modules/fabro.nix;

      packages = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
          fabro-workflows = pkgs.callPackage ./scripts/fabro-workflows/package.nix { };
        in
        {
          fabro-sync-from-1password = pkgs.callPackage ./scripts/fabro-sync-from-1password/package.nix { };
          fabro-tailscale-reconcile = pkgs.callPackage ./scripts/fabro-tailscale-reconcile.nix {
            inherit fabro-workflows;
          };
          inherit fabro-workflows;
          inherit (pkgs) fabro;
        }
      );

      checks = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
        in
        import ./checks/default.nix {
          inherit pkgs;
          root = ./.;
        }
        // {
          nixtest-fabro-service = import ./checks/nixtest-fabro-service.nix {
            inherit
              pkgs
              nixpkgs
              nixtest
              nixtest-support
              system
              ;
            homeManager = home-manager;
          };
        }
      );
    };
}
