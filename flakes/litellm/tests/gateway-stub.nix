# Neutral sops template stub for the gateway fixture. The deployed guest
# supplies the real sops-nix option and encrypted store; the fixture only
# needs a stable runtime path, never a secret value.
{ lib, ... }:
{
  options.sops.templates."litellm-env".path = lib.mkOption {
    type = lib.types.str;
    default = "/run/secrets/litellm-env";
  };

  config.system.stateVersion = "26.05";
}
