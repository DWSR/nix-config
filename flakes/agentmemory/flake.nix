{
  description = "AgentMemory patched runtime, iii-engine pin, Home Manager module, scripts, and isolated fixtures";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-26.11";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/nixpkgs-unstable";
    home-manager = {
      url = "github:nix-community/home-manager/release-26.11";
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
    # Shared Nixtest evaluator harness, observer, and adapter
    # (flakes/nixtest-support). Local input so the area stays evaluable
    # without the root repository.
    nixtest-support = {
      url = "path:../nixtest-support";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      nixpkgs,
      home-manager,
      agentmemory,
      nixtest,
      nixtest-support,
      ...
    }@inputs:
    let
      systems = [
        "aarch64-darwin"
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
          inherit pkgs;
        }
        // {
          nixtest-module-render = import ./checks/nixtest-module-render.nix {
            inherit
              pkgs
              nixpkgs
              nixtest
              nixtest-support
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
              nixtest-support
              system
              ;
            overlay = overlays.agentmemory;
            upstreamVersion = agentmemory.packages.${system}.agentmemory.version;
          };
        }
      );
    };
}
