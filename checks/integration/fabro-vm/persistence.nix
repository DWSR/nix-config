# Persistence assertions for the actual Fabro guest. The guest's
# `/var/lib/fabro` entry must use the mount tag the personal host's Lima module
# computes, and the Fabro service must get ReadWritePaths/RequiresMountsFor on
# the same share. `flake.nix` keeps the `fabro-vm-guest-eval` selector and
# concatenates these segments with the remaining legacy assertions in their
# original order.
{ pkgs }:
let
  inherit (pkgs) lib;
in
{
  # Called where the guest's fileSystems entry is asserted (after the Fabro
  # service segment and before the secrets segment).
  mkStateShareAssertions =
    { guest, hostMountTags }:
    let
      hostTagForFabro = builtins.head (
        map (mount: mount.tag) (builtins.filter (mount: mount.mountPoint == "/var/lib/fabro") hostMountTags)
      );
    in
    [
      # The state share must be a first-class fileSystems entry: nixos-lima's
      # lima-init re-appends its fstab block only at boot, so a post-boot
      # switch would otherwise regenerate /etc/fstab without the share, stop
      # var-lib-fabro.mount, and strand the fabro service (see the default.nix
      # comment on the entry). Device must equal the host config's computed
      # Lima tag so the share's mount unit text is stable across switches and
      # boots.
      (lib.assertMsg
        (
          guest.fileSystems ? "/var/lib/fabro"
          && guest.fileSystems."/var/lib/fabro".device == hostTagForFabro
          && guest.fileSystems."/var/lib/fabro".fsType == "virtiofs"
          &&
            guest.fileSystems."/var/lib/fabro".options == [
              "rw"
              "nofail"
            ]
        )
        "fabro-vm: fileSystems.\"/var/lib/fabro\" must declare the Lima share (virtiofs, host config's mount tag, rw+nofail) so switches keep the state share mounted."
      )
    ];

  # Called where the Fabro unit's mount wiring is asserted (after the
  # secrets segment).
  mkStateMountAssertions =
    { guest }:
    [
      (lib.assertMsg
        (
          builtins.elem "/var/lib/fabro" (guest.systemd.services.fabro.serviceConfig.ReadWritePaths or [ ])
          && builtins.elem "/var/lib/fabro" (
            let
              rmf = guest.systemd.services.fabro.unitConfig.RequiresMountsFor or "";
            in
            if builtins.isString rmf then lib.splitString " " rmf else rmf
          )
          # Render the actual unit file, so a misnested
          # serviceConfig/unitConfig key (or any other set-coercion failure in
          # the unit) fails the check instead of the guest at switch time.
          && lib.hasInfix "RequiresMountsFor=/var/lib/fabro" guest.systemd.units."fabro.service".text
        )
        "fabro-vm: the fabro service must get ReadWritePaths + RequiresMountsFor on /var/lib/fabro (the host state share)."
      )
      (lib.assertMsg (builtins.elem "lima-init.service" (
        guest.systemd.services.fabro.after or [ ]
      )) "fabro-vm: the fabro service must start after lima-init (which mounts the state share).")
    ];
}
