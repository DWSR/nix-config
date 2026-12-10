{
  description = "Fabro CLI pin, Home Manager service module, sync/reconcile tools, and workflow skill";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/24fa04fa841017cb27eb4c30b116ab36c6bc399d";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/478c8314389ef60a6286b825d8ab363ab62f73bd";
    home-manager = {
      url = "github:nix-community/home-manager/475da2fb56cd614867ca5609822d0423463df245";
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

      lib = {
        paths.fabroWorkflowSkill = ./skills/fabro-workflow;
      };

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
          inherit
            system
            nixpkgs
            home-manager
            pkgs
            ;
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
