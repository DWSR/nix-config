{
  description = "Nixvim configuration, editor packages, and local Nixvim tiers";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/57f1c8965649ce5bcac5118a0d2e41f1fbdc56e5";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/4fe25e12eb9f4c744966dd3de5a05246cf098601";
    nixvim = {
      url = "github:nix-community/nixvim/1523bd93bd60b4a667510664e7863d8fe56eb128";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    stylix = {
      url = "github:nix-community/stylix/dfb8f93ee16d817811363b26c64d9e59bec03c5b";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    home-manager = {
      url = "github:nix-community/home-manager/6eb2d33d1d0c95a37ef6443c88e6c1686012ee8b";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    nixneovimplugins = {
      url = "github:NixNeovim/NixNeovimPlugins/c83ac23f93c4bca8dc70b4f9768b8a7d5ca73870";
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
