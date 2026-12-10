# Negative fixture: the real mac-builder host trusts a private cache host. The
# public cache values otherwise stay unchanged. The host's own cache-policy
# assertion must reject the store with its documented message.
{ lib, ... }:
{
  nix.settings.substituters = lib.mkOverride 40 [
    "https://cache.nixos.org/"
    "https://nix-community.cachix.org"
    "https://attic.private.example"
  ];
}
