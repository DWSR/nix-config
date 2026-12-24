{
  description = "Reusable shell, SSH, Git/GH/hook, Zellij, and Tailscale Serve Home Manager modules, the Git isolation CLI, and Zellij plug-ins";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-26.11";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/nixpkgs-unstable";
    fenix = {
      url = "github:nix-community/fenix/02f06fe6040dc6b54603cb2fbb0eba6313248683";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    home-manager = {
      url = "github:nix-community/home-manager/release-26.11";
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
    # Shared Nixtest evaluator harness (flakes/nixtest-support). Local input so
    # the area stays evaluable without the root repository.
    nixtest-support = {
      url = "path:../nixtest-support";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      nixpkgs,
      fenix,
      home-manager,
      packages,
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
              companionPackage = nixtest-support.packages.${system}.nixtest-companion;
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

      packages = forAllSystems (
        system:
        let
          pkgs = import nixpkgs { inherit system; };
        in
        {
          git-cache-clone = gitIsolation.${system}.gitCacheClone;
          git-hook-dispatcher = pkgs.callPackage ./scripts/git-hook-dispatcher/package.nix { };
        }
      );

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

          nixtest-tailscale-serve = import ./checks/nixtest-tailscale-serve.nix {
            inherit
              system
              nixpkgs
              home-manager
              nixtest
              nixtest-support
              ;
          };

          nixtest-git-clone-isolation = import ./checks/nixtest-git-clone-isolation.nix {
            inherit
              system
              nixpkgs
              home-manager
              nixtest
              nixtest-support
              ;
          };
        }
      );
    };
}
