# Declarative contract for the SOPS bridge: the neutral nix-darwin fixture
# declares the bridge secrets from the fixture SOPS file and orders the
# activation fragment after sops-install-secrets. Ports the five baseline
# assertions from flakes/mcp/tests/mcp-sops-bridge.nix without its
# import-time asserts.
{
  pkgs,
  system,
  nixDarwin,
  sopsNix,
  ...
}:
let
  inherit (pkgs) lib;

  username = "mcp-sops-fixture";
  fixtureSopsFile = ../fixtures/mcp-sops-bridge.yaml;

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

  host = nixDarwin.lib.darwinSystem {
    inherit system;
    specialArgs = {
      inherit username;
      inherit sopsNix;
    };
    modules = [
      ../../modules/mcp-sops-bridge.nix
      fixture
    ];
  };

  cfg = host.config;
  postActivation = cfg.system.activationScripts.postActivation.text;

  hasMcpGithubToken = cfg.sops.secrets ? "mcp-github-token";
  hasGhToken = cfg.sops.secrets ? "gh-token";
  sopsFileMatches =
    hasMcpGithubToken && cfg.sops.secrets."mcp-github-token".sopsFile == fixtureSopsFile;
  runsBridgeForFixtureUser = lib.hasInfix "/bin/mcp-secrets-activate ${username}" postActivation;
  hasOrderedActivation =
    builtins.match "(.|\n)*sops-install-secrets(.|\n)*mcp-secrets-activate(.|\n)*" postActivation
    != null;
in
{
  suites."mcp/sops-bridge".tests = [
    {
      name = "SOPS bridge declares fixture secrets and activation ordering";
      type = "assertions";
      assertions = {
        "the bridge declares the neutral keychain secret" = hasMcpGithubToken;
        "the bridge declares the neutral gh token" = hasGhToken;
        "the bridge secrets use the fixture sops file" = sopsFileMatches;
        "postActivation runs the bridge for the fixture user" = runsBridgeForFixtureUser;
        "the bridge fragment runs after sops-install-secrets" = hasOrderedActivation;
      };
    }
  ];
}
