# Disposable Linux integration fixture for the `sandbox-podman` adapter
# (spec iii-podman-sandbox, task 1.3; Requirements 1.4, 5.1, 7.2; design
# "Policy and Podman driver" and "Testing Strategy"). The check boots the
# dedicated rootless Podman account and private iii engine, proves the canary
# image runs in the private store, and proves the public sandbox router answers
# S301 before the adapter is connected. Later tasks extend the same node and
# probe instead of introducing a second backend or a mock.
{
  pkgs,
  nixpkgs,
  sandboxPodman,
  sandboxPodmanImage,
  iiiPackage,
  probe,
  probeTest,
  username ? "sandbox-podman",
}:
let
  inherit (pkgs) lib;

  uid = 1730;
  enginePort = 49134;

  fixture = import ./lib/iii-podman-fixture.nix {
    inherit
      lib
      pkgs
      sandboxPodman
      sandboxPodmanImage
      iiiPackage
      probe
      ;
  };

  canaryImage = pkgs.dockerTools.buildImage {
    name = "sandbox-podman-canary";
    tag = "1";
    compressor = "none";
    copyToRoot = pkgs.buildEnv {
      name = "sandbox-podman-canary-root";
      paths = [
        pkgs.bashInteractive
        pkgs.coreutils
      ];
      pathsToLink = [ "/bin" ];
    };
    config = {
      Cmd = [
        "/bin/bash"
        "-c"
        "printf canary-ok"
      ];
    };
  };

  podmanInfo = pkgs.writeShellScript "sandbox-podman-info" ''
    set -euo pipefail
    . /etc/sandbox-podman/env.sh
    exec ${pkgs.podman}/bin/podman info --format '{{json .}}'
  '';

  podmanImageExists = pkgs.writeShellScript "sandbox-podman-image-exists" ''
    set -euo pipefail
    . /etc/sandbox-podman/env.sh
    exec ${pkgs.podman}/bin/podman image exists "$1"
  '';

  podmanUnshare = pkgs.writeShellScript "sandbox-podman-unshare" ''
    set -euo pipefail
    . /etc/sandbox-podman/env.sh
    exec ${pkgs.podman}/bin/podman unshare "$@"
  '';

  canary = pkgs.writeShellScript "sandbox-podman-canary" ''
    set -euo pipefail
    . /etc/sandbox-podman/env.sh
    ${pkgs.podman}/bin/podman load -i ${canaryImage} >/dev/null
    exec ${pkgs.podman}/bin/podman run --rm --network none \
      localhost/sandbox-podman-canary:1
  '';
in
pkgs.testers.runNixOSTest {
  name = "iii-podman-sandbox";

  nodes.machine =
    { ... }:
    {
      imports = [ fixture ];
      virtualisation = {
        cores = 2;
        memorySize = 3072;
        diskSize = 8192;
      };
    };

  testScript = ''
    import json

    start_all()
    machine.wait_for_unit("multi-user.target")

    # The probe's own contract tests run first, so a probe regression fails
    # with the probe rather than a misleading downstream assertion.
    machine.succeed(
        "SANDBOX_PODMAN_PROBE=${probe} ${pkgs.python3}/bin/python3 ${probeTest}"
    )

    # The mapped account is static, has disjoint subordinate IDs, and owns a
    # lingering user session with delegated cgroups.
    machine.succeed("grep -Eq '^${username}:x:${toString uid}:${toString uid}:' /etc/passwd")
    machine.succeed("grep -qx '${username}:200000:65536' /etc/subuid")
    machine.succeed("grep -qx '${username}:200000:65536' /etc/subgid")
    machine.succeed("test -e /var/lib/systemd/linger/${username}")
    machine.wait_until_succeeds("test -S /run/user/${toString uid}/systemd/private", timeout=120)
    machine.succeed("test \"$(stat -c %u /run/user/${toString uid})\" = ${toString uid}")

    # The reference image is preloaded into the private store before the
    # engine starts.
    machine.wait_until_succeeds(
        "test -s /var/lib/sandbox-podman/preloaded-image-reference", timeout=300
    )
    reference = machine.succeed(
        "cat /var/lib/sandbox-podman/preloaded-image-reference"
    ).strip()
    digest = machine.succeed("cat ${sandboxPodmanImage}/digest").strip()
    assert reference == "localhost/sandbox-podman-reference@" + digest, reference
    machine.succeed(
        "/run/wrappers/bin/su -s ${pkgs.bashInteractive}/bin/bash ${username} -c '"
        + "${podmanImageExists}"
        + " "
        + reference
        + "'"
    )
    machine.succeed(
        "test \"$(stat -c %U /var/lib/sandbox-podman/containers/storage)\" = ${username}"
    )
    machine.succeed("test ! -s /var/lib/sandbox-podman/.config/containers/mounts.conf")

    # `podman info` is the effective-context assertion: rootless execution,
    # the explicit graphroot/runroot, and the systemd cgroup manager.
    info = json.loads(
        machine.succeed("/run/wrappers/bin/su -s ${pkgs.bashInteractive}/bin/bash ${username} -c '${podmanInfo}'")
    )
    assert info["host"]["security"]["rootless"] is True, info["host"]
    assert info["store"]["graphRoot"] == "/var/lib/sandbox-podman/containers/storage", info["store"]
    assert info["store"]["runRoot"] == "/run/user/${toString uid}/containers", info["store"]
    assert info["host"]["cgroupManager"] == "systemd", info["host"]
    assert info["host"]["cgroupVersion"] == "v2", info["host"]

    # The account's subordinate IDs are the mapping rootless Podman uses:
    # namespace root is the account UID, and the first subordinate ID starts
    # at 200000.
    uid_map = machine.succeed(
        "/run/wrappers/bin/su -s ${pkgs.bashInteractive}/bin/bash ${username} -c '"
        + "${podmanUnshare}"
        + " cat /proc/self/uid_map'"
    )
    mappings = {
        int(inner): (int(outer), int(count))
        for inner, outer, count in (line.split() for line in uid_map.splitlines() if line.strip())
    }
    assert mappings.get(0) == (${toString uid}, 1), uid_map
    assert mappings.get(1) == (200000, 65536), uid_map

    # The independent canary is unrelated to the reference image. It must
    # start in the real rootless engine and print its own marker.
    canary_output = machine.succeed(
        "/run/wrappers/bin/su -s ${pkgs.bashInteractive}/bin/bash ${username} -c '${canary}'"
    ).strip()
    assert canary_output == "canary-ok", canary_output
    assert machine.succeed(
        "/run/wrappers/bin/su -s ${pkgs.bashInteractive}/bin/bash ${username} -c '${pkgs.podman}/bin/podman ps -q'"
    ).strip() == ""

    # The fixture account has no rootful Podman authority and no sudo.
    machine.fail("/run/wrappers/bin/su -s ${pkgs.bashInteractive}/bin/bash ${username} -c 'test -w /run/podman/podman.sock'")
    machine.fail("/run/wrappers/bin/su -s ${pkgs.bashInteractive}/bin/bash ${username} -c 'command -v sudo'")

    # The private engine owns a loopback-only worker listener.
    machine.wait_for_open_port(${toString enginePort}, timeout=120)
    listeners = machine.succeed("ss -ltn")
    assert "127.0.0.1:${toString enginePort}" in listeners, listeners
    assert "0.0.0.0:${toString enginePort}" not in listeners, listeners
    assert "[::]:${toString enginePort}" not in listeners, listeners

    # With no adapter connected, the public sandbox router must fail closed
    # with S301 instead of falling back to another backend.
    probe_command = (
        "${pkgs.python3}/bin/python3 ${probe} call sandbox::catalog::list "
        "--engine ws://127.0.0.1:${toString enginePort} --json '{}' "
        "--iii-bin ${lib.getExe iiiPackage} --expect-error S301"
    )
    machine.wait_until_succeeds(probe_command, timeout=180)
    assert machine.succeed(probe_command).strip() == "S301"
  '';
}
