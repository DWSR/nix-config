{
  description = "Pinned OpenCode binary and patches, Home Manager OpenCode/nono clients, and the reusable guest web module";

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
    # Agent-facing prose (instructions, subagent prompts, skills) lives in
    # `flakes/agents/`. The area installs those neutral AGENTS.md artifacts;
    # root composes this edge as `inputs.agents.follows = "area-agents"`.
    agents = {
      url = "path:../agents";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    opencode = {
      url = "github:anomalyco/opencode/v1.19.0";
    };
    fenix = {
      url = "github:nix-community/fenix/0b88bfd10f819d000d35d296debe283db89b623b";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # Test-only Nixtest runner source (spec nixtest-area-contracts, task 2.10).
    # Keep this standalone pin at the same immutable revision and `dir=lib`
    # as the root pin; the composed root edge follows the root `nixtest`.
    nixtest.url = "gitlab:TECHNOFAB/nixtest/c4ab29d7964ac1fabca4960aad12fe8c71242077?dir=lib";
  };

  outputs =
    {
      nixpkgs,
      home-manager,
      packages,
      agents,
      opencode,
      fenix,
      nixtest,
      ...
    }:
    let
      systems = [
        "aarch64-darwin"
        "x86_64-darwin"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;

      overlays = {
        opencode = import ./overlays/opencode.nix {
          inherit opencode fenix;
          systemPrompts = agents.lib.modelPrompts;
        };
        diagnostics = import ./overlays/diagnostics.nix;
      };

      pkgsFor =
        system:
        import nixpkgs {
          inherit system;
          config.allowUnfree = true;
          overlays = [
            packages.overlays.fixed-packages
            packages.overlays.unstable-packages
            overlays.opencode
            overlays.diagnostics
          ];
        };

    in
    {
      inherit overlays;

      lib = {
        mkOpencodeNonoFixtures = import ./lib/nono-fixtures.nix;
        mkOpencodeNonoValidate = import ./scripts/opencode-nono-validate.nix;
        paths = {
          opencodeTurnTimestampsPatch = ./overlays/opencode-turn-timestamps.patch;
          opencodeGitFindEarlyExitPatch = ./overlays/opencode-git-find-early-exit.patch;
        };
      };

      homeManagerModules = {
        # The exported module binds the neutral agent assets from the agents
        # area; fixtures import `./modules/opencode.nix` directly and supply
        # their own `home.opencode.agentAssets`.
        opencode =
          { ... }:
          {
            imports = [ ./modules/opencode.nix ];
            home.opencode.agentAssets = agents.lib;
          };
        opencode-nono = ./modules/opencode-nono.nix;
        opencode-rtk = ./modules/opencode-rtk.nix;
        opencode-cost-diagnosis = ./modules/opencode-cost-diagnosis.nix;
        opencode-nono-audit = ./modules/opencode-nono-audit.nix;
        session-compaction = ./modules/session-compaction.nix;
        subagent-context-budget = ./modules/subagent-context-budget.nix;
      };

      nixosModules.opencode-web = ./modules/opencode-web.nix;

      packages = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
        in
        {
          rtk-opencode-validate = pkgs.callPackage ./scripts/rtk-opencode-validate.nix {
            rtk-opencode-smoke-test = pkgs.callPackage ./scripts/rtk-opencode-smoke-test.nix { };
            opencode-cost-report = pkgs.callPackage ./scripts/opencode-cost-report.nix { };
          };
          opencode-nono-audit = pkgs.callPackage ./scripts/opencode-nono-audit.nix { };
        }
        // nixpkgs.lib.optionalAttrs (system != "x86_64-darwin") {
          inherit (pkgs) opencode-pinned;
        }
        // nixpkgs.lib.optionalAttrs (system == "aarch64-darwin") {
          # fenix's pinned rust toolchain and upstream's packed nixpkgs do
          # not evaluate for the other systems; the checks stay absent rather
          # than reporting a false pass.
          inherit (pkgs) nono;
          opencode-nono-validate = pkgs.callPackage ./scripts/opencode-nono-validate.nix { };
          opencode-nono-smoke-test = pkgs.callPackage ./scripts/opencode-nono-smoke-test.nix { };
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
            nixpkgs
            home-manager
            ;
          root = ./.;
          agentAssets = agents.lib;
          inherit pkgs;
        }
        // {
          nixtest-rtk-module = import ./checks/nixtest-rtk-module.nix {
            inherit
              pkgs
              nixpkgs
              nixtest
              system
              ;
            agentAssets = agents.lib;
            homeManager = home-manager;
          };
          nixtest-subagent-context-budget-module =
            import ./checks/nixtest-subagent-context-budget-module.nix
              {
                inherit pkgs nixtest;
              };
        }
        // nixpkgs.lib.optionalAttrs (system == "aarch64-darwin") {
          nixtest-nono-module = import ./checks/nixtest-nono-module.nix {
            inherit
              pkgs
              nixpkgs
              nixtest
              system
              ;
            agentAssets = agents.lib;
            homeManager = home-manager;
          };
        }
      );
    };
}
