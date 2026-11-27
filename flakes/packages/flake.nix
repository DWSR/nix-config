{
  description = "Shared stable/unstable package constructors, fixed-package overrides, and the Tailscale pin";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-26.05-darwin";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/nixpkgs-unstable";
  };

  outputs =
    {
      nixpkgs,
      nixpkgs-unstable,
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
        fixed-packages = import ./fixed-packages.nix {
          inputs = { inherit nixpkgs-unstable; };
        };
        unstable-packages = import ./unstable-packages.nix {
          inputs = { inherit nixpkgs-unstable; };
        };
        tailscale = import ./tailscale.nix;
      };
    in
    {
      inherit overlays;

      checks = forAllSystems (system: {
        overlay-metadata = import ./checks/default.nix {
          inherit (nixpkgs) lib;
          inherit
            nixpkgs
            nixpkgs-unstable
            overlays
            system
            ;
        };
      });
    };
}
