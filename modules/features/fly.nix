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
  appsPkgsFor =
    system:
    import nixpkgs {
      inherit system;
      config.allowUnfree = true;
      overlays = [ self.overlays.custom-packages ];
    };
in
{
  config.repo.exports.fly = {
    lib = {
      inherit (inputs.area-fly.lib) flyAppModule mkFlyAppImage mkFlyApps;
    };

    apps = forAllSystems (
      system:
      let
        pkgs = appsPkgsFor system;
        flyImagePkgs = import nixpkgs {
          system = "x86_64-linux";
          config.allowUnfree = true;
          overlays = [
            inputs.nix-snapshotter.overlays.default
            self.overlays.custom-packages
          ];
        };
      in
      lib.optionalAttrs (system == "aarch64-linux" || system == "aarch64-darwin") (
        self.lib.mkFlyApps {
          pkgs = flyImagePkgs;
          inherit (flyImagePkgs) lib;
          deployPkgs = pkgs;
          appModules = import ../../fly-apps;
          deployProgram = self.packages.${system}.fly-app-deploy;
        }
      )
    );

    packages = forAllSystems (system: {
      fly-app-deploy = inputs.area-fly.packages.${system}.fly-app-deploy;
    });

    checks = forAllSystems (
      system:
      let
        pkgs = pkgsFor system;
        rootFlySourceIntegration = import ../../checks/integration/root-fly-source.nix {
          inherit pkgs;
          inherit (inputs) nixtest;
        };
        flyAppGeneratorCheck =
          ((import ../../tests/fly-app/fixture/flake.nix).outputs {
            inherit self;
            inherit (inputs) nixpkgs;
            repo = self;
          }).checks.${system}.fly-app-generator;
      in
      lib.optionalAttrs (system == "aarch64-linux") {
        fly-app-module = inputs.area-fly.checks.${system}.fly-app-module;
        fly-app-image = inputs.area-fly.checks.${system}.fly-app-image;
        fly-app-generator = flyAppGeneratorCheck;
        fly-app-deploy =
          let
            # The harness imports the root nixpkgs source directly; the fixture
            # resolves its nixpkgs from this same root lock instead of carrying
            # a duplicate pin.
            rootLock = builtins.fromJSON (builtins.readFile ../../flake.lock);
            rootPin = rootLock.nodes.${rootLock.nodes.root.inputs.nixpkgs}.locked;
          in
          pkgs.runCommand "fly-app-deploy"
            {
              nativeBuildInputs = [
                pkgs.nix
                pkgs.nodejs
              ];
              FLY_APP_FIXTURE_NIXPKGS = "${inputs.nixpkgs}";
              FLY_APP_FIXTURE_NIXPKGS_REV = rootPin.rev;
              FLY_APP_FIXTURE_NIXPKGS_NARHASH = rootPin.narHash;
            }
            ''
              export HOME=$(mktemp -d)
              export NIX_CONFIG="experimental-features = nix-command flakes"
              cp -R ${../..} source
              chmod -R u+w source
              cd source
              export FLY_APP_DEPLOY_SCRIPT="$PWD/flakes/fly/scripts/fly-app-deploy.nix"
              export FLY_APP_PUBLISH_SCRIPT="$PWD/flakes/fly/scripts/fly-app-publish.nix"
              export FLY_APP_RECONCILE_SCRIPT="$PWD/flakes/fly/scripts/fly-app-reconcile.nix"
              node --test tests/fly-app/deploy.test.js
              touch $out
            '';
      }
      // lib.optionalAttrs (system == "aarch64-darwin") {
        fly-app-generator = flyAppGeneratorCheck;
      }
      // lib.optionalAttrs (system == "aarch64-darwin" || system == "aarch64-linux") {
        nixtest-root-fly-source = rootFlySourceIntegration {
          nixpkgsRev = inputs.nixpkgs.rev;
          nixpkgsNarHash = inputs.nixpkgs.narHash;
          src = ../..;
        };
      }
    );
  };
  config.repo.features.fly = {
    darwin = { };
    nixos = { };
    home = { };
  };

}
