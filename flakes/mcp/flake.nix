{
  description = "MCP server packages, signing/secret bridge, and offline MCP fixtures";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/57f1c8965649ce5bcac5118a0d2e41f1fbdc56e5";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/4fe25e12eb9f4c744966dd3de5a05246cf098601";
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
        import ./checks/default.nix {
          inherit system home-manager;
          pkgs = pkgsFor system;
        }
      );
    };
}
