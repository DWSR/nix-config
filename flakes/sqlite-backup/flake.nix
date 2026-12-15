{
  description = "SQLite backup Home Manager module, Litestream overlay, CLI, and Darwin rclone verifier";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/a9fa3df918792cfe4c63b20626d8ce511b9328b5";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/9166c1c574e359658c018c4a8a852ded7e553a18";
    home-manager = {
      url = "github:nix-community/home-manager/5c6bfac978daf0f4a5654229381c03e61343229e";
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
