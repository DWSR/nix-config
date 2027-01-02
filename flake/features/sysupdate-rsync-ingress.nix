# Opt-in host contribution for the sysupdate rsync ingress (task 4.2).
#
# The module is a typed NixOS feature with `enable = false` by default. Host
# profiles select it explicitly (task 4.3) and pass `inputs` through
# `specialArgs` so the packaged receiver derives from
# `inputs.area-builders.packages.<system>.sysupdate-rsync-receiver`; a local
# package fallback keeps standalone evaluation possible.
#
# The feature binds an unprivileged rsyncd to loopback, isolates the write-only
# `images` upload module and read-only `accepted` receipts module behind a SOPS
# rsync credential, places all state on quota-limited staging, and exposes
# only its dedicated Tailscale Serve TCP port after the prerequisites are up.
#
# Host opt-in notes for task 4.3:
# - Set `servePrerequisiteServices = [ "builder-tailscale-auth.service" ]` on
#   Hephaestus: its node enrollment is owned by that unit rather than the generic
#   `tailscaled-autoconnect.service`, so the Serve listener must wait for it.
# - Keep `stagingRoot` under /var/lib. systemd assigns it a project quota;
#   ext4/XFS project-quota mount support is enabled for the backing filesystem.
#   The publisher checks quota remainder (bounded by filesystem free space),
#   falling back to filesystem capacity only on a dedicated mount.
# - Keep the SOPS rsync credential owned by the upload user at mode 0400 (the
#   rsyncd `strict modes` requirement), and keep the pinned release certificate
#   readable only by the publisher.
{
  config,
  lib,
  pkgs,
  inputs ? null,
  ...
}:
let
  cfg = config.sysupdateRsyncIngress;
  system = pkgs.stdenv.hostPlatform.system;

  # Use the Builders area export when it publishes this system (aarch64-linux
  # at the current area pin); other supported Linux hosts such as the
  # x86_64-linux Hephaestus package derive from the same area source.
  defaultPackage =
    if
      inputs != null
      && inputs ? area-builders
      && inputs.area-builders.packages ? ${system}
      && inputs.area-builders.packages.${system} ? sysupdate-rsync-receiver
    then
      inputs.area-builders.packages.${system}.sysupdate-rsync-receiver
    else
      pkgs.callPackage ../../flakes/builders/scripts/sysupdate-rsync-ingress/package.nix { };

  inboxDir = "${cfg.stagingRoot}/incoming";
  hookDir = "${cfg.stagingRoot}/.hooks";
  pendingDir = "${cfg.stagingRoot}/pending";
  readyDir = "${cfg.stagingRoot}/ready";
  acceptedDir = "${cfg.stagingRoot}/accepted";
  handoffSocket = "/run/sysupdate-rsync-ingress/publisher.sock";
  rsyncRuntimeDir = "/run/sysupdate-rsync-ingress-rsync";

  refuseOptions = lib.concatStringsSep " " [
    "delete"
    "delete-before"
    "delete-during"
    "delete-delay"
    "delete-after"
    "delete-excluded"
    "delete-missing-args"
    "inplace"
    "temp-dir"
    "partial-dir"
    "partial"
    "relative"
    "no-implied-dirs"
    "files-from"
    "remove-source-files"
    "remove-sent-files"
    "compare-dest"
    "copy-dest"
    "link-dest"
    "backup"
    "backup-dir"
    "suffix"
    "append"
    "append-verify"
    "prune-empty-dirs"
    "links"
    "copy-links"
    "copy-dirlinks"
    "keep-dirlinks"
    "safe-links"
    "munge-links"
    "devices"
    "specials"
    "recursive"
    "dirs"
    "archive"
    "mkpath"
    "d"
    "r"
    "l"
    "L"
    "D"
    "R"
    "b"
    "m"
    "k"
    "K"
    "a"
  ];

  configFile = pkgs.writeText "sysupdate-rsync-ingress-config.json" (
    builtins.toJSON {
      staging_root = cfg.stagingRoot;
      inbox_dir = inboxDir;
      pending_dir = pendingDir;
      ready_dir = readyDir;
      accepted_dir = acceptedDir;
      hook_dir = hookDir;
      expected_mount_point = cfg.stagingRoot;
      expected_device_id = 0;
      expected_filesystem = cfg.expectedFilesystem;
      minimum_capacity_bytes = cfg.minimumCapacityBytes;
      metadata_reserve_bytes = cfg.metadataReserveBytes;
      headroom_bytes = cfg.headroomBytes;
      expected_owner = [
        cfg.publisherUid
        cfg.sharedGid
      ];
      expected_target = cfg.target;
      pinned_release_cert = cfg.pinnedReleaseCertFile;
      handoff_socket = handoffSocket;
      inbox_gid = cfg.sharedGid;
      socket_gid = cfg.sharedGid;
      allowed_client_uids = [ cfg.uploadUid ];
      session_timeout_seconds = cfg.sessionTimeoutSeconds;
      running_version = cfg.runningVersion;
      systemd_analyze = cfg.systemdAnalyze;
    }
  );
in
{
  options.sysupdateRsyncIngress = {
    enable = lib.mkEnableOption "the protected sysupdate rsync ingress";

    target = lib.mkOption {
      type = lib.types.strMatching "[A-Za-z0-9._-]+";
      default = "hephaestus";
      description = "Release target id accepted by signed admission.";
    };

    servePort = lib.mkOption {
      type = lib.types.port;
      default = 873;
      description = "Dedicated Tailscale Serve TCP port forwarded to the loopback rsyncd.";
    };

    servePrerequisiteServices = lib.mkOption {
      type = lib.types.listOf (lib.types.strMatching "[A-Za-z0-9@._:-]+\\.service");
      default = [ ];
      description = ''
        Extra systemd service units that must be active before the Tailscale
        Serve listener is configured. Entries are appended to both Requires=
        and After= of sysupdate-rsync-ingress-serve.service. Hephaestus opt-in
        (task 4.3) sets [ "builder-tailscale-auth.service" ] because its
        tailnet enrollment is performed by that unit rather than
        tailscaled-autoconnect.service.
      '';
    };

    rsyncPort = lib.mkOption {
      type = lib.types.port;
      default = 18730;
      description = "High loopback TCP port bound by the unprivileged rsync daemon.";
    };

    stagingRoot = lib.mkOption {
      type = lib.types.str;
      default = "/var/lib/sysupdate-rsync-ingress";
      description = "Direct child directory of /var/lib used as the quota-limited staging root.";
    };

    volumeDevice = lib.mkOption {
      type = lib.types.nullOr lib.types.nonEmptyStr;
      default = null;
      description = "Optional dedicated ext4/XFS device mounted at stagingRoot (never auto-formatted). When null, stagingRoot uses a systemd-managed project quota on quotaMountPoint.";
    };

    expectedFilesystem = lib.mkOption {
      type = lib.types.enum [
        "ext4"
        "xfs"
      ];
      default = "ext4";
      description = "Filesystem type backing the project-quota staging directory.";
    };

    minimumCapacityBytes = lib.mkOption {
      type = lib.types.ints.positive;
      default = 8 * 1024 * 1024 * 1024;
      description = "Minimum effective staging capacity required, using project quota when available and filesystem capacity for dedicated-mount fallback.";
    };

    projectQuotaBytes = lib.mkOption {
      type = lib.types.ints.positive;
      default = 8 * 1024 * 1024 * 1024;
      description = "Hard project-quota limit systemd applies to stagingRoot.";
    };

    quotaMountPoint = lib.mkOption {
      type = lib.types.str;
      default = "/var";
      description = "Existing mount point backing stagingRoot when volumeDevice is null; the module adds prjquota to this mount's options. Use / when /var shares the root filesystem, or the separately declared staging mount.";
    };

    metadataReserveBytes = lib.mkOption {
      type = lib.types.ints.positive;
      default = 16 * 1024 * 1024;
      description = "Bytes reserved for envelope and hook metadata in the admission budget.";
    };

    headroomBytes = lib.mkOption {
      type = lib.types.ints.positive;
      default = 512 * 1024 * 1024;
      description = "Configured free-space headroom added to peak admission usage.";
    };

    sessionTimeoutSeconds = lib.mkOption {
      type = lib.types.ints.between 1 86400;
      default = 6 * 60 * 60;
      description = "Maximum admission session age before the publisher clears an abandoned inbox.";
    };

    publisherUser = lib.mkOption {
      type = lib.types.str;
      default = "sysupdate-publisher";
      description = "Unprivileged identity owning trusted staging and running the publisher.";
    };

    publisherUid = lib.mkOption {
      type = lib.types.ints.positive;
      default = 921;
      description = "Fixed UID for the publisher account.";
    };

    uploadUser = lib.mkOption {
      type = lib.types.str;
      default = "sysupdate-rsync";
      description = "Unprivileged identity running the loopback rsync daemon and hooks; also the rsync auth user.";
    };

    uploadUid = lib.mkOption {
      type = lib.types.ints.positive;
      default = 922;
      description = "Fixed UID for the rsync upload account.";
    };

    sharedGroup = lib.mkOption {
      type = lib.types.str;
      default = "sysupdate-rsync";
      description = "Shared group allowing the upload identity to write inbox/hooks and connect to the publisher socket.";
    };

    sharedGid = lib.mkOption {
      type = lib.types.ints.positive;
      default = 920;
      description = "Fixed GID for the shared ingress group.";
    };

    releasePinnedCert = lib.mkOption {
      type = lib.types.str;
      default = "sysupdate-rsync-release-pinned-cert";
      description = "SOPS secret key holding the operator-pinned release signer certificate(s).";
    };

    rsyncCredential = lib.mkOption {
      type = lib.types.str;
      default = "sysupdate-rsync-credential";
      description = "SOPS secret key holding the rsync daemon credential file.";
    };

    pinnedReleaseCertFile = lib.mkOption {
      type = lib.types.str;
      default = "/run/secrets/sysupdate-rsync-release-pinned-cert";
      description = "Runtime path of the SOPS-rendered pinned release signer certificate(s).";
    };

    rsyncCredentialFile = lib.mkOption {
      type = lib.types.str;
      default = "/run/secrets/sysupdate-rsync-credential";
      description = "Runtime path of the SOPS-rendered rsync credential file (auth user:password).";
    };

    systemdAnalyze = lib.mkOption {
      type = lib.types.str;
      default = "${config.systemd.package}/bin/systemd-analyze";
      description = "Pinned systemd-analyze program used for version ordering.";
    };

    runningVersion = lib.mkOption {
      type = lib.types.str;
      default = config.system.nixos.label;
      description = "Running image version used as the publication floor.";
    };

    package = lib.mkOption {
      type = lib.types.package;
      default = defaultPackage;
      defaultText = lib.literalExpression "inputs.area-builders.packages.${system}.sysupdate-rsync-receiver";
      description = "Packaged sysupdate-rsync-ingress receiver/publisher CLI.";
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = config.services.tailscale.enable;
        message = "sysupdateRsyncIngress requires services.tailscale.enable so the dedicated Serve port can be exposed over the tailnet.";
      }
      {
        assertion =
          lib.hasPrefix "/var/lib/" cfg.stagingRoot
          && !(lib.hasInfix "/" (lib.removePrefix "/var/lib/" cfg.stagingRoot))
          && !lib.hasInfix ".." cfg.stagingRoot;
        message = "sysupdateRsyncIngress.stagingRoot must be a direct child of /var/lib for systemd project-quota management.";
      }
      {
        assertion = cfg.publisherUid != cfg.uploadUid && cfg.publisherUser != cfg.uploadUser;
        message = "sysupdateRsyncIngress publisher and upload identities must be distinct.";
      }
      {
        assertion = cfg.servePort != cfg.rsyncPort;
        message = "sysupdateRsyncIngress.servePort and rsyncPort must be distinct ports.";
      }
      {
        assertion = lib.hasPrefix "/" cfg.pinnedReleaseCertFile;
        message = "sysupdateRsyncIngress.pinnedReleaseCertFile must be an absolute path.";
      }
      {
        assertion = lib.hasPrefix "/" cfg.rsyncCredentialFile;
        message = "sysupdateRsyncIngress.rsyncCredentialFile must be an absolute path.";
      }
      {
        assertion = lib.hasPrefix "/" cfg.systemdAnalyze;
        message = "sysupdateRsyncIngress.systemdAnalyze must be an absolute path.";
      }
      {
        assertion = cfg.minimumCapacityBytes > cfg.metadataReserveBytes + cfg.headroomBytes;
        message = "sysupdateRsyncIngress.minimumCapacityBytes must exceed metadataReserveBytes plus headroomBytes.";
      }
      {
        assertion = cfg.projectQuotaBytes >= cfg.minimumCapacityBytes;
        message = "sysupdateRsyncIngress.projectQuotaBytes must be at least minimumCapacityBytes.";
      }
      {
        assertion =
          cfg.volumeDevice != null
          || (
            lib.hasAttr cfg.quotaMountPoint config.fileSystems
            && (
              cfg.stagingRoot == cfg.quotaMountPoint
              || lib.hasPrefix (
                if cfg.quotaMountPoint == "/" then "/" else "${cfg.quotaMountPoint}/"
              ) cfg.stagingRoot
            )
          );
        message = "sysupdateRsyncIngress.quotaMountPoint must name the existing mount point backing stagingRoot when volumeDevice is null.";
      }
      {
        assertion = !(lib.elem "sysupdate-rsync-ingress-serve.service" cfg.servePrerequisiteServices);
        message = "sysupdateRsyncIngress.servePrerequisiteServices must not list sysupdate-rsync-ingress-serve.service itself.";
      }
    ];

    users.groups.${cfg.sharedGroup} = {
      gid = cfg.sharedGid;
    };
    users.users.${cfg.publisherUser} = {
      isSystemUser = true;
      uid = cfg.publisherUid;
      group = cfg.sharedGroup;
      description = "sysupdate rsync ingress publisher";
      home = "/var/empty";
      createHome = false;
    };
    users.users.${cfg.uploadUser} = {
      isSystemUser = true;
      uid = cfg.uploadUid;
      group = cfg.sharedGroup;
      description = "sysupdate rsync ingress upload daemon";
      home = "/var/empty";
      createHome = false;
    };

    fileSystems = lib.mkMerge [
      (lib.mkIf (cfg.volumeDevice != null) {
        ${cfg.stagingRoot} = {
          device = cfg.volumeDevice;
          fsType = cfg.expectedFilesystem;
          options = [
            "noatime"
            "nodev"
            "nosuid"
            "prjquota"
          ];
        };
      })
      (lib.mkIf (cfg.volumeDevice == null) {
        ${cfg.quotaMountPoint}.options = lib.mkAfter [ "prjquota" ];
      })
    ];

    sops.secrets.${cfg.releasePinnedCert} = {
      path = cfg.pinnedReleaseCertFile;
      owner = cfg.publisherUser;
      group = cfg.sharedGroup;
      # Public verification material stays readable only by the publisher.
      mode = "0400";
    };
    sops.secrets.${cfg.rsyncCredential} = {
      path = cfg.rsyncCredentialFile;
      owner = cfg.uploadUser;
      group = cfg.sharedGroup;
      # rsyncd requires strict modes; the credential must not be group-readable
      # and must stay unreadable by the publisher identity.
      mode = "0400";
    };

    systemd.services.sysupdate-rsync-ingress-dirs = {
      description = "Prepare protected sysupdate rsync ingress storage directories";
      wantedBy = [ "multi-user.target" ];
      after = [ "local-fs.target" ];
      before = [
        "sysupdate-rsync-ingress-publisher.service"
        "rsync.service"
        "sysupdate-rsync-ingress-serve.service"
      ];
      unitConfig.RequiresMountsFor = [ cfg.stagingRoot ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
      };
      script = ''
        set -eu
        staging_root=${lib.escapeShellArg cfg.stagingRoot}
        if [ -L "$staging_root" ] || { [ -e "$staging_root" ] && [ ! -d "$staging_root" ]; }; then
          echo "sysupdate-rsync-ingress: staging root $staging_root must be a directory" >&2
          exit 1
        fi
        ${pkgs.coreutils}/bin/install -d -m 0750 -o ${lib.escapeShellArg cfg.publisherUser} -g ${lib.escapeShellArg cfg.sharedGroup} "$staging_root"
        ${pkgs.coreutils}/bin/install -d -m 0770 -o ${lib.escapeShellArg cfg.publisherUser} -g ${lib.escapeShellArg cfg.sharedGroup} ${lib.escapeShellArg inboxDir} ${lib.escapeShellArg hookDir}
        ${pkgs.coreutils}/bin/install -d -m 0700 -o ${lib.escapeShellArg cfg.publisherUser} -g ${lib.escapeShellArg cfg.sharedGroup} ${lib.escapeShellArg pendingDir}
        ${pkgs.coreutils}/bin/install -d -m 0750 -o ${lib.escapeShellArg cfg.publisherUser} -g ${lib.escapeShellArg cfg.sharedGroup} ${lib.escapeShellArg readyDir} ${lib.escapeShellArg acceptedDir}
      '';
    };

    systemd.services.sysupdate-rsync-ingress-publisher = {
      description = "Verify, publish, and serve receipts for sysupdate rsync ingress releases";
      wantedBy = [ "multi-user.target" ];
      requires = [
        "sysupdate-rsync-ingress-dirs.service"
        "sops-install-secrets.service"
      ];
      after = [
        "local-fs.target"
        "sysupdate-rsync-ingress-dirs.service"
        "sops-install-secrets.service"
      ];
      unitConfig.RequiresMountsFor = [ cfg.stagingRoot ];
      serviceConfig = {
        Type = "simple";
        User = cfg.publisherUser;
        Group = cfg.sharedGroup;
        StateDirectory = lib.removePrefix "/var/lib/" cfg.stagingRoot;
        StateDirectoryMode = "0750";
        StateDirectoryQuota = "${toString cfg.projectQuotaBytes}B";
        ExecStart = "${cfg.package}/bin/sysupdate-rsync-ingress publisher --config ${configFile}";
        RuntimeDirectory = "sysupdate-rsync-ingress";
        RuntimeDirectoryMode = "0770";
        Restart = "on-failure";
        RestartSec = 5;
        NoNewPrivileges = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        PrivateDevices = true;
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectControlGroups = true;
        ProtectClock = true;
        ProtectHostname = true;
        RestrictNamespaces = true;
        RestrictAddressFamilies = [ "AF_UNIX" ];
        LockPersonality = true;
        MemoryDenyWriteExecute = true;
        CapabilityBoundingSet = "";
        AmbientCapabilities = [ ];
        UMask = "0077";
        ReadWritePaths = [
          cfg.stagingRoot
          "/run/sysupdate-rsync-ingress"
        ];
        InaccessiblePaths = [
          "-/boot"
          "-${cfg.rsyncCredentialFile}"
        ];
      };
    };

    services.rsyncd = {
      enable = true;
      port = cfg.rsyncPort;
      socketActivated = lib.mkForce false;
      settings = {
        globalSection = {
          address = "127.0.0.1";
          "use chroot" = "false";
          "max connections" = "1";
          "hosts allow" = "127.0.0.1";
          "strict modes" = "true";
          "pid file" = "${rsyncRuntimeDir}/rsyncd.pid";
          "lock file" = "${rsyncRuntimeDir}/rsyncd.lock";
        };
        sections = {
          images = {
            path = inboxDir;
            comment = "Write-only signed sysupdate release inbox";
            "read only" = "false";
            "write only" = "true";
            "auth users" = cfg.uploadUser;
            "secrets file" = cfg.rsyncCredentialFile;
            "max connections" = "1";
            "list" = "false";
            "incoming chmod" = "0660";
            "refuse options" = refuseOptions;
            "early exec" = "${cfg.package}/bin/sysupdate-rsync-ingress hook-early --config ${configFile}";
            "pre-xfer exec" = "${cfg.package}/bin/sysupdate-rsync-ingress hook-pre-xfer --config ${configFile}";
            "post-xfer exec" =
              "${cfg.package}/bin/sysupdate-rsync-ingress hook-post-xfer --config ${configFile}";
          };
          accepted = {
            path = acceptedDir;
            comment = "Read-only accepted release receipts";
            "read only" = "true";
            "write only" = "false";
            "auth users" = cfg.uploadUser;
            "secrets file" = cfg.rsyncCredentialFile;
            # The daemon counts connections in one shared lock file: a
            # module's limit is the number of lock slots it may claim. The
            # upload connection holds slot 0 while post-xfer exec runs the
            # publisher, so the immediate receipt fetch needs a second slot
            # or it is rejected with "max connections (1) reached".
            "max connections" = "2";
            "list" = "false";
            "refuse options" = refuseOptions;
          };
        };
      };
    };

    systemd.services.rsync = {
      # rsync's daemon shell_exec() falls back to /bin/sh for early,
      # pre-transfer, and post-transfer exec hooks. The immutable Hephaestus
      # image has no /bin/sh (activation cannot create /bin symlinks), so pin
      # an absolute store shell for the hooks.
      environment.RSYNC_SHELL = "${pkgs.runtimeShell}";
      after = [
        "sysupdate-rsync-ingress-dirs.service"
        "sysupdate-rsync-ingress-publisher.service"
        "sops-install-secrets.service"
      ];
      requires = [
        "sysupdate-rsync-ingress-dirs.service"
        "sysupdate-rsync-ingress-publisher.service"
        "sops-install-secrets.service"
      ];
      unitConfig.RequiresMountsFor = [ cfg.stagingRoot ];
      serviceConfig = {
        User = cfg.uploadUser;
        Group = cfg.sharedGroup;
        RuntimeDirectory = "sysupdate-rsync-ingress-rsync";
        RuntimeDirectoryMode = "0770";
        Restart = "on-failure";
        ProtectSystem = lib.mkForce "strict";
        ProtectHome = lib.mkForce true;
        PrivateTmp = lib.mkForce true;
        PrivateDevices = lib.mkForce true;
        NoNewPrivileges = lib.mkForce true;
        CapabilityBoundingSet = lib.mkForce "";
        AmbientCapabilities = lib.mkForce [ ];
        RestrictAddressFamilies = lib.mkForce [
          "AF_UNIX"
          "AF_INET"
          "AF_INET6"
        ];
        # Use the stable staging root as the writable anchor rather than the
        # recreated inbox directory: ReadWritePaths= bind-mounts a path at
        # service start, and the publisher removes and recreates `incoming`
        # across sessions, which would leave a stale mount and EBUSY or a
        # missing inbox. Write confinement comes from the POSIX modes:
        # staging root 0750, pending 0700, ready/accepted 0750 (no group
        # write), and incoming/.hooks 0770 (shared group write).
        ReadWritePaths = [
          cfg.stagingRoot
          rsyncRuntimeDir
        ];
        InaccessiblePaths = [
          "-/boot"
          "-${cfg.pinnedReleaseCertFile}"
          "-${pendingDir}"
          "-${readyDir}"
        ];
      };
    };

    systemd.services.sysupdate-rsync-ingress-serve = {
      description = "Expose sysupdate rsync ingress on its dedicated Tailscale Serve port";
      wantedBy = [ "multi-user.target" ];
      requires = [
        "tailscaled.service"
        "sysupdate-rsync-ingress-publisher.service"
        "rsync.service"
      ]
      ++ lib.optional (config.systemd.services ? tailscaled-autoconnect) "tailscaled-autoconnect.service"
      ++ cfg.servePrerequisiteServices;
      after = [
        "tailscaled.service"
        "tailscaled-autoconnect.service"
        "sysupdate-rsync-ingress-publisher.service"
        "rsync.service"
        "sops-install-secrets.service"
      ]
      ++ cfg.servePrerequisiteServices;
      unitConfig.RequiresMountsFor = [ cfg.stagingRoot ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        Restart = "on-failure";
        RestartSec = 5;
        ExecStart = "${lib.getExe config.services.tailscale.package} serve --bg --yes --tcp=${toString cfg.servePort} tcp://localhost:${toString cfg.rsyncPort}";
        ExecStop = "${lib.getExe config.services.tailscale.package} serve --tcp=${toString cfg.servePort} off";
      };
    };
  };
}
