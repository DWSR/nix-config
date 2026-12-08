# Disposable rootless Podman + private iii fixture for the `sandbox-podman`
# adapter (spec iii-podman-sandbox, task 1.3; Requirements 1.4, 5.1, 7.2;
# design "Policy and Podman driver" and "Testing Strategy").
#
# The fixture is a single-purpose NixOS node: one static unprivileged account
# with disjoint subordinate IDs and a lingering systemd user session, an
# explicit private containers/storage configuration and store, the reference
# image preloaded into that store, and a loopback-only iii engine with the
# `sandbox` binding and no adapter process connected yet. The independent
# canary image is deliberately unrelated to the reference image so the check
# proves rootless Podman itself instead of the adapter's image.
{
  lib,
  pkgs,
  sandboxPodman,
  sandboxPodmanImage,
  iiiPackage,
  probe,
}:
let
  username = "sandbox-podman";
  uid = 1730;
  gid = 1730;
  home = "/var/lib/sandbox-podman";
  etc = "/etc/sandbox-podman";
  enginePort = 49134;
  engineUrl = "ws://127.0.0.1:${toString enginePort}";

  engineConfig = (pkgs.formats.yaml { }).generate "iii-podman-sandbox-engine.yaml" {
    workers = [
      {
        name = "iii-worker-manager";
        config = {
          host = "127.0.0.1";
          port = enginePort;
        };
      }
    ];
    sandbox = {
      adapter = "sandbox-podman";
      namespace = "podman-sandbox";
    };
  };

  preload = pkgs.writeShellScript "sandbox-podman-image-preload" ''
    set -euo pipefail
    umask 077
    reference="$(${sandboxPodmanImage}/preload | ${pkgs.coreutils}/bin/tail -n 1)"
    printf '%s\n' "$reference" >"$HOME/preloaded-image-reference"
  '';

  envFile = ''
    HOME=${home}
    XDG_CONFIG_HOME=${home}/.config
    XDG_DATA_HOME=${home}/.local/share
    XDG_RUNTIME_DIR=/run/user/${toString uid}
    CONTAINERS_CONF=${etc}/containers.conf
    CONTAINERS_STORAGE_CONF=${etc}/storage.conf
    PATH=/run/wrappers/bin:/run/current-system/sw/bin
  '';

  envScript = ''
    export HOME=${home}
    export XDG_CONFIG_HOME=${home}/.config
    export XDG_DATA_HOME=${home}/.local/share
    export XDG_RUNTIME_DIR=/run/user/${toString uid}
    export CONTAINERS_CONF=${etc}/containers.conf
    export CONTAINERS_STORAGE_CONF=${etc}/storage.conf
    unset CONTAINERS_CONF_OVERRIDE CONTAINERS_CONF_MODULES 2>/dev/null || true
    export PATH=/run/wrappers/bin:/run/current-system/sw/bin:${
      lib.makeBinPath [
        pkgs.podman
        pkgs.coreutils
        pkgs.bashInteractive
      ]
    }:$PATH
  '';
in
{
  system.stateVersion = "26.05";

  # Podman is installed for the dedicated account, but the rootful system
  # socket is not reachable from it: the account is not in the `podman` group
  # and no sudo is installed.
  virtualisation.podman.enable = true;
  virtualisation.podman.dockerCompat = false;
  virtualisation.podman.autoPrune.enable = false;

  users.mutableUsers = false;
  users.groups.${username}.gid = gid;
  users.users.${username} = {
    isSystemUser = true;
    inherit uid home;
    group = username;
    createHome = true;
    homeMode = "0700";
    shell = pkgs.bashInteractive;
    linger = true;
    subUidRanges = [
      {
        startUid = 200000;
        count = 65536;
      }
    ];
    subGidRanges = [
      {
        startGid = 200000;
        count = 65536;
      }
    ];
  };

  security.shadow.enable = true;
  security.sudo.enable = false;

  environment.systemPackages = [
    pkgs.bashInteractive
    pkgs.coreutils
    pkgs.iproute2
    iiiPackage
    pkgs.podman
    pkgs.python3
    sandboxPodman
  ];

  environment.etc."sandbox-podman/env".text = envFile;
  environment.etc."sandbox-podman/env.sh".text = envScript;
  environment.etc."sandbox-podman/containers.conf".text = ''
    [engine]
    cgroup_manager = "systemd"
    events_logger = "file"
    runtime = "runc"
  '';
  environment.etc."sandbox-podman/storage.conf".text = ''
    [storage]
    driver = "vfs"
    graphroot = "${home}/containers/storage"
    runroot = "/run/user/${toString uid}/containers"
  '';

  systemd.tmpfiles.rules = [
    "d ${home}/.config 0700 ${username} ${username} -"
    "d ${home}/.config/containers 0700 ${username} ${username} -"
    "d ${home}/.local 0700 ${username} ${username} -"
    "d ${home}/.local/share 0700 ${username} ${username} -"
    "d ${home}/containers 0700 ${username} ${username} -"
    "d ${home}/containers/storage 0700 ${username} ${username} -"
    "d ${home}/iii 0700 ${username} ${username} -"
    "f ${home}/.config/containers/mounts.conf 0600 ${username} ${username} -"
  ];

  # Preload the reference image inside the fixture's private store before the
  # engine starts. The user service gets the systemd user session's
  # XDG_RUNTIME_DIR and the explicit CONTAINERS_* paths from the env file.
  systemd.user.services.sandbox-podman-image = {
    description = "Preload the sandbox-podman reference image into the private store";
    wantedBy = [ "default.target" ];
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      EnvironmentFile = "${etc}/env";
      ExecStart = "${preload}";
      UMask = "0077";
    };
  };

  # The private engine is loopback-only and declares the sandbox binding with
  # no adapter process: before task 4.1 registers the worker, every public
  # sandbox call must answer the router's S301 instead of falling back.
  systemd.user.services.iii-podman-engine = {
    description = "Private iii sandbox engine (loopback-only)";
    wantedBy = [ "default.target" ];
    requires = [ "sandbox-podman-image.service" ];
    after = [ "sandbox-podman-image.service" ];
    serviceConfig = {
      Type = "simple";
      ExecStart = "${lib.getExe iiiPackage} --config ${engineConfig} --no-update-check";
      WorkingDirectory = home;
      Restart = "on-failure";
      RestartSec = 2;
      Environment = [ "III_TELEMETRY_ENABLED=false" ];
      EnvironmentFile = "${etc}/env";
      UMask = "0077";
    };
  };

  environment.variables.III_URL = engineUrl;

  # Keep the probe path discoverable by later scenarios without copying it.
  environment.etc."sandbox-podman/probe.py".source = probe;
}
