{
  description = "Fabro CLI pin, Home Manager service module, sync/reconcile tools, and workflow skill";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/a9fa3df918792cfe4c63b20626d8ce511b9328b5";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/9166c1c574e359658c018c4a8a852ded7e553a18";
    home-manager = {
      url = "github:nix-community/home-manager/5c6bfac978daf0f4a5654229381c03e61343229e";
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
  };

  outputs =
    {
      nixpkgs,
      home-manager,
      packages,
      nixtest,
      ...
    }:
    let
      systems = [
        "aarch64-darwin"
        "x86_64-darwin"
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
        in
        {
          fabro-sync-from-1password = import ./scripts/fabro-sync-from-1password.nix { inherit pkgs; };
          fabro-tailscale-reconcile = pkgs.callPackage ./scripts/fabro-tailscale-reconcile.nix { };
        }
        # Upstream publishes no x86_64-darwin release artifact; the module
        # fixture uses a neutral package and the sync/reconcile tools still
        # evaluate there.
        // nixpkgs.lib.optionalAttrs (system != "x86_64-darwin") {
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
              system
              ;
            homeManager = home-manager;
          };
        }
      );
    };
}
