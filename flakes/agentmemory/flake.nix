{
  description = "AgentMemory patched runtime, iii-engine pin, Home Manager module, scripts, and isolated fixtures";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/f0b41a99f28c34ffeaff61d4b419afff0516a923";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/619c39f6eac5d1ed6b8f073a9414baf7034b2356";
    home-manager = {
      url = "github:nix-community/home-manager/6480d7d8533b88c78cc6dcda395ab89cd546e450";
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
  };

  outputs =
    {
      nixpkgs,
      home-manager,
      agentmemory,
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
        import ./checks/default.nix {
          inherit system home-manager nixpkgs;
          overlay = overlays.agentmemory;
          pkgs = pkgsFor system;
          upstreamVersion = agentmemory.packages.${system}.agentmemory.version;
        }
      );
    };
}
