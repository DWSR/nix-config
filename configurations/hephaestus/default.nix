# NixOS host: hephaestus, the physical Beelink Mini S.
#
# The hardware profile, the A/B sysupdate disk layout, the nixpkgs minimal
# profile, and the state version; the host's role (services, secrets) has not
# been decided yet.
{ modulesPath, ... }:
{
  imports = [
    (modulesPath + "/profiles/minimal.nix")
    ../hardware/beelink-mini-s
    ../hardware/sysupdate-layout.nix
  ];

  system.stateVersion = "26.11";
}
