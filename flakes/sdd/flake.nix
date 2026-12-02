{
  description = "SDD package surface: kiro-spec CLI, cc-sdd scaffolder, Home Manager modules, and shared Kiro prompt assets";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/24fa04fa841017cb27eb4c30b116ab36c6bc399d";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/619c39f6eac5d1ed6b8f073a9414baf7034b2356";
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
