# Negative fixture: the real fabro-vm guest disables Darwin build dispatch. The
# option defaults must remain available and the renderer service must not be
# declared.
{ lib, ... }:
{
  fabro.darwinBuilder.enable = lib.mkForce false;
}
