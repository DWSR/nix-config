{
  description = "LiteLLM catalog, gateway, HM agent, affinity bridge, Prisma overlay, and schema/init artifacts";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/24fa04fa841017cb27eb4c30b116ab36c6bc399d";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/619c39f6eac5d1ed6b8f073a9414baf7034b2356";
    home-manager = {
      url = "github:nix-community/home-manager/475da2fb56cd614867ca5609822d0423463df245";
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
