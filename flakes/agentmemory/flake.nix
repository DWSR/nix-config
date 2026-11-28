{
  description = "AgentMemory patched runtime, iii-engine pin, Home Manager module, scripts, and isolated fixtures";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/57f1c8965649ce5bcac5118a0d2e41f1fbdc56e5";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/4fe25e12eb9f4c744966dd3de5a05246cf098601";
    home-manager = {
      url = "github:nix-community/home-manager/6eb2d33d1d0c95a37ef6443c88e6c1686012ee8b";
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
