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

  # systemd-boot on the layout's ESP. Kept as systemd-boot because lanzaboote
  # (planned, for Secure Boot) builds on it; switching later means
  # `systemd-boot.enable = lib.mkForce false;` plus `boot.lanzaboote.enable`.
  boot.loader = {
    systemd-boot = {
      enable = true;
      # Bound the generation count so the 512M ESP cannot fill.
      configurationLimit = 3;
    };
    efi.canTouchEfiVariables = true;
  };
}
