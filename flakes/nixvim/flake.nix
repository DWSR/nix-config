{
  description = "Nixvim configuration, editor packages, and local Nixvim tiers";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-26.11";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/nixpkgs-unstable";
    nixvim = {
      url = "github:nix-community/nixvim/nixos-26.11";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    stylix = {
      url = "github:nix-community/stylix/release-26.11";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    home-manager = {
      url = "github:nix-community/home-manager/release-26.11";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    nixneovimplugins = {
      url = "github:NixNeovim/NixNeovimPlugins";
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
      nixvim,
      stylix,
      home-manager,
      nixneovimplugins,
      packages,
      ...
    }:
    let
      systems = [
        "aarch64-darwin"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;

      # The configuration closes over the area's Nixvim pin instead of reading
      # the root flake's `inputs`.
      homeManagerModules.nixvim =
        {
          config,
          pkgs,
          ...
        }@args:
        import ./modules (
          args
          // {
            inherit config pkgs nixvim;
          }
        );

      overlays.editor = import ./overlays/editor.nix;
    in
    {
      inherit homeManagerModules overlays;

      checks = forAllSystems (
        system:
        import ./checks/default.nix {
          inherit
            system
            nixpkgs
            stylix
            home-manager
            nixneovimplugins
            packages
            homeManagerModules
            overlays
            ;
        }
      );

      packages = forAllSystems (
        system:
        let
          pkgs = import nixpkgs {
            inherit system;
            config.allowUnfree = true;
            overlays = [ overlays.editor ];
          };
        in
        {
          inherit (pkgs) shadowenv-vim;
        }
      );
    };
}
