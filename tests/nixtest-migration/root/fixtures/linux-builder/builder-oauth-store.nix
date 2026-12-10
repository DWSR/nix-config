# Negative fixture: the builder OAuth SOPS store is replaced with a plaintext
# Nix store containing the OAuth credential.
{ lib, ... }:
let
  records = import ./records.nix;
in
{
  sops.secrets."builder-tailscale-oauth-secret".sopsFile = lib.mkForce (
    builtins.toFile "root-linux-builder-poisoned-oauth-store" records.poisonedOauthSecret
  );
}
