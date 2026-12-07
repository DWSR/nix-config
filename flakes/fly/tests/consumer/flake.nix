{
  description = "Small area-local consumer of the Fly app generator";

  inputs.fly.url = "path:../..";

  outputs =
    { fly, ... }:
    let
      system = "aarch64-linux";
      nixpkgs = fly.inputs.nixpkgs;
      inherit (nixpkgs) lib;
      pkgs = import nixpkgs { inherit system; };
      inherit (pkgs) writeShellScript;
      # The stub keeps the generator's selected-spec success path callable
      # without Fly credentials or network access.
      deployScript = writeShellScript "fly-app-deploy-fixture" ''
        if [ "$#" -ne 2 ] || [ "$1" != "--spec" ]; then
          echo "expected fixed --spec argument" >&2
          exit 64
        fi
        ${pkgs.python3}/bin/python3 - "$2" <<'PY'
        import json
        import sys

        with open(sys.argv[1], encoding="utf-8") as spec_file:
            print(json.load(spec_file)["name"])
        PY
      '';
      deployProgram = pkgs.runCommand "fly-app-deploy-fixture" { } ''
        mkdir -p "$out/bin"
        ln -s "${deployScript}" "$out/bin/fly-app-deploy"
      '';
      deployPackage = fly.packages.${system}.fly-app-deploy;
      appModules = {
        alpha = {
          flyApp.name = "fly-alpha";
          flyApp.settings = {
            primary_region = "ord";
          };
          flyApp.sops = {
            defaultSopsFile = ./secrets/fly/fly-alpha.yaml;
            secrets.DATABASE_URL.key = "database-url";
          };
        };
        beta = {
          flyApp.name = "fly-beta";
          flyApp.settings = {
            primary_region = "sjc";
          };
        };
      };
      expected = [
        {
          attr = "deploy-alpha";
          name = "fly-alpha";
          settings.primary_region = "ord";
          sops = {
            defaultSopsFile = "${./secrets/fly/fly-alpha.yaml}";
            secrets.DATABASE_URL = "database-url";
          };
        }
        {
          attr = "deploy-beta";
          name = "fly-beta";
          settings.primary_region = "sjc";
        }
      ];
      # Shared inputs resolve to the area's exact pins, not independent drift.
      # The captured stock-CLI `nix flake metadata --no-update-lock-file` probe
      # is the committed-graph evidence; this check verifies pin parity only.
      lock = builtins.fromJSON (builtins.readFile ./flake.lock);
      areaLock = builtins.fromJSON (builtins.readFile (fly.outPath + "/flake.lock"));
      pinsMatchArea =
        lib.all
          (
            name:
            let
              fixturePin = lock.nodes.${name}.locked;
              areaPin = areaLock.nodes.${name}.locked;
            in
            fixturePin.rev == areaPin.rev && fixturePin.narHash == areaPin.narHash
          )
          [
            "nix-snapshotter"
            "nixpkgs"
          ];
    in
    {
      apps.${system} = fly.lib.mkFlyApps {
        inherit lib pkgs appModules;
        deployProgram = deployPackage;
      };

      checks.${system}.fly-app-consumer =
        assert lib.assertMsg pinsMatchArea
          "flakes/fly/tests/consumer/flake.lock must pin nixpkgs and nix-snapshotter to flakes/fly/flake.lock";
        (import ./assertions.nix) {
          inherit
            lib
            pkgs
            appModules
            expected
            deployPackage
            ;
          mkFlyApps = fly.lib.mkFlyApps;
          flyAppModule = fly.lib.flyAppModule;
          mkFlyAppImage = fly.lib.mkFlyAppImage;
          stubDeployProgram = deployProgram;
          name = "fly-app-consumer";
        };
    };
}
