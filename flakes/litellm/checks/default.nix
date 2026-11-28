{
  system,
  nixpkgs,
  home-manager,
  packages,
  pkgs,
  catalog,
  mkCatalog,
}:
let
  inherit (pkgs) lib;
  overlay = import ../litellm-db-overlay.nix;

  gateway =
    (nixpkgs.lib.nixosSystem {
      system = "aarch64-linux";
      modules = [
        {
          nixpkgs.overlays = [
            packages.overlays.fixed-packages
            packages.overlays.unstable-packages
            overlay
          ];
        }
        ../litellm.nix
        ../tests/gateway-stub.nix
      ];
    }).config;

  gatewayFixture = import ../tests/gateway-fixture.nix {
    inherit lib catalog;
    config = gateway;
  };

  fakeMcp =
    { lib, ... }:
    {
      options.home.mcp.keychainSecrets = lib.mkOption {
        type = lib.types.attrsOf lib.types.str;
        default = { };
      };
    };

  mkHomeManager =
    enable:
    home-manager.lib.homeManagerConfiguration {
      inherit pkgs;
      modules = [
        ../home-manager.nix
        fakeMcp
        {
          home.username = "litellm-fixture";
          home.homeDirectory = "/Users/litellm-fixture";
          home.stateVersion = "26.05";
          home.mcp.keychainSecrets = {
            "litellm-master-key" = "fixture-placeholder";
            "fixture-opencode" = "fixture-placeholder";
          };
          programs.litellm = {
            inherit enable;
            settings.model_list = [
              {
                model_name = "fixture-model";
                model_info.mode = "chat";
                litellm_params.model = "openai/fixture-model";
              }
            ];
            providerKeys.OPENCODE_API_KEY = "fixture-" + "opencode";
          };
        }
      ];
    };

  homeManagerEnabled = mkHomeManager true;

  homeManagerFixture = import ../tests/home-manager-fixture.nix {
    inherit lib;
    inherit (homeManagerEnabled) config;
    sourceText = builtins.readFile ../home-manager.nix;
  };

  catalogFixture = import ../tests/catalog-fixture.nix {
    inherit lib catalog mkCatalog;
  };

  writeReport = name: value: pkgs.writeText "${name}.json" (builtins.toJSON value);
in
{
  litellm-catalog-fixture =
    pkgs.runCommand "litellm-catalog-fixture"
      {
        report = writeReport "litellm-catalog-fixture" catalogFixture.report;
      }
      ''
        cp "$report" "$out"
      '';

  litellm-gateway-fixture =
    pkgs.runCommand "litellm-gateway-fixture"
      {
        report = writeReport "litellm-gateway-fixture" gatewayFixture.report;
      }
      ''
        cp "$report" "$out"
      '';

  litellm-affinity-bridge-fixture =
    pkgs.runCommand "litellm-affinity-bridge-fixture"
      {
        nativeBuildInputs = [ pkgs.python3 ];
      }
      ''
        cp -R ${../tests/affinity-bridge} tests
        chmod -R u+w tests
        export PYTHONDONTWRITEBYTECODE=1
        PYTHONPATH=${../.} python3 -m unittest discover -s tests -p 'test_*.py'
        touch "$out"
      '';
}
// lib.optionalAttrs (system != "x86_64-darwin") {
  litellm-home-manager-fixture =
    pkgs.runCommand "litellm-home-manager-fixture"
      {
        report = writeReport "litellm-home-manager-fixture" homeManagerFixture.report;
      }
      ''
        cp "$report" "$out"
      '';
}
// lib.optionalAttrs (system == "aarch64-linux") (
  let
    packageFixture = import ../tests/package-provenance.nix {
      inherit lib pkgs;
    };
  in
  {
    litellm-package-provenance =
      pkgs.runCommand "litellm-package-provenance"
        {
          report = writeReport "litellm-package-provenance" packageFixture.report;
        }
        ''
          cp "$report" "$out"
        '';
  }
)
