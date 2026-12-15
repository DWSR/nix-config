{
  description = "SDD package surface: kiro-spec CLI, cc-sdd scaffolder, Home Manager modules, and shared Kiro prompt assets";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/a9fa3df918792cfe4c63b20626d8ce511b9328b5";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/9166c1c574e359658c018c4a8a852ded7e553a18";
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

      # Instruction and agent-prompt assets moved to `flakes/agents/`.
      lib.mkCcSddInit = import ./scripts/cc-sdd-init.nix;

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
