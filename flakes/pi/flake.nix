{
  description = "Active Pi coding-agent wrapper, instructions, extensions, and RPIV packages";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/57f1c8965649ce5bcac5118a0d2e41f1fbdc56e5";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/4fe25e12eb9f4c744966dd3de5a05246cf098601";
    home-manager = {
      url = "github:nix-community/home-manager/6eb2d33d1d0c95a37ef6443c88e6c1686012ee8b";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    pi = {
      url = "github:lukasl-dev/pi.nix";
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
