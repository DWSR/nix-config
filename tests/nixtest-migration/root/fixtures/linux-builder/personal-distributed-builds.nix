# Negative fixture: the personal host enables global distributed builds.
{ lib, ... }:
{
  nix.distributedBuilds = lib.mkForce true;
}
