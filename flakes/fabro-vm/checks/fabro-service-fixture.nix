# Standalone evaluation fixture for the exported Fabro server module
# (flakes/fabro-vm/fabro.nix). Task 44 moves the module's option schema into
# the area; this check instantiates it with neutral values and no root host
# configuration, so a missing `fabro.server` option fails here instead of only
# in the root guest evaluation.
{
  pkgs,
  nixpkgs,
}:
let
  inherit (pkgs) lib;

  expectedWebUrl = "https://fabro-fixture.invalid";
  expectedUsernames = [ "fixture-user" ];
  expectedEnvironmentFile = "/run/secrets/fabro-env";
  expectedUser = "fabro-fixture";
  expectedSupplementaryGroups = [ "fabro-fixture-podman" ];
  neutralCatalog = {
    defaultModel = "fabro-fixture-model";
    models = {
      fabro-fixture-model = {
        name = "Fabro Fixture Model";
      };
    };
  };

  fixtureFabro = pkgs.runCommand "fabro-fixture" { meta.mainProgram = "fabro"; } ''
    mkdir -p "$out/bin"
    printf '#!/bin/sh\nexit 0\n' >"$out/bin/fabro"
    chmod +x "$out/bin/fabro"
  '';

  fixture =
    (nixpkgs.lib.nixosSystem {
      system = "aarch64-linux";
      specialArgs = {
        litellmFabroCatalog = neutralCatalog;
      };
      modules = [
        ../fabro.nix
        ../api-bridge.nix
        {
          nixpkgs.overlays = [ (_final: _prev: { fabro = fixtureFabro; }) ];
        }
        {
          options.sops.templates."fabro-env".path = lib.mkOption {
            type = lib.types.str;
          };

          config = {
            nixpkgs.config.allowUnfree = true;
            services.fabro-api-bridge.enable = true;
            system.stateVersion = "26.05";

            sops.templates."fabro-env".path = expectedEnvironmentFile;

            fabro.server = {
              webUrl = expectedWebUrl;
              githubAllowedUsernames = expectedUsernames;
            };

            systemd.services.fabro.serviceConfig = {
              User = expectedUser;
              SupplementaryGroups = expectedSupplementaryGroups;
            };
          };
        }
      ];
    }).config;

  service = fixture.systemd.services.fabro;
  bridgeService = fixture.systemd.services.fabro-api-bridge;
  settingsInstalls = builtins.filter (
    entry: lib.hasInfix "fabro-settings.toml" entry
  ) service.serviceConfig.ExecStartPre;

  report = {
    webUrl = fixture.fabro.server.webUrl;
    githubAllowedUsernames = fixture.fabro.server.githubAllowedUsernames;
    environmentFile = service.serviceConfig.EnvironmentFile;
    settingsInstallCount = builtins.length settingsInstalls;
    inherit (service.serviceConfig) User SupplementaryGroups;
    fabroHealthGate = service.serviceConfig.ExecStartPost;
    bridgeHealthGate = bridgeService.serviceConfig.ExecStartPost;
    inherit (service) wantedBy after requires;
  };
in
assert lib.assertMsg (report.webUrl == expectedWebUrl)
  "fabro-service-fixture: fabro.server.webUrl must be \"${expectedWebUrl}\", got \"${report.webUrl}\".";
assert lib.assertMsg (report.githubAllowedUsernames == expectedUsernames)
  "fabro-service-fixture: fabro.server.githubAllowedUsernames must be [ ${lib.concatStringsSep " " expectedUsernames} ], got [ ${lib.concatStringsSep " " report.githubAllowedUsernames} ].";
assert lib.assertMsg (report.environmentFile == expectedEnvironmentFile)
  "fabro-service-fixture: the fabro service must consume the sops-rendered env file \"${expectedEnvironmentFile}\", got \"${report.environmentFile}\".";
assert lib.assertMsg (lib.hasSuffix "/bin/fabro-health-gate" report.fabroHealthGate)
  "fabro-service-fixture: the Fabro service must use the Rust-backed health gate, got \"${report.fabroHealthGate}\".";
assert lib.assertMsg (lib.hasSuffix "/bin/fabro-api-bridge-health-gate" report.bridgeHealthGate)
  "fabro-service-fixture: the API bridge must use the Rust-backed health gate, got \"${report.bridgeHealthGate}\".";
assert lib.assertMsg (report.settingsInstallCount == 1)
  "fabro-service-fixture: exactly one ExecStartPre entry must install fabro-settings.toml, got ${toString report.settingsInstallCount}.";
assert lib.assertMsg (report.User == expectedUser)
  "fabro-service-fixture: the consumer-supplied service user must survive the module merge, got \"${report.User}\".";
assert lib.assertMsg (report.SupplementaryGroups == expectedSupplementaryGroups)
  "fabro-service-fixture: the consumer-supplied supplementary groups must survive the module merge, got [ ${lib.concatStringsSep " " report.SupplementaryGroups} ].";
assert lib.assertMsg (builtins.elem "litellm.service" report.requires)
  "fabro-service-fixture: the fabro service must require litellm.service.";
pkgs.runCommand "fabro-service-fixture"
  {
    fixtureReport = pkgs.writeText "fabro-service-fixture.json" (builtins.toJSON report);
  }
  ''
    cp "$fixtureReport" "$out"
  ''
