# NixOS host: hephaestus, the physical Beelink Mini S.
#
# Only the hardware profile and the state version so far; the host's role
# (mounts, services, secrets) has not been decided yet.
{ ... }:
{
  imports = [ ../hardware/beelink-mini-s ];

  system.stateVersion = "26.11";
}
