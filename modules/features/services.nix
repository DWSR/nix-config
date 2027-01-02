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
  darwinSystems = [
    "aarch64-darwin"
  ];
  forAllSystems = nixpkgs.lib.genAttrs systems;
  inherit (nixpkgs) lib;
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
  config.repo.exports.services = {
    checks = forAllSystems (
      system:
      let
        pkgs = pkgsFor system;
        rootLitellmCatalogIntegration = import ../../checks/integration/root-litellm-catalog.nix {
          inherit pkgs;
          inherit (inputs) nixtest;
        };
        sqliteBackupVerifyIntegration = import ../../checks/integration/sqlite-backup-verify.nix {
          inherit pkgs inputs system;
        };
      in
      {
        litellm-service =
          pkgs.runCommand "litellm-service"
            {
              nativeBuildInputs = [
                pkgs.nix
                pkgs.nodejs
              ];
            }
            ''
              export HOME=$(mktemp -d)
              export NIX_CONFIG="experimental-features = nix-command flakes"
              cp -R ${../..} source
              chmod -R u+w source
              cd source
              node --test tests/litellm-service/
              touch $out
            '';
        litellm-affinity-bridge =
          pkgs.runCommand "litellm-affinity-bridge"
            {
              nativeBuildInputs = [ pkgs.python3 ];
            }
            ''
              cp -R ${../..} source
              chmod -R u+w source
              cd source
              export PYTHONPATH=flakes/litellm
              export PYTHONDONTWRITEBYTECODE=1
              python3 -m unittest discover -s flakes/litellm/tests/affinity-bridge
              touch $out
            '';
        nixtest-root-litellm-catalog = rootLitellmCatalogIntegration {
          catalogPath = ../../flakes/litellm/catalog.nix;
          catalogLib = nixpkgs.lib;
        };
      }
      // (lib.optionalAttrs (builtins.elem system darwinSystems) (
        (compat.reExport {
          origin = "sqlite-backup";
          names = [ "sqlite-backup-tests" ];
          source = inputs.area-sqlite-backup.checks.${system};
        })
        // {
          sqlite-backup-verify-wiring = sqliteBackupVerifyIntegration;
        }
      ))
    );
  };

  config.repo.features.services = {
    darwin."Brandons-MacBook-Pro" = {
      imports = [
        ../../configurations/common-darwin/sqlite-backup-verify.nix
      ];
    };
    nixos.Talos = {
      imports = [
        inputs.area-litellm.nixosModules.litellm
        inputs.area-litellm.nixosModules.litellm-db
      ];
    };

    nixos.fabro-vm = {
      imports = [
        inputs.area-litellm.nixosModules.litellm
        inputs.area-litellm.nixosModules.litellm-db
      ];
    };

    home."Brandons-MacBook-Pro" = {
      imports = [
        inputs.area-litellm.homeManagerModules.litellm
        inputs.area-sqlite-backup.homeManagerModules.sqlite-backup
      ];
    };
  };
}
