{
  description = "Portable Lima hosts, mac/Linux builder roles, dispatch renderer/smoke, and builder operator tools";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/57f1c8965649ce5bcac5118a0d2e41f1fbdc56e5";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/4fe25e12eb9f4c744966dd3de5a05246cf098601";
    home-manager = {
      url = "github:nix-community/home-manager/6eb2d33d1d0c95a37ef6443c88e6c1686012ee8b";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    packages = {
      url = "path:../packages";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
    };
  };

  outputs =
    {
      nixpkgs,
      home-manager,
      packages,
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
        import ./checks/default.nix {
          inherit system home-manager nixpkgs;
          pkgs = pkgsFor system;
        }
      );
    };
}
