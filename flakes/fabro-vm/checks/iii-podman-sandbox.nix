# Disposable rootless Podman and private iii fixture (spec
# iii-podman-sandbox, task 1.3; requirements 1.4, 5.1, 7.2; design "Policy and
# Podman driver", "Testing Strategy -> Disposable aarch64-linux NixOS check",
# and "Architecture -> Adapter: registration and wire contract").
#
# One emulated-friendly NixOS node carries the whole fixture:
#
#   * a mapped account: a dedicated static unprivileged user (`sandbox`,
#     1500:1500) with its own subordinate UID/GID ranges, no sudo, and no
#     membership in the podman or docker groups, so it has no rootful socket
#     authority;
#   * a user session: lingering is on and `user@1500.service` is the delegated
#     cgroup v2 subtree the rootless runtime needs;
#   * an isolated config and store: every Podman call goes through
#     `sandbox-podman` (`../tests/iii-podman-sandbox/private-podman.sh`), which
#     pins CONTAINERS_CONF, CONTAINERS_STORAGE_CONF, HOME/XDG state, the
#     runtime directory, and a graphroot under the account's home, and drops
#     Podman connection and override variables inherited from the caller;
#   * a preloaded image: `podman load` of the reference image from task 1.2 in
#     that context, with the resolved image ID compared to the documented
#     manifest digest;
#   * a private worker listener: the pinned engine on loopback with a
#     top-level `sandbox` binding and no adapter worker registered.
#
# What runs here, on a capable builder:
#   * the canary starts the reference image in real rootless Podman, the fixed
#     keeper answers a framed probe, and the workload identity is the image's
#     non-root user;
#   * the public `sandbox::adapter::info` call against the bound-but-absent
#     adapter returns `S301` (bound adapter not connected), not `S303` (no
#     binding), `S304`, or a result - the adapter-unavailable precondition that
#     requirement 1.4 asks for.
#
# What this file cannot prove here: this environment has no Linux host with
# working rootless Podman, and its `aarch64-linux` builder exposes neither the
# `kvm` nor the `nixos-test` scheduler feature, so the fixture is
# evaluation-verified only (see the Implementation Notes in tasks.md). Do not
# substitute a mock for these gates: starting a real container and observing
# the real router reply are the point.
{
  pkgs,
}:
let
  inherit (pkgs) lib;

  # The reference image and its documented manifest identity (task 1.2).
  sandboxPodman = pkgs.callPackage ../sandbox-podman/package.nix { };
  image = pkgs.callPackage ../sandbox-podman/image.nix { inherit sandboxPodman; };
  imageReference = "localhost/sandbox-podman:latest";
  imageDigest = lib.removeSuffix "\n" (builtins.readFile image.digest);

  # The fixture's fixed identity. The subordinate ranges are disjoint from the
  # host's other accounts and from the deployed Fabro account.
  sandboxUser = "sandbox";
  sandboxUid = 1500;
  sandboxGid = 1500;
  home = "/home/${sandboxUser}";
  configHome = "${home}/.config";
  dataHome = "${home}/.local/share";
  stateHome = "${home}/.local/state";
  cacheHome = "${home}/.cache";
  runtimeDir = "/run/user/${toString sandboxUid}";
  tmpDir = "${home}/tmp";
  graphRoot = "${dataHome}/containers/storage";
  runRoot = "${runtimeDir}/containers";

  # Private Podman configuration. The storage locations are the only writable
  # paths, so preload, run, inspect, and cleanup share one store; the files
  # themselves are read-only store paths so they cannot drift between steps.
  containersConf = pkgs.writeText "sandbox-containers.conf" ''
    [engine]
    events_logger = "file"
    runtime = "crun"
    compose_providers = []
  '';
  storageConf = pkgs.writeText "sandbox-storage.conf" ''
    [storage]
    driver = "overlay"
    graphroot = "${graphRoot}"
    runroot = "${runRoot}"
  '';

  privatePodman = pkgs.writeShellApplication {
    name = "sandbox-podman";
    runtimeInputs = [
      pkgs.podman
      pkgs.coreutils
    ];
    text = lib.replaceStrings
      [
        "@home@"
        "@configHome@"
        "@dataHome@"
        "@stateHome@"
        "@cacheHome@"
        "@runtimeDir@"
        "@tmpDir@"
        "@containersConf@"
        "@storageConf@"
      ]
      [
        home
        configHome
        dataHome
        stateHome
        cacheHome
        runtimeDir
        tmpDir
        "${containersConf}"
        "${storageConf}"
      ]
      (builtins.readFile ../tests/iii-podman-sandbox/private-podman.sh);
  };

  # Reusable invocation probe for the public router (task 5.1 reuses it).
  probe = pkgs.writeShellApplication {
    name = "iii-call-probe";
    runtimeInputs = [ pkgs.iii ];
    text = builtins.readFile ../tests/iii-podman-sandbox/probe.sh;
  };

  # The framed keeper exchange the canary feeds the container's fixed entry
  # point: one probe request in, one ready reply out.
  keeperExchange = pkgs.runCommand "sandbox-podman-keeper-exchange" { nativeBuildInputs = [ pkgs.python3 ]; } ''
    python3 - <<'PY'
    import json
    import pathlib

    def frame(payload):
        body = json.dumps(payload, separators=(",", ":")).encode()
        return bytes([1]) + len(body).to_bytes(4, "big") + body

    pathlib.Path("probe.bin").write_bytes(frame({"Keeper": "Probe"}))
    pathlib.Path("reply.bin").write_bytes(frame({"Keeper": {"protocol": 1}}))
    PY
    mkdir -p $out
    mv probe.bin reply.bin $out/
  '';

  # The private engine configuration: the top-level sandbox binding the router
  # reads, and no adapter worker, so the binding stays unresolved until an
  # adapter connects (S301) rather than absent (S303).
  #
  # `workers:` must stay empty. iii 0.26.0 rejects any declared worker
  # (`[UNSUPPORTED_CONFIG_WORKERS]`) and injects the mandatory ones, including
  # the worker manager, itself; the manager's own listener settings are runtime
  # configuration, not config file.
  engineConfig = (pkgs.formats.yaml { }).generate "iii-private-config.yaml" {
    sandbox = {
      adapter = "sandbox-podman";
      namespace = "podman-sandbox";
    };
    workers = [ ];
  };

  engineAddress = "ws://127.0.0.1:49134";
  iii = "${pkgs.iii}/bin/iii";
  netcat = "${pkgs.netcat}/bin/nc";

  su = "${pkgs.util-linux}/bin/runuser";
  jq = "${pkgs.jq}/bin/jq";
  cmp = "${pkgs.diffutils}/bin/cmp";
in
pkgs.testers.runNixOSTest {
  name = "iii-podman-sandbox";

  # A builder without KVM may run the fixture emulated; the runtime controls
  # under test do not depend on hardware acceleration.
  requiredFeatures.kvm = false;

  nodes.machine =
    { ... }:
    {
      virtualisation.podman.enable = true;

      users.groups.${sandboxUser}.gid = lib.mkForce sandboxGid;
      users.users.${sandboxUser} = {
        isNormalUser = true;
        uid = lib.mkForce sandboxUid;
        group = sandboxUser;
        home = home;
        createHome = true;
        # Explicit, disjoint subordinate ranges: the mapped account is the
        # only owner of these IDs.
        autoSubUidGidRange = false;
        subUidRanges = [
          {
            startUid = 150000;
            count = 65536;
          }
        ];
        subGidRanges = [
          {
            startGid = 150000;
            count = 65536;
          }
        ];
        # The user manager starts at boot, so the delegated cgroup subtree and
        # /run/user/1500 exist without an interactive login.
        linger = true;
        # No sudo and no podman/docker group: the account has no rootful
        # path.
        extraGroups = [ ];
      };
      security.sudo.enable = lib.mkForce false;

      # The private mounts.conf lookup path for a rootless user. The node
      # declares no /etc/containers/mounts.conf; the test asserts that too.
      systemd.tmpfiles.settings."10-iii-podman-sandbox" = {
        "${configHome}/containers".d = {
          user = sandboxUser;
          group = sandboxUser;
          mode = "0755";
        };
        "${configHome}/containers/mounts.conf".f = {
          user = sandboxUser;
          group = sandboxUser;
          mode = "0644";
        };
        "${tmpDir}".d = {
          user = sandboxUser;
          group = sandboxUser;
          mode = "0755";
        };
      };

      # The private engine: loopback only, no CM v host wiring, no tailnet.
      systemd.services.iii-private = {
        description = "private iii engine for the sandbox fixture (loopback only)";
        wantedBy = [ "multi-user.target" ];
        environment.III_TELEMETRY_ENABLED = "false";
        serviceConfig = {
          ExecStart = lib.escapeShellArgs [
            iii
            "--config"
            "${engineConfig}"
            "--no-update-check"
          ];
          DynamicUser = true;
          StateDirectory = "iii-private";
          WorkingDirectory = "/var/lib/iii-private";
          NoNewPrivileges = true;
          PrivateTmp = true;
          ProtectSystem = "strict";
          ProtectHome = true;
          # The worker manager binds 0.0.0.0 by default and iii 0.26.0 rejects
          # a declared `workers:` entry, so the runtime listener settings are not
          # a config-file knob. Its own network namespace gives the engine
          # exactly one interface - loopback - which is the private listener
          # the design asks for, and the probe joins that namespace.
          PrivateNetwork = true;
          RestrictAddressFamilies = [
            "AF_UNIX"
            "AF_INET"
            "AF_INET6"
          ];
          Restart = "no";
        };
      };

      # A neutral value keeps the fixture from inheriting anything about the
      # deployed guest.
      networking.hostName = "iii-podman-sandbox";
    };

  testScript = ''
    start_all()

    machine.wait_for_unit("multi-user.target")

    with subtest("mapped account has its own subordinate ID ranges"):
        passwd = machine.succeed("getent passwd ${sandboxUser}")
        assert passwd.startswith("${sandboxUser}:x:${toString sandboxUid}:${toString sandboxGid}:"), passwd
        subuid = machine.succeed("cat /etc/subuid")
        assert "${sandboxUser}:150000:65536" in subuid, subuid
        subgid = machine.succeed("cat /etc/subgid")
        assert "${sandboxUser}:150000:65536" in subgid, subgid
        groups = machine.succeed("id -nG ${sandboxUser}").split()
        assert not ({"podman", "docker"} & set(groups)), groups

    with subtest("user session delegates the cgroup controllers"):
        machine.wait_for_unit("user@${toString sandboxUid}.service")
        machine.succeed("test -S ${runtimeDir}/bus")
        controllers = machine.succeed(
            "cat /sys/fs/cgroup/user.slice/user-${toString sandboxUid}.slice/cgroup.controllers"
        ).split()
        for controller in ["cpu", "memory", "pids"]:
            assert controller in controllers, (controller, controllers)

    with subtest("private Podman context is isolated from the host store"):
        machine.succeed("test ! -e /etc/containers/mounts.conf")
        graphroot = machine.succeed(
            "${su} -u ${sandboxUser} -- ${privatePodman}/bin/sandbox-podman info --format '{{.Store.GraphRoot}}'"
        ).strip()
        assert graphroot == "${graphRoot}", graphroot
        runroot = machine.succeed(
            "${su} -u ${sandboxUser} -- ${privatePodman}/bin/sandbox-podman info --format '{{.Store.RunRoot}}'"
        ).strip()
        assert runroot == "${runRoot}", runroot

    with subtest("preload resolves the documented image digest"):
        machine.succeed(
            "${su} -u ${sandboxUser} -- ${privatePodman}/bin/sandbox-podman load -i ${image.archive}"
        )
        resolved = machine.succeed(
            "${su} -u ${sandboxUser} -- ${privatePodman}/bin/sandbox-podman image inspect ${imageReference} | ${jq} -r '.[0].Id'"
        ).strip()
        assert resolved == "${imageDigest}", (resolved, "documented: ${imageDigest}")

    with subtest("canary starts in real rootless Podman"):
        machine.succeed(
            "${su} -u ${sandboxUser} -- ${privatePodman}/bin/sandbox-podman run "
            "--rm -i --name sandbox-canary --network none ${imageReference} "
            "< ${keeperExchange}/probe.bin > /tmp/keeper-reply.bin"
        )
        machine.succeed("${cmp} ${keeperExchange}/reply.bin /tmp/keeper-reply.bin")
        uid = machine.succeed(
            "${su} -u ${sandboxUser} -- ${privatePodman}/bin/sandbox-podman run "
            "--rm ${imageReference} /bin/bash -c 'echo $UID'"
        ).strip()
        assert uid == "1000", uid
        remaining = machine.succeed(
            "${su} -u ${sandboxUser} -- ${privatePodman}/bin/sandbox-podman ps -a -q"
        ).strip()
        assert remaining == "", remaining

    with subtest("public sandbox call reports S301 before the adapter connects"):
        machine.wait_for_unit("iii-private.service")
        engine_pid = machine.succeed(
            "systemctl show -p MainPID --value iii-private.service"
        ).strip()
        assert engine_pid != "0", engine_pid
        # The engine's listener is reachable only inside its own network
        # namespace: the node's loopback has nothing on the worker port.
        machine.fail("${netcat} -z 127.0.0.1 49134")
        machine.wait_until_succeeds(
            "nsenter -t ''${engine_pid} -n ${netcat} -z 127.0.0.1 49134",
            timeout=60,
        )
        # The router itself is registered: the failure below is the missing
        # adapter, not a missing function.
        described = machine.succeed(
            "nsenter -t ''${engine_pid} -n "
            "${probe}/bin/iii-call-probe ${engineAddress} 'engine::functions::info' "
            "'{\"function_id\": \"sandbox::adapter::info\"}'"
        )
        assert "sandbox::adapter::info" in described, described
        failure = machine.fail(
            "nsenter -t ''${engine_pid} -n "
            "${probe}/bin/iii-call-probe ${engineAddress} 'sandbox::adapter::info' '{}'"
        )
        assert "S301" in failure, failure
        assert "\"adapter\": \"sandbox-podman\"" not in failure, failure
  '';
}
