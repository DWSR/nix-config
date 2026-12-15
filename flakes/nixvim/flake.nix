{
  description = "Nixvim configuration, editor packages, and local Nixvim tiers";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/a9fa3df918792cfe4c63b20626d8ce511b9328b5";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/9166c1c574e359658c018c4a8a852ded7e553a18";
    nixvim = {
      url = "github:nix-community/nixvim/ab37930d067069ce5ae18d656a5b4a6d0633e207";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    stylix = {
      url = "github:nix-community/stylix/3482216365d1a373c31b5d500a8671ff78f66a10";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    home-manager = {
      url = "github:nix-community/home-manager/5c6bfac978daf0f4a5654229381c03e61343229e";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    nixneovimplugins = {
      url = "github:NixNeovim/NixNeovimPlugins/dd07264612a192c24095cfff9550959ad4e3b265";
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
