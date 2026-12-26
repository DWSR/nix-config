{ pkgs }:
pkgs.testers.runNixOSTest {
  name = "sysupdate-rsync-ingress-prerequisites";

  nodes.machine = _: {
    environment.systemPackages = [
      pkgs.rsync
      pkgs.systemd
    ];
    environment.etc."systemd/sysupdate.d/10-root.transfer".text = ''
      [Transfer]
      ProtectVersion=0.0.0

      [Source]
      Type=regular-file
      Path=/var/lib/sysupdate-test/source
      MatchPattern=nixos_@v_@u.root.zst

      [Target]
      Type=regular-file
      Path=/var/lib/sysupdate-test/target
      MatchPattern=nixos_@v_@u.root.zst
    '';
    environment.etc."systemd/sysupdate.d/20-verity.transfer".text = ''
      [Transfer]
      ProtectVersion=0.0.0

      [Source]
      Type=regular-file
      Path=/var/lib/sysupdate-test/source
      MatchPattern=nixos_@v_@u.verity.zst

      [Target]
      Type=regular-file
      Path=/var/lib/sysupdate-test/target
      MatchPattern=nixos_@v_@u.verity.zst
    '';
    environment.etc."systemd/sysupdate.d/30-uki.transfer".text = ''
      [Transfer]
      ProtectVersion=0.0.0

      [Source]
      Type=regular-file
      Path=/var/lib/sysupdate-test/source
      MatchPattern=nixos_@v.efi.zst

      [Target]
      Type=regular-file
      Path=/var/lib/sysupdate-test/target
      MatchPattern=nixos_@v.efi.zst
    '';
  };

  testScript = ''
    machine.start()
    machine.succeed("rsync --version | grep 'rsync  version 3.5.2'")
    machine.succeed("truncate -s 64M /tmp/ingress-volume.img")
    machine.succeed("mkfs.ext4 -F /tmp/ingress-volume.img")
    machine.succeed("mkdir -p /var/lib/sysupdate-test && mount -o loop /tmp/ingress-volume.img /var/lib/sysupdate-test")
    machine.succeed("mkdir -p /var/lib/sysupdate-test/source /var/lib/sysupdate-test/target")
    machine.succeed("touch /var/lib/sysupdate-test/source/nixos_1.2.3_01234567-89ab-cdef-0123-456789abcdef.root.zst")
    machine.succeed("touch /var/lib/sysupdate-test/source/nixos_1.2.3_01234567-89ab-cdef-0123-456789abcdef.verity.zst")
    machine.succeed("touch /var/lib/sysupdate-test/source/nixos_1.2.3.efi.zst")
    machine.succeed("${pkgs.systemd}/lib/systemd/systemd-sysupdate --version | grep '262.2'")
    machine.succeed("${pkgs.systemd}/lib/systemd/systemd-sysupdate list --definitions=/etc/systemd/sysupdate.d | grep '1.2.3'")
  '';
}
