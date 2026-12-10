# Negative fixture: the personal host replaces the approved cache policy with
# an extra private substituter.
{ lib, ... }:
{
  nix.settings.extra-substituters = lib.mkForce [ "https://attic.private.example" ];
}
