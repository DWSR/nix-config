{
  description = "LiteLLM catalog, gateway, HM agent, affinity bridge, Prisma overlay, and schema/init artifacts";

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
