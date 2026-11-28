{
  description = "Portable Lima host modules and their standalone render fixtures";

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

      packages = forAllPackageSystems (system: {
        mac-builder-deploy = (pkgsFor system).callPackage ./scripts/mac-builder-deploy.nix { };
      });

      checks = forAllSystems (
        system:
        import ./checks/default.nix {
          inherit system home-manager;
          pkgs = pkgsFor system;
        }
      );
    };
}
