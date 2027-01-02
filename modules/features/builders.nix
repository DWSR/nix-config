{
  inputs,
  self,
  ...
}:
let
  inherit (inputs) nixpkgs;
  systems = [
    "aarch64-darwin"
    "aarch64-linux"
  ];
  forAllSystems = nixpkgs.lib.genAttrs systems;
  pkgsFor =
    system:
    import nixpkgs {
      inherit system;
      config.allowUnfree = true;
      overlays = [
        self.overlays.unstable-packages
        self.overlays.custom-packages
      ];
    };
in
{
  config.repo.exports.builders = {
    checks = forAllSystems (
      system:
      let
        pkgs = pkgsFor system;
        rootLimaIntegration = import ../../checks/integration/root-lima.nix {
          inherit pkgs;
          inherit (inputs) nixtest;
        };
      in
      {
        nixtest-root-lima = rootLimaIntegration {
          homeManager = inputs.home-manager;
          inherit (inputs) nixpkgs;
          unstableOverlay = self.overlays.unstable-packages;
          macGuestModule = ../../flakes/builders/modules/lima-mac-guest.nix;
          guestSystem = "aarch64-darwin";
        };
      }
    );
  };

  config.repo.features.builders = {
    darwin."Brandons-MacBook-Pro" = { };
    darwin."mac-builder" = {
      imports = [
        inputs.area-builders.darwinModules.mac-builder
        inputs.area-builders.darwinModules.mac-builder-substituters
        inputs.area-builders.darwinModules.mac-builder-tailscale
      ];
    };

    nixos.hephaestus = {
      imports = [
        inputs.area-builders.nixosModules.linux-builder
      ];
    };

    nixos.linux-builder = {
      imports = [
        inputs.area-builders.nixosModules.linux-builder
        inputs.area-builders.nixosModules.linux-builder-lima
      ];
    };

    home."Brandons-MacBook-Pro" = {
      imports = [
        inputs.area-builders.homeManagerModules.lima-mac-guest
        inputs.area-builders.homeManagerModules.lima-vm
        inputs.area-builders.homeManagerModules.lima-linux-builder
      ];
    };
  };
}
