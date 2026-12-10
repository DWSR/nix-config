# Negative fixture: the Linux client-key SOPS store contains a plaintext
# private key instead of an encrypted store.
{ lib, ... }:
let
  records = import ./records.nix;
in
{
  sops.secrets.linux-builder-client-key.sopsFile = lib.mkForce (
    builtins.toFile "root-linux-builder-poisoned-client-key" records.poisonedPrivateKey
  );
}
