{
  description = "Active Pi coding-agent wrapper, instructions, extensions, and RPIV packages";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/f0b41a99f28c34ffeaff61d4b419afff0516a923";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/619c39f6eac5d1ed6b8f073a9414baf7034b2356";
    home-manager = {
      url = "github:nix-community/home-manager/6480d7d8533b88c78cc6dcda395ab89cd546e450";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    pi = {
      url = "github:lukasl-dev/pi.nix/bb1b4b86e89cab79d23d5fe579840068cc61c175";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    packages = {
      url = "path:../packages";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
    };
    sdd = {
      url = "path:../sdd";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
      inputs.packages.follows = "packages";
    };
  };

  outputs =
    {
      nixpkgs,
      home-manager,
      pi,
      packages,
      sdd,
      ...
    }:
    let
      systems = [
        "aarch64-darwin"
        "x86_64-darwin"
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
          pi.homeModules.default
          ./modules/pi.nix
        ];
        _module.args.kiroSpecOrchestrator = sdd.lib.paths.kiroSpecOrchestrator;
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
        import ./checks/default.nix {
          inherit system home-manager piModule;
          pkgs = pkgsFor system;
          piPackages = piPackagesFor system;
        }
      );
    };
}
