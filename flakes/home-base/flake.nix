{
  description = "Reusable shell, SSH, Git/GH/hook, Zellij, and Tailscale Serve Home Manager modules, the Git isolation CLI, and Zellij plug-ins";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/24fa04fa841017cb27eb4c30b116ab36c6bc399d";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/478c8314389ef60a6286b825d8ab363ab62f73bd";
    fenix = {
      url = "github:nix-community/fenix/0b88bfd10f819d000d35d296debe283db89b623b";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    home-manager = {
      url = "github:nix-community/home-manager/475da2fb56cd614867ca5609822d0423463df245";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    packages = {
      url = "path:../packages";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
    };
    # Test-only Nixtest runner source (spec nixtest-foundation, task 1.1).
    # Keep this standalone pin at the same immutable revision and `dir=lib`
    # as the root pin; the composed root edge follows the root `nixtest`.
    nixtest.url = "gitlab:TECHNOFAB/nixtest/c4ab29d7964ac1fabca4960aad12fe8c71242077?dir=lib";
  };

  outputs =
    {
      nixpkgs,
      fenix,
      home-manager,
      packages,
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

      evaluatorApps = forAllSystems (
        system:
        let
          pkgs = import nixpkgs { inherit system; };
        in
        {
          nixtest-eval-tailscale-serve = {
            type = "app";
            program = "${import ./scripts/nixtest-eval-tailscale-serve.nix {
              inherit
                pkgs
                nixpkgs
                home-manager
                system
                ;
              areaRoot = ./.;
            }}";
          };
        }
      );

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

      apps = evaluatorApps;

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

          nixtest-tailscale-serve = import ./checks/nixtest-tailscale-serve.nix {
            inherit
              system
              nixpkgs
              home-manager
              nixtest
              ;
          };

          nixtest-git-clone-isolation = import ./checks/nixtest-git-clone-isolation.nix {
            inherit
              system
              nixpkgs
              home-manager
              nixtest
              ;
          };
        }
      );
    };
}
