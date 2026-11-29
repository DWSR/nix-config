# Area fixture for the SOPS bridge. It instantiates the exported darwin
# module with the area's own sops-nix input and neutral host values; no root
# flake, personal secret, or live Keychain entry is read.
{
  pkgs,
  lib,
  system,
  nix-darwin,
  sops-nix,
}:
let
  username = "mcp-sops-fixture";
  fixtureSopsFile = ./fixtures/mcp-sops-bridge.yaml;

  hostMetadata = {
    home-manager.users.${username}.home.mcp = {
      keychainSecrets = {
        "mcp-github-token" = "op://fixture/github-token";
      };
      ghAuthToken = "fixture";
      nixAccessTokenSecret = null;
    };
  };

  fixture = {
    options.home-manager.users = lib.mkOption {
      type = lib.types.attrsOf (
        lib.types.submodule {
          options.home.mcp = lib.mkOption {
            type = lib.types.submodule {
              options = {
                keychainSecrets = lib.mkOption {
                  type = lib.types.attrsOf lib.types.str;
                  default = { };
                };
                ghAuthToken = lib.mkOption {
                  type = lib.types.nullOr lib.types.str;
                  default = null;
                };
                nixAccessTokenSecret = lib.mkOption {
                  type = lib.types.nullOr lib.types.str;
                  default = null;
                };
              };
            };
            default = { };
          };
        }
      );
      default = { };
    };

    config = hostMetadata // {
      sops.defaultSopsFile = fixtureSopsFile;
      system.stateVersion = 7;
    };
  };

  host = nix-darwin.lib.darwinSystem {
    inherit system;
    specialArgs = {
      inherit username;
      sopsNix = sops-nix;
    };
    modules = [
      ../modules/mcp-sops-bridge.nix
      fixture
    ];
  };

  cfg = host.config;
  postActivation = cfg.system.activationScripts.postActivation.text;
  hasOrderedActivation =
    builtins.match "(.|\n)*sops-install-secrets(.|\n)*mcp-secrets-activate(.|\n)*" postActivation
    != null;
in
assert lib.assertMsg (
  cfg.sops.secrets ? "mcp-github-token"
) "mcp-sops-bridge fixture: the bridge must declare the neutral keychain secret";
assert lib.assertMsg (
  cfg.sops.secrets ? "gh-token"
) "mcp-sops-bridge fixture: the bridge must declare the neutral gh token";
assert lib.assertMsg (
  cfg.sops.secrets."mcp-github-token".sopsFile == fixtureSopsFile
) "mcp-sops-bridge fixture: secrets must use the fixture sops file";
assert lib.assertMsg (lib.hasInfix "/bin/mcp-secrets-activate ${username}" postActivation)
  "mcp-sops-bridge fixture: postActivation must run the bridge for the fixture user";
assert lib.assertMsg hasOrderedActivation
  "mcp-sops-bridge fixture: the bridge fragment must run after sops-install-secrets";
pkgs.runCommand "mcp-sops-bridge-fixture-${system}" { } ''
  touch $out
''
