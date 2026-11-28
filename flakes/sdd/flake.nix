{
  description = "SDD package surface: kiro-spec CLI, cc-sdd scaffolder, Home Manager modules, and shared Kiro prompt assets";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/57f1c8965649ce5bcac5118a0d2e41f1fbdc56e5";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/4fe25e12eb9f4c744966dd3de5a05246cf098601";
    packages = {
      url = "path:../packages";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
    };
  };

  outputs =
    {
      nixpkgs,
      packages,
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
        sdd = import ./overlays/sdd.nix;
      };

      pkgsFor =
        system:
        import nixpkgs {
          inherit system;
          config.allowUnfree = true;
          overlays = [
            packages.overlays.fixed-packages
            packages.overlays.unstable-packages
            overlays.sdd
          ];
        };
    in
    {
      inherit overlays;

      homeManagerModules = {
        cc-sdd = ./modules/cc-sdd.nix;
        kiro-spec = ./modules/kiro-spec.nix;
      };

      lib = {
        mkCcSddInit = import ./scripts/cc-sdd-init.nix;
        paths = {
          agentsCcSdd = ./assets/agents-cc-sdd.md;
          kiroSpecOrchestrator = ./assets/agents/kiro-spec-orchestrator.md;
        };
      };

      packages = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
        in
        {
          inherit (pkgs)
            cc-sdd
            cc-sdd-skills
            kiro-spec
            ;
          cc-sdd-init = import ./scripts/cc-sdd-init.nix {
            inherit pkgs;
            inherit (pkgs) cc-sdd-skills;
          };
        }
      );

      checks = forAllSystems (
        system:
        import ./checks/default.nix {
          pkgs = pkgsFor system;
        }
      );
    };
}
