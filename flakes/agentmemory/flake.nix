{
  description = "AgentMemory patched runtime, iii-engine pin, Home Manager module, scripts, and isolated fixtures";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/24fa04fa841017cb27eb4c30b116ab36c6bc399d";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/478c8314389ef60a6286b825d8ab363ab62f73bd";
    home-manager = {
      url = "github:nix-community/home-manager/475da2fb56cd614867ca5609822d0423463df245";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    agentmemory = {
      url = "github:DWSR/agentmemory";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    packages = {
      url = "path:../packages";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
    };
    # Test-only Nixtest runner source (spec nixtest-area-contracts, task 2.6).
    # Keep this standalone pin at the same immutable revision and `dir=lib`
    # as the root pin; the composed root edge follows the root `nixtest`.
    nixtest.url = "gitlab:TECHNOFAB/nixtest/c4ab29d7964ac1fabca4960aad12fe8c71242077?dir=lib";
  };

  outputs =
    {
      nixpkgs,
      home-manager,
      agentmemory,
      nixtest,
      ...
    }@inputs:
    let
      systems = [
        "aarch64-darwin"
        "x86_64-darwin"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;

      overlays = {
        agentmemory =
          final: prev:
          (import ./pkgs/agentmemory.nix { inherit inputs; } final prev)
          // (import ./pkgs/iii-engine.nix { } final prev)
          // (import ./pkgs/obsidian-importer-deps.nix final prev);
      };

      pkgsFor =
        system:
        import nixpkgs {
          inherit system;
          config.allowUnfree = true;
          overlays = [
            inputs.packages.overlays.fixed-packages
            inputs.packages.overlays.unstable-packages
            overlays.agentmemory
          ];
        };

      importerDefaults = {
        bearerReference = "agentmemory-bearer";
        restEndpoint = "http://127.0.0.1:3111";
        keychainPath = null;
      };
    in
    {
      inherit overlays;

      homeManagerModules.agentmemory = ./modules/agentmemory.nix;

      lib.mkObsidianImporter = ./scripts/agentmemory-import-obsidian.nix;

      packages = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
        in
        {
          inherit (pkgs)
            agentmemory
            iii-engine
            obsidian-importer-deps
            ;
          agentmemory-import-obsidian = pkgs.callPackage ./scripts/agentmemory-import-obsidian.nix importerDefaults;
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
            home-manager
            nixpkgs
            pkgs
            ;
          overlay = overlays.agentmemory;
          upstreamVersion = agentmemory.packages.${system}.agentmemory.version;
        }
        // {
          nixtest-module-render = import ./checks/nixtest-module-render.nix {
            inherit
              pkgs
              nixpkgs
              nixtest
              system
              ;
            homeManager = home-manager;
            overlay = overlays.agentmemory;
          };
          nixtest-package-contract = import ./checks/nixtest-package-contract.nix {
            inherit
              pkgs
              nixpkgs
              nixtest
              system
              ;
            overlay = overlays.agentmemory;
            upstreamVersion = agentmemory.packages.${system}.agentmemory.version;
          };
        }
      );
    };
}
