{
  description = "Portable Lima hosts, mac/Linux builder roles, dispatch renderer/smoke, and builder operator tools";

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
    # Test-only Nixtest runner source (spec nixtest-area-contracts, task 2.1).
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
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;
      forAllPackageSystems = nixpkgs.lib.genAttrs (systems ++ [ "x86_64-darwin" ]);

      pkgsFor =
        system:
        import nixpkgs {
          inherit system;
          config.allowUnfree = true;
          overlays = [ packages.overlays.unstable-packages ];
        };
    in
    {
      homeManagerModules = {
        lima-vm = ./modules/lima-vm.nix;
        lima-linux-builder = ./modules/lima-linux-builder.nix;
        lima-mac-guest = ./modules/lima-mac-guest.nix;
      };

      darwinModules = {
        mac-builder = ./modules/mac-builder.nix;
        mac-builder-substituters = ./modules/mac-builder-substituters.nix;
        mac-builder-tailscale = ./modules/mac-builder-tailscale.nix;
      };

      nixosModules.linux-builder = ./modules/linux-builder.nix;

      lib = {
        mkFabroDarwinMachines = args: import ./scripts/fabro-darwin-machines.nix args;
        mkFabroDarwinBuildSmoke = args: import ./scripts/fabro-darwin-build-smoke.nix args;
      };

      packages = forAllPackageSystems (
        system:
        let
          pkgs = pkgsFor system;
        in
        {
          mac-builder-deploy = pkgs.callPackage ./scripts/mac-builder-deploy.nix { };
          mac-builder-readiness = pkgs.callPackage ./scripts/mac-builder-readiness.nix { };
          mac-builder-sync-from-1password =
            pkgs.callPackage ./scripts/mac-builder-sync-from-1password.nix
              { };
          mac-builder-tailscale-auth = pkgs.callPackage ./scripts/mac-builder-tailscale-auth.nix { };
          linux-builder-sync-from-1password =
            pkgs.callPackage ./scripts/linux-builder-sync-from-1password.nix
              { };
          linux-builder-live-validate = pkgs.callPackage ./scripts/linux-builder-live-validate.nix { };
          fabro-darwin-machines = pkgs.callPackage ./scripts/fabro-darwin-machines.nix { };
          fabro-darwin-build-smoke = pkgs.callPackage ./scripts/fabro-darwin-build-smoke.nix { };
        }
      );

      checks = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
        in
        import ./checks/default.nix {
          inherit system home-manager nixpkgs;
          inherit pkgs;
        }
        // {
          nixtest-builder-roles = import ./checks/nixtest-builder-roles.nix {
            inherit pkgs nixpkgs nixtest;
            homeManager = home-manager;
          };
          nixtest-lima-vm = import ./checks/nixtest-lima-vm.nix {
            inherit pkgs nixtest;
            homeManager = home-manager;
          };
        }
      );
    };
}
