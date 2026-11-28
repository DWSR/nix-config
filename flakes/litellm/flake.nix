{
  description = "LiteLLM catalog, gateway, HM agent, affinity bridge, Prisma overlay, and schema/init artifacts";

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
        "x86_64-darwin"
        "aarch64-linux"
      ];
      inherit (nixpkgs) lib;
      forAllSystems = lib.genAttrs systems;

      catalogModule = import ./catalog.nix { inherit lib; };

      overlays = {
        litellm-db = import ./litellm-db-overlay.nix;
        litellm-db-unstable =
          final: _prev:
          let
            unstable = final.unstable.extend (import ./litellm-db-overlay.nix);
          in
          {
            litellm-db-unstable = unstable.litellm-db;
            litellm-prisma-cli-unstable = unstable.litellm-prisma-cli;
            litellm-prisma-engines-unstable = unstable.litellm-prisma-engines;
            litellm-prisma-client-unstable = unstable.litellm-prisma-client;
          };
      };

      pkgsFor =
        system:
        import nixpkgs {
          inherit system;
          config.allowUnfree = true;
          overlays = [
            packages.overlays.fixed-packages
            packages.overlays.unstable-packages
            overlays.litellm-db
            overlays.litellm-db-unstable
          ];
        };
    in
    {
      inherit overlays;

      lib = {
        inherit (catalogModule) mkCatalog catalog;
      };

      homeManagerModules.litellm = ./home-manager.nix;

      nixosModules = {
        litellm = ./litellm.nix;
        litellm-db = ./litellm-db.nix;
      };

      checks = forAllSystems (
        system:
        import ./checks/default.nix {
          inherit
            system
            nixpkgs
            home-manager
            packages
            ;
          inherit (catalogModule) catalog mkCatalog;
          pkgs = pkgsFor system;
        }
      );
    };
}
