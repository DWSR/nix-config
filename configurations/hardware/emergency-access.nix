{ pkgs, ... }:
let
  rootPasswordHash = "$6$M1nklJ8EV7Ce83zq$wsv54VN.buwdwKYuXMWQM.2cbhdXdGCkEXZ/1skxxsafMdVynGGVtr9iNf2HCW4Twzq8CEn9k60WomE1lXlE4/";
in
{
  users.users.root.initialHashedPassword = rootPasswordHash;
  boot.initrd.systemd.emergencyAccess = rootPasswordHash;

  # systemd-sysusers creates declared accounts but does not remove old ones.
  # Remove the retired account before it runs, preserving its home directory.
  systemd.services.remove-chestnut-account = {
    description = "Remove the retired chestnut recovery account";
    # No local-fs.target ordering: it closes a cycle through
    # local-fs-pre.target -> systemd-tmpfiles-setup-dev -> systemd-sysusers,
    # and systemd breaks that cycle by dropping local-fs-pre and ESP/swap/zram
    # mounts. Root and /var are already mounted before systemd-sysusers runs.
    before = [ "systemd-sysusers.service" ];
    unitConfig.DefaultDependencies = false;
    wantedBy = [ "systemd-sysusers.service" ];
    path = [
      pkgs.coreutils
      pkgs.glibc.bin
      pkgs.shadow
    ];
    serviceConfig.Type = "oneshot";
    script = ''
      for file in passwd group shadow gshadow; do
        ${pkgs.util-linux}/bin/umount "/etc/$file" 2>/dev/null || true
      done

      if getent passwd chestnut >/dev/null 2>&1; then
        userdel chestnut
      fi
      if getent group chestnut >/dev/null 2>&1; then
        groupdel chestnut
      fi
    '';
  };
}
