{
  description = "Fabro CLI pin, Home Manager service module, sync/reconcile tools, and workflow skill";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/f0b41a99f28c34ffeaff61d4b419afff0516a923";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/619c39f6eac5d1ed6b8f073a9414baf7034b2356";
    home-manager = {
      url = "github:nix-community/home-manager/6480d7d8533b88c78cc6dcda395ab89cd546e450";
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
        fabro = import ./overlays/fabro.nix;
      };

      pkgsFor =
        system:
        import nixpkgs {
          inherit system;
          config.allowUnfree = true;
          overlays = [
            packages.overlays.fixed-packages
            packages.overlays.unstable-packages
            overlays.fabro
          ];
        };
    in
    {
      inherit overlays;

      homeManagerModules.fabro = ./modules/fabro.nix;

      lib = {
        paths.fabroWorkflowSkill = ./skills/fabro-workflow;
      };

      packages = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
        in
        {
          fabro-sync-from-1password = import ./scripts/fabro-sync-from-1password.nix { inherit pkgs; };
          fabro-tailscale-reconcile = pkgs.callPackage ./scripts/fabro-tailscale-reconcile.nix { };
        }
        # Upstream publishes no x86_64-darwin release artifact; the module
        # fixture uses a neutral package and the sync/reconcile tools still
        # evaluate there.
        // nixpkgs.lib.optionalAttrs (system != "x86_64-darwin") {
          inherit (pkgs) fabro;
        }
      );

      checks = forAllSystems (
        system:
        import ./checks/default.nix {
          inherit system nixpkgs home-manager;
          root = ./.;
          pkgs = pkgsFor system;
        }
      );
    };
}
