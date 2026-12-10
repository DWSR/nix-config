# Negative fixture: the personal host keeps a nonzero local job limit.
{ lib, ... }:
{
  nix.settings.max-jobs = lib.mkForce 2;
}
