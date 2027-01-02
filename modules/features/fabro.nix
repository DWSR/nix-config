{
  inputs,
  self,
  ...
}:
let
  inherit (inputs) nixpkgs;
  compat = import ../../flake/compat.nix;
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
  config.repo.exports.fabro = {
    checks = forAllSystems (
      system:
      let
        pkgs = pkgsFor system;
      in
      {
        fabro-sandbox-pinned = import "${inputs.area-fabro-vm}/scripts/fabro-sandbox-pinned.nix" {
          inherit pkgs;
          lockFile = ../../flake.lock;
        };
        iii-agentmemory-isolation = import ../../checks/integration/iii-agentmemory-isolation.nix {
          inherit pkgs nixpkgs;
          inherit (self) overlays;
        };
      }
      // (compat.reExport {
        origin = "fabro";
        names = [ "fabro-tailscale-reconcile" ];
        source = inputs.area-fabro.checks.${system};
      })
      // (compat.reExport {
        origin = "fabro-vm";
        names = [ "iii-packages" ];
        source = inputs.area-fabro-vm.checks.${system};
      })
    );
  };

  config.repo.features.fabro = {
    darwin."Brandons-MacBook-Pro" = {
    };

    nixos.Talos = {
      imports = [
        inputs.area-fabro-vm.nixosModules.iii
        inputs.area-fabro-vm.nixosModules.iii-software-factory
        inputs.area-fabro-vm.nixosModules.postgres
      ];
      nixpkgs.overlays = [
        inputs.area-fabro-vm.overlays.iii
        inputs.area-litellm.overlays.litellm-db-unstable
      ];
    };

    nixos.fabro-vm = {
      imports = [
        inputs.area-fabro-vm.nixosModules.boot
        inputs.area-fabro-vm.nixosModules.image
        inputs.area-fabro-vm.nixosModules.fabro
        inputs.area-fabro-vm.nixosModules.sandbox-image
        inputs.area-fabro-vm.nixosModules.sandbox
        inputs.area-fabro-vm.nixosModules.postgres
        inputs.area-fabro-vm.nixosModules.fabro-api-bridge
        inputs.area-fabro-vm.nixosModules.iii
        inputs.area-fabro-vm.nixosModules.iii-software-factory
      ];
    };

    home."Brandons-MacBook-Pro" = {
      imports = [
        inputs.area-fabro.homeManagerModules.fabro
      ];
    };
  };
}
