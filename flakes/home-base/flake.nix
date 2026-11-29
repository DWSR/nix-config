{
  description = "Reusable shell, SSH, Git/GH/hook, Zellij, and Tailscale Serve Home Manager modules, the Git isolation CLI, and Zellij plug-ins";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/57f1c8965649ce5bcac5118a0d2e41f1fbdc56e5";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/4fe25e12eb9f4c744966dd3de5a05246cf098601";
    fenix = {
      url = "github:nix-community/fenix/0b88bfd10f819d000d35d296debe283db89b623b";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    home-manager = {
      url = "github:nix-community/home-manager/6eb2d33d1d0c95a37ef6443c88e6c1686012ee8b";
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
      fenix,
      home-manager,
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

      homeManagerModules = {
        atuin = ./modules/atuin.nix;
        gh-cli = ./modules/gh-cli.nix;
        git = ./modules/git.nix;
        git-clone-isolation = ./modules/git-clone-isolation.nix;
        git-hooks = ./modules/git-hooks.nix;
        ssh = ./modules/ssh.nix;
        starship = ./modules/starship.nix;
        tailscale-serve = ./modules/tailscale-serve.nix;
        zellij = ./modules/zellij.nix;
        zsh = ./modules/zsh.nix;
      };

      gitIsolation = forAllSystems (
        system:
        import ./checks/git-clone-isolation.nix {
          inherit
            system
            nixpkgs
            home-manager
            ;
        }
      );

      overlays = {
        zellij = import ./overlays/zellij.nix;
        zellij-plugins = import ./overlays/zellij-plugins.nix {
          inputs = { inherit fenix; };
        };
      };
    in
    {
      inherit homeManagerModules overlays;

      packages = forAllSystems (system: {
        git-cache-clone = gitIsolation.${system}.gitCacheClone;
      });

      checks = forAllSystems (
        system:
        gitIsolation.${system}.checks
        // {
          shell-render = import ./checks/shell-render.nix {
            inherit
              system
              nixpkgs
              home-manager
              packages
              ;
            inherit homeManagerModules;
            inherit (overlays) zellij;
            zellijPlugins = overlays.zellij-plugins;
          };

          tailscale-serve-render = import ./checks/tailscale-serve-render.nix {
            inherit
              system
              nixpkgs
              home-manager
              ;
            root = ./.;
          };
        }
      );
    };
}
