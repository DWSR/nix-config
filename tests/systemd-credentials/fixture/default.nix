# Evaluated inventory fixture for no-direct-sops-unit-paths.
#
# One SOPS secret uses a custom path resolved through an alias; the rendered
# template lands under /run/secrets/rendered. The service, hook, user unit,
# and raw unit below exercise the same inventory/scanner path as the real
# hosts without invoking Nix from inside the check build.
{ config, ... }:
let
  secretPathAlias = "/run/secrets/fixture/custom-secret";
in
{
  sops = {
    defaultSopsFile = ./secrets.yaml;
    validateSopsFiles = false;
    useSystemdActivation = false;
    age.keyFile = "/var/lib/sops-nix/key.txt";
    age.sshKeyPaths = [ ];
    gnupg.sshKeyPaths = [ ];

    secrets."fixture-secret" = {
      path = secretPathAlias;
      mode = "0400";
    };

    templates."fixture-env".content = ''
      FIXTURE_SECRET=${config.sops.placeholder."fixture-secret"}
    '';
  };

  systemd.services.fixture-script = {
    enable = true;
    serviceConfig = {
      Type = "oneshot";
      EnvironmentFile = config.sops.templates."fixture-env".path;
      LoadCredential = "fixture-secret:${config.sops.secrets."fixture-secret".path}";
    };
    script = ''
      # Fixture comment: projection of the annotated script body.
      cat ${config.sops.secrets."fixture-secret".path}
    '';
  };

  systemd.services.fixture-hook = {
    enable = true;
    preStart = ''
      install -m 0600 ${config.sops.secrets."fixture-secret".path} /run/fixture-hook
    '';
    serviceConfig.Type = "oneshot";
  };

  systemd.user.units."fixture-user.service" = {
    text = ''
      [Service]
      ExecStart=/bin/true --token /run/secrets/fixture/custom-secret
    '';
  };

  systemd.units."fixture-dropin.service" = {
    text = ''
      [Service]
      Environment=FIXTURE_TOKEN=/run/secrets/fixture/custom-secret
    '';
  };

  # These references must pass: a lookalike root, a full-line comment,
  # descriptive metadata, and a pure deny rule.
  systemd.units."fixture-lookalike.service" = {
    text = ''
      [Service]
      Environment=BACKUP=/run/secrets-backup/fixture
      # Environment=COMMENTED=/run/secrets/fixture/custom-secret
      Description=mentions /run/secrets/fixture/custom-secret in prose
      InaccessiblePaths=/run/secrets/fixture/custom-secret
    '';
  };
}
