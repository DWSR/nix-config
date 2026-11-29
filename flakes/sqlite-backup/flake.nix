{
  description = "SQLite backup Home Manager module, Litestream overlay, CLI, and Darwin rclone verifier";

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
        litestream = import ./overlays/litestream.nix;
      };

      pkgsFor =
        system:
        import nixpkgs {
          inherit system;
          config.allowUnfree = true;
          overlays = [
            packages.overlays.unstable-packages
            overlays.litestream
          ];
        };
    in
    {
      inherit overlays;

      homeManagerModules.sqlite-backup = ./modules/sqlite-backup.nix;

      darwinModules.sqlite-backup-verify = ./modules/sqlite-backup-verify.nix;

      lib = {
        mkCli = import ./scripts/sqlite-backup-cli.nix;
        mkVerifier = import ./scripts/sqlite-backup-verify.nix;
      };

      packages = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
        in
        {
          sqlite-backup-verify = import ./scripts/sqlite-backup-verify.nix { inherit pkgs; };
        }
      );

      checks = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
        in
        import ./checks/default.nix {
          inherit pkgs home-manager system;
        }
      );
    };
}
