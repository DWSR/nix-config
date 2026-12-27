{
  description = "Small area-local consumer of the Fly app generator";

  inputs.flySource = {
    url = "path:../..";
    flake = false;
  };

  outputs =
    args:
    let
      fly = args.fly or null;
      flySource = args.flySource or null;
      system = "aarch64-linux";
      areaSource =
        if fly != null then
          fly.outPath
        else if flySource != null then
          flySource
        else
          ../..;
      areaLock = import ./lock-inputs.nix {
        lockPath = areaSource + "/flake.lock";
      };
      nixpkgs = areaLock.flake "nixpkgs";
      resolvedFly =
        if fly != null then
          fly
        else
          let
            outputs = (import (areaSource + "/flake.nix")).outputs {
              self = outputs;
              nixpkgs = areaLock.flake "nixpkgs";
              nix-snapshotter = areaLock.flake "nix-snapshotter";
              sops-nix = areaLock.flake "sops-nix";
            };
          in
          outputs;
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
      deployPackage = resolvedFly.packages.${system}.fly-app-deploy;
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
    in
    {
      apps.${system} = resolvedFly.lib.mkFlyApps {
        inherit lib pkgs appModules;
        deployProgram = deployPackage;
      };

      checks.${system}.fly-app-consumer = (import ./assertions.nix) {
        inherit
          lib
          pkgs
          appModules
          expected
          deployPackage
          ;
        mkFlyApps = resolvedFly.lib.mkFlyApps;
        flyAppModule = resolvedFly.lib.flyAppModule;
        mkFlyAppImage = resolvedFly.lib.mkFlyAppImage;
        stubDeployProgram = deployProgram;
        name = "fly-app-consumer";
      };
    };
}
