# Root-only integration proof for the SQLite backup verifier. The verifier
# module reads the evaluated Home Manager config and must order after the MCP
# SOPS bridge, so this fixture composes the real root module with neutral
# values instead of moving that cross-area wiring into the backup area.
{
  pkgs,
  inputs,
  system,
}:
let
  database = pkgs.writeText "sqlite-backup-verify-fixture.db" "";

  host = inputs.darwin.lib.darwinSystem {
    inherit system;
    specialArgs = {
      inherit inputs;
      username = "sqlite-backup-fixture";
    };
    modules = [
      inputs.home-manager.darwinModules.home-manager
      ../../configurations/common-darwin/sqlite-backup-verify.nix
      {
        system = {
          stateVersion = 7;
          activationScripts.postActivation.text = pkgs.lib.mkOrder 9999 "mcp-secrets-activate fixture-bridge";
        };
        users.users.sqlite-backup-fixture = {
          name = "sqlite-backup-fixture";
          home = "/var/empty/sqlite-backup-fixture";
        };
        home-manager.users.sqlite-backup-fixture = {
          imports = [ inputs.area-sqlite-backup.homeManagerModules.sqlite-backup ];
          home = {
            username = "sqlite-backup-fixture";
            homeDirectory = "/var/empty/sqlite-backup-fixture";
            stateVersion = "26.05";
            sqliteBackup = {
              enable = true;
              rcloneDestinations.fixture.type = "local";
              databases = [
                {
                  name = "fixture";
                  path = database;
                  remote = "fixture";
                }
              ];
            };
          };
        };
      }
    ];
  };

  hm = host.config.home-manager.users.sqlite-backup-fixture;
  manifestPath = builtins.unsafeDiscardStringContext "${hm.home.sqliteBackup._manifestPath}";
  postActivation = host.config.system.activationScripts.postActivation.text;
  hasOrderedVerification =
    builtins.match "(.|\n)*mcp-secrets-activate fixture-bridge(.|\n)*sqlite-backup-verify-rclone-config(.|\n)*" postActivation
    != null;
in
assert pkgs.lib.assertMsg hasOrderedVerification
  "sqlite-backup-verify: the verifier must run after the MCP SOPS bridge";
assert pkgs.lib.assertMsg (pkgs.lib.hasInfix manifestPath postActivation)
  "sqlite-backup-verify: the activation text must reference the rendered backup manifest";
pkgs.runCommand "sqlite-backup-verify-wiring" { } ''
  touch $out
''
