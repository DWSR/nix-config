{
  description = "MCP server packages, signing/secret bridge, and offline MCP fixtures";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-26.11";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/nixpkgs-unstable";
    home-manager = {
      url = "github:nix-community/home-manager/release-26.11";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    nix-darwin = {
      url = "github:LnL7/nix-darwin/nix-darwin-26.11";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    sops-nix = {
      url = "github:Mic92/sops-nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    packages = {
      url = "path:../packages";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs-unstable";
    };
    # Test-only Nixtest runner source (spec nixtest-area-contracts, task 2.8).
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
      nix-darwin,
      packages,
      sops-nix,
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

      overlays = {
        mcp = import ./pkgs/mcp-servers.nix;
      };

      pkgsFor =
        system:
        import nixpkgs {
          inherit system;
          config.allowUnfree = true;
          overlays = [
            packages.overlays.fixed-packages
            packages.overlays.unstable-packages
            overlays.mcp
          ];
        };
    in
    {
      inherit overlays;

      homeManagerModules.mcp = ./modules/mcp.nix;
      darwinModules.mcp-sops-bridge = ./modules/mcp-sops-bridge.nix;

      lib = {
        # Root composes the bridge module and passes this exact area input as
        # the module argument, so the module never reads root `inputs`.
        sopsNix = sops-nix;
      };

      packages = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
          gitMcpAdmin = pkgs.callPackage ./scripts/git-mcp-secure-enclave-admin.nix { };
        in
        {
          mcp-sync-from-1password = import ./scripts/mcp-sync-from-1password.nix { inherit pkgs; };
          mcp-verify-secrets = import ./scripts/mcp-verify-secrets.nix { inherit pkgs; };
          mcp-secrets-activate = import ./scripts/mcp-secrets-activate.nix { inherit pkgs; };
          git-mcp-secure-enclave-admin = gitMcpAdmin;
          git-mcp-secure-enclave-acceptance =
            pkgs.callPackage ./scripts/git-mcp-secure-enclave-acceptance.nix
              {
                adminPackage = gitMcpAdmin;
              };
          inherit (pkgs)
            ast-grep-mcp
            github-mcp-server
            grep-app-mcp
            mcpproxy-go
            mcpproxy-purge-tool-calls
            ;
        }
        // nixpkgs.lib.optionalAttrs (system == "aarch64-darwin") {
          inherit (pkgs) gh-stack-mcp;
        }
        // nixpkgs.lib.optionalAttrs pkgs.stdenv.hostPlatform.isDarwin {
          git-mcp-secure-enclave-signer = pkgs.callPackage ./scripts/git-mcp-secure-enclave-signer.nix { };
        }
      );

      checks = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
        in
        import ./checks/default.nix {
          inherit pkgs system;
        }
        // {
          nixtest-packages = import ./checks/nixtest-packages.nix {
            inherit
              pkgs
              nixtest
              nixtest-support
              system
              ;
          };
          nixtest-module-render = import ./checks/nixtest-module-render.nix {
            inherit
              pkgs
              nixtest
              nixtest-support
              system
              ;
            homeManager = home-manager;
          };
        }
        // nixpkgs.lib.optionalAttrs pkgs.stdenv.hostPlatform.isDarwin {
          nixtest-sops-bridge = import ./checks/nixtest-sops-bridge.nix {
            inherit
              pkgs
              nixtest
              nixtest-support
              system
              nix-darwin
              sops-nix
              ;
          };
        }
      );
    };
}
