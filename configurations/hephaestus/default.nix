# NixOS host: hephaestus, the physical Beelink Mini S.
#
# The hardware profile, the nixpkgs minimal profile, and the state version;
# the host's role (mounts, services, secrets) has not been decided yet.
{ modulesPath, ... }:
{
  imports = [
    (modulesPath + "/profiles/minimal.nix")
    ../hardware/beelink-mini-s
  ];

  system.stateVersion = "26.11";
}
