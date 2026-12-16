{
  description = "Active Pi coding-agent wrapper, instructions, extensions, and RPIV packages";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/a9fa3df918792cfe4c63b20626d8ce511b9328b5";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/9166c1c574e359658c018c4a8a852ded7e553a18";
    home-manager = {
      url = "github:nix-community/home-manager/5c6bfac978daf0f4a5654229381c03e61343229e";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # Official Pi flake. It packages the CLI from source and exports no Home
    # Manager module, so `modules/coding-agent.nix` owns the wrapper.
    pi = {
      url = "github:earendil-works/pi/v1.10.0";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    packages = {
      url = "path:../packages";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
    };
    # Agent-facing prose (managed instructions and the Kiro orchestrator
    # prompt) lives in `flakes/agents/`. Root composes this edge as
    # `inputs.agents.follows = "area-agents"`.
    agents = {
      url = "path:../agents";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # Test-only Nixtest runner source (spec nixtest-area-contracts, task 2.7).
    # Keep this standalone pin at the same immutable revision and `dir=lib`
    # as the root pin; the composed root edge follows the root `nixtest`.
    nixtest.url = "gitlab:TECHNOFAB/nixtest/c4ab29d7964ac1fabca4960aad12fe8c71242077?dir=lib";
  };

  outputs =
    {
      nixpkgs,
      home-manager,
      pi,
      packages,
      agents,
      nixtest,
      ...
    }:
    let
      systems = [
        "aarch64-darwin"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;

      pkgsFor =
        system:
        import nixpkgs {
          inherit system;
          config.allowUnfree = true;
          overlays = [
            packages.overlays.fixed-packages
            packages.overlays.unstable-packages
          ];
        };

      piModule = {
        imports = [
          ./modules/coding-agent.nix
          ./modules/pi.nix
        ];
        _module.args.piFlake = pi;
        _module.args.agentInstructions = agents.lib.instructions.pi;
        _module.args.kiroSpecOrchestrator = agents.lib.agents.kiro-spec-orchestrator;
      };

      piPackagesFor =
        system:
        let
          pkgs = pkgsFor system;
        in
        {
          pi-mcpproxy-go = pkgs.callPackage ./pkgs/pi-mcpproxy-go.nix {
            src = ./extensions/pi-mcpproxy-go;
          };
          pi-subagents = pkgs.callPackage ./pkgs/pi-subagents.nix { };
          pi-plan = pkgs.callPackage ./pkgs/pi-plan.nix { };
          pi-nord = pkgs.callPackage ./pkgs/pi-nord.nix { };
          pi-lens = pkgs.callPackage ./pkgs/pi-lens.nix { };
          rpiv-todo = pkgs.callPackage ./pkgs/rpiv-todo.nix { };
          rpiv-ask-user-question = pkgs.callPackage ./pkgs/rpiv-ask-user-question.nix { };
          ponytail = pkgs.callPackage ./pkgs/ponytail.nix { };
        };
    in
    {
      homeManagerModules.pi = piModule;

      packages = forAllSystems piPackagesFor;

      checks = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
          darwinPkgs = pkgsFor "aarch64-darwin";
          piPackages = piPackagesFor system;
        in
        import ./checks/default.nix {
          inherit pkgs piPackages;
        }
        // {
          nixtest-module-render = import ./checks/nixtest-module-render.nix {
            inherit
              pkgs
              darwinPkgs
              system
              piModule
              piPackages
              nixtest
              ;
            agentInstructions = agents.lib.instructions.pi;
            homeManager = home-manager;
          };
        }
      );
    };
}
