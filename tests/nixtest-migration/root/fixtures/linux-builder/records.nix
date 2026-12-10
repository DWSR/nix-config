# Fixed machine-record data shared by the Linux builder policy fixtures
# (spec nixtest-root-contracts, task 2.1). These are the production values the
# personal host renders: the unchanged Darwin record and the Linux record that
# carries the committed fixture host-key pin. Fixtures copy these literals so a
# negative case only perturbs the one value it owns.
let
  darwinEndpoint = "ssh-ng://nix-builder@mac-builder.tuxedo-musical.ts.net";
  linuxEndpoint = "ssh-ng://builder@linux-builder.tuxedo-musical.ts.net";
  linuxSystem = "aarch64-linux";
  linuxClientKeyPath = "/run/secrets/linux-builder-client-key";
  darwinClientKeyPath = "/run/secrets/mac-builder-ssh-private-key";
  darwinHostKeyBase64 = "c3NoLWVkMjU1MTkgQUFBQUMzTnphQzFsWkRJMU5URTVBQUFBSU1XOEpoU2lLaXA3aVlHc3AyY08zVTBJTmNYeTliZkNRU0lPVEdvejRPcUkK";
  fixtureHostKey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f linux-builder\n";
  fixtureHostKeyBase64 = "c3NoLWVkMjU1MTkgQUFBQUMzTnphQzFsWkRJMU5URTVBQUFBSUFBQkFnTUVCUVlIQ0FrS0N3d05EZzhRRVJJVEZCVVdGeGdaR2hzY0hSNGYgbGludXgtYnVpbGRlcgo=";
in
{
  inherit
    darwinEndpoint
    linuxEndpoint
    linuxSystem
    linuxClientKeyPath
    darwinClientKeyPath
    darwinHostKeyBase64
    fixtureHostKey
    fixtureHostKeyBase64
    ;

  darwinRecord = "${darwinEndpoint} aarch64-darwin ${darwinClientKeyPath} 8 1 - - ${darwinHostKeyBase64}";
  linuxRecord = "${linuxEndpoint} ${linuxSystem} ${linuxClientKeyPath} 4 1 - - ${fixtureHostKeyBase64}";

  poisonedPrivateKey = "-----BEGIN OPENSSH PRIVATE KEY-----\nPOISONED_PRIVATE_KEY_MATERIAL\n-----END OPENSSH PRIVATE KEY-----\n";
  poisonedPrivateKeyMaterial = "POISONED_PRIVATE_KEY_MATERIAL";
  poisonedOauthSecret = "tskey-client-POISONED_OAUTH_SECRET_VALUE";
}
