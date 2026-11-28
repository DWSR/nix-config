{
  lib,
  ...
}:
let
  inherit (lib) mkOption types;
in
{
  options.macBuilder = {
    authorizedKeysSecret = mkOption {
      type = types.str;
      default = "builder-authorized-keys";
      description = "sops-nix secret name holding the builder's authorized public keys.";
    };

    authorizedKeysUser = mkOption {
      type = types.str;
      default = "nix-builder";
      description = "Non-admin account accepted for remote Nix builds.";
    };

    authorizedKeysUid = mkOption {
      type = types.int;
      default = 502;
      description = "UID for {option}`macBuilder.authorizedKeysUser`.";
    };

    authorizedKeysGid = mkOption {
      type = types.int;
      default = 20;
      description = "GID for {option}`macBuilder.authorizedKeysUser`.";
    };

    authorizedKeysGroup = mkOption {
      type = types.str;
      default = "staff";
      description = "Group owning the authorized-keys file.";
    };

    authorizedKeysHome = mkOption {
      type = types.str;
      default = "/Users/nix-builder";
      description = "Home directory for {option}`macBuilder.authorizedKeysUser`.";
    };
  };
}
