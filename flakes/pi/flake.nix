{
  description = "Active Pi coding-agent wrapper, instructions, extensions, and RPIV packages";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-26.11";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/nixpkgs-unstable";
    home-manager = {
      url = "github:nix-community/home-manager/release-26.11";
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
    nono = {
      url = "path:../nono";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # Test-only Nixtest runner source (spec nixtest-area-contracts, task 2.7).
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
      pi,
      packages,
      agents,
      nono,
      nixtest,
      nixtest-support,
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
        _module.args.nonoFlake = nono;
        _module.args.agentInstructions = agents.lib.instructions.pi;
        _module.args.agentSkills = agents.lib.skills;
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
          pi-mode-switch = pkgs.callPackage ./pkgs/pi-mode-switch.nix { };
          pi-simplify = pkgs.callPackage ./pkgs/pi-simplify.nix { };
          pi-extension-settings = pkgs.callPackage ./pkgs/pi-extension-settings.nix { };
          pi-powerbar = pkgs.callPackage ./pkgs/pi-powerbar.nix { };
          pi-ralph-wiggum = pkgs.callPackage ./pkgs/pi-ralph-wiggum.nix { };
          pi-usage-extension = pkgs.callPackage ./pkgs/pi-usage-extension.nix { };
          pi-autoresearch = pkgs.callPackage ./pkgs/pi-autoresearch.nix { };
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
              nixtest-support
              ;
            agentInstructions = agents.lib.instructions.pi;
            agentSkills = agents.lib.skills;
            homeManager = home-manager;
          };
        }
      );
    };
}
