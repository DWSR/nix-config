# Disposable cold-boot regression for the Linux builder role. The SOPS
# producer is a test-only oneshot that writes fixture credentials to the same
# paths, so the real sops-install-secrets -> builder-authorized-keys -> sshd
# dependency chain still runs without production secrets. Tailscale enrollment
# is disabled; the test only proves local SSH startup and firewall behavior.
{
  pkgs,
  lib,
  nixosLimaModule,
  ...
}:
let
  testSopsProducer = {
    description = "Test-only SOPS producer for the Linux builder role";
    wantedBy = [ "sysinit.target" ];
    before = [
      "builder-authorized-keys.service"
      "sshd-keygen.service"
      "sshd.service"
    ];
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
    };
    script = ''
      set -eu
      ${pkgs.coreutils}/bin/install -d -m 0755 /run/secrets
      ${pkgs.openssh}/bin/ssh-keygen -q -t ed25519 -N "" -f /run/secrets/builder-ssh-host-key
      ${pkgs.coreutils}/bin/chmod 0400 /run/secrets/builder-ssh-host-key
      printf '%s\n' 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f test-only-builder' > /run/secrets/builder-authorized-keys
      ${pkgs.coreutils}/bin/chmod 0400 /run/secrets/builder-authorized-keys
      printf '%s\n' 'test-only-tailscale-oauth' > /run/secrets/builder-tailscale-oauth-secret
      ${pkgs.coreutils}/bin/chmod 0400 /run/secrets/builder-tailscale-oauth-secret
    '';
  };

  commonNode = {
    system.stateVersion = "26.05";
    # Name the shared test NIC enp0s1 directly so the role's firewall rule
    # and the client connection exercise the same interface.
    virtualisation.interfaces.enp0s1 = {
      vlan = 2;
      assignIP = false;
    };
    environment.systemPackages = [
      pkgs.bash
      pkgs.coreutils
      pkgs.iproute2
    ];
  };
in
{
  suites."linux-builder-cold-boot" = {
    pos = __curPos;
    tests = [
      {
        name = "linux-builder cold boot";
        type = "vm";
        vmConfig = {
          nodes.machine = {
            imports = [
              commonNode
              nixosLimaModule
              ../../flakes/builders/modules/linux-builder.nix
            ];

            # Keep the role's real firewall and sshd wiring, but do not enroll
            # the disposable node in a tailnet or run Lima's first-boot cidata
            # initialization. The real guest supplies both out of band.
            services.lima.enable = lib.mkForce false;
            services.tailscale.enable = lib.mkForce false;
            systemd.services.builder-tailscale-auth.wantedBy = lib.mkForce [ ];

            systemd.services.sops-install-secrets = testSopsProducer;
          };

          nodes.client = {
            imports = [ commonNode ];
          };

          testScript = ''
            start_all()

            machine.wait_for_unit("sops-install-secrets.service")
            machine.wait_for_unit("builder-authorized-keys.service")
            machine.wait_for_unit("sshd.service")
            machine.wait_for_open_port(22)

            mode = machine.succeed("stat -c %a /home/builder/.ssh/authorized_keys").strip()
            assert mode == "600", f"authorized_keys mode was {mode}, expected 0600"

            # The qemu NIC appears as eth1 with enp0s4 as an alternative
            # name, while the user-network NIC owns the enp0s1 altname. Free
            # that altname, move the VLAN 2 NIC to the role's predictable
            # Lima name, and put the test-only address on it. The firewall
            # rule already targets enp0s1, so the client takes that path.
            machine.succeed("${pkgs.iproute2}/bin/ip link property del dev eth0 altname enp0s1")
            machine.succeed("${pkgs.iproute2}/bin/ip link set eth1 name enp0s1")
            machine.succeed("${pkgs.iproute2}/bin/ip addr replace 192.168.2.1/24 dev enp0s1")
            machine.succeed("${pkgs.iproute2}/bin/ip link set enp0s1 up")

            client.wait_for_unit("network.target")
            client.succeed("if [ -e /sys/class/net/enp0s1 ]; then dev=enp0s1; else dev=eth1; fi; ${pkgs.iproute2}/bin/ip addr replace 192.168.2.2/24 dev \"$dev\"; ${pkgs.iproute2}/bin/ip link set \"$dev\" up")
            client.wait_until_succeeds("${pkgs.iproute2}/bin/ip route get 192.168.2.1")

            client.succeed("${pkgs.coreutils}/bin/timeout 10 ${pkgs.bash}/bin/bash -c 'exec 3<>/dev/tcp/192.168.2.1/22'")
          '';
        };
      }
    ];
  };
}
