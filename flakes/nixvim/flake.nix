{
  description = "Nixvim configuration, editor packages, and local Nixvim tiers";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/24fa04fa841017cb27eb4c30b116ab36c6bc399d";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/619c39f6eac5d1ed6b8f073a9414baf7034b2356";
    nixvim = {
      url = "github:nix-community/nixvim/ab37930d067069ce5ae18d656a5b4a6d0633e207";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    stylix = {
      url = "github:nix-community/stylix/dfb8f93ee16d817811363b26c64d9e59bec03c5b";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    home-manager = {
      url = "github:nix-community/home-manager/475da2fb56cd614867ca5609822d0423463df245";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    nixneovimplugins = {
      url = "github:NixNeovim/NixNeovimPlugins/39083d114ab032aac2dd4f94065b8457dabc48f1";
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
        "x86_64-darwin"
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
