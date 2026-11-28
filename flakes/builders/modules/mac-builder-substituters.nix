{ config, lib, ... }:

let
  inherit (lib) mkOption types;

  cfg = config.macBuilder;
in
{
  options.macBuilder = {
    substituters = mkOption {
      type = types.listOf types.str;
      default = [ ];
      description = "Public substituters the mac builder trusts.";
    };

    trustedPublicKeys = mkOption {
      type = types.listOf types.str;
      default = [ ];
      description = "Public cache keys matching {option}`macBuilder.substituters`.";
    };

    cachePolicySystem = mkOption {
      type = types.str;
      default = "aarch64-darwin";
      description = "The only host platform the cache policy admits.";
    };
  };

  config = {
    nix.settings = {
      substituters = lib.mkForce cfg.substituters;
      trusted-public-keys = lib.mkForce cfg.trustedPublicKeys;
    };

    assertions = [
      {
        assertion = !(builtins.hasAttr "extra-platforms" config.nix.settings);
        message = "mac-builder must not configure nix.settings.extra-platforms";
      }
      {
        assertion = builtins.all (value: builtins.match ".*(attic|private|.internal).*" value == null) (
          config.nix.settings.substituters ++ config.nix.settings.trusted-public-keys
        );
        message = "mac-builder cache policy must not include a private cache host";
      }
      {
        assertion = config.nixpkgs.hostPlatform.system == cfg.cachePolicySystem;
        message = "mac-builder cache policy requires the configured builder system";
      }
    ];
  };
}
