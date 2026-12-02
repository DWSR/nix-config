{
  inputs = {
    repo = {
      url = "path:../../..";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    nixpkgs.url = "github:NixOS/nixpkgs/24fa04fa841017cb27eb4c30b116ab36c6bc399d";
  };

  outputs =
    {
      nixpkgs,
      repo,
      ...
    }:
    let
      system = "aarch64-linux";
      pkgs = import nixpkgs { inherit system; };
      inherit (nixpkgs) lib;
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
      deployPackage = repo.packages.${system}.fly-app-deploy;
      appModules = {
        alpha = {
          flyApp.name = "fly-alpha";
          flyApp.settings = {
            primary_region = "ord";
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
        }
        {
          attr = "deploy-beta";
          name = "fly-beta";
          settings.primary_region = "sjc";
        }
      ];
    in
    {
      apps.${system} = repo.lib.mkFlyApps {
        inherit lib pkgs appModules;
        deployProgram = deployPackage;
      };

      checks.${system}.fly-app-generator = (import ../../../flakes/fly/tests/consumer/assertions.nix) {
        inherit
          lib
          pkgs
          appModules
          expected
          deployPackage
          ;
        mkFlyApps = repo.lib.mkFlyApps;
        flyAppModule = repo.lib.flyAppModule;
        mkFlyAppImage = repo.lib.mkFlyAppImage;
        stubDeployProgram = deployProgram;
      };
    };
}
