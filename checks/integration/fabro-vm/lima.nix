# Lima access assertions for the actual Fabro guest. The function takes the
# evaluated `nixosConfigurations.fabro-vm.config`; `flake.nix` keeps the
# `fabro-vm-guest-eval` selector and concatenates this family with the
# remaining legacy assertions in its original order.
{ pkgs }:
{ guest }:
let
  inherit (pkgs) lib;
in
[
  (lib.assertMsg guest.services.lima.enable "fabro-vm: services.lima must be enabled (lima-init + guestagent).")
  (lib.assertMsg guest.services.openssh.enable "fabro-vm: services.openssh must be enabled (Lima connects over SSH).")
  (lib.assertMsg (
    !guest.security.sudo.wheelNeedsPassword
  ) "fabro-vm: the cidata user needs passwordless sudo for Lima provisioning.")
  (lib.assertMsg guest.users.mutableUsers "fabro-vm: users.mutableUsers must stay true (lima-init creates the user imperatively).")
  # switch-to-configuration runs user activation for every logind user; without
  # a running user manager its child cannot connect to /run/user/501/bus and
  # nixos-rebuild exits 4.
  (lib.assertMsg
    (
      guest.systemd.services ? fabro-lima-user-manager
      && builtins.elem "multi-user.target" guest.systemd.services.fabro-lima-user-manager.wantedBy
      && guest.systemd.services.fabro-lima-user-manager.serviceConfig.RemainAfterExit
      && guest.systemd.services.fabro-lima-user-manager.unitConfig.Upholds == "user@501.service"
      && lib.hasInfix "enable-linger brandonmcnama" guest.systemd.services.fabro-lima-user-manager.script
      && lib.hasInfix "user@" guest.systemd.services.fabro-lima-user-manager.script
    )
    "fabro-vm: fabro-lima-user-manager must enable linger, start the cidata user manager, and Uphold it (switch-to-configuration connects to its dbus)."
  )
]
