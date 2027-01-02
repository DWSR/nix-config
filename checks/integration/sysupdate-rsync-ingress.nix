# Root host-wiring eval check for the sysupdate-rsync-ingress feature
# (spec sysupdate-rsync-ingress, task 4.3; requirements 1.3, 6.1, 6.2, 6.3,
# 6.5).
#
# The subject is the real `nixosConfigurations.hephaestus` configuration in
# four states: forced stock/unselected, selected with the opt-in fixture under
# `tests/sysupdate-rsync/`, quota-selected with the default `/var`
# project-quota layout, and disabled after selection.
# Every assertion runs at evaluation time against the evaluated host config.
# The derivation only writes a context-free summary report, so no Linux
# package, mount, secret, timer, VM, or boot slot is built or touched.
{
  pkgs,
  nixosConfigurations,
}:
let
  inherit (pkgs) lib;
  inherit (builtins)
    attrNames
    concatStringsSep
    filter
    hasAttr
    isAttrs
    isList
    isString
    map
    unsafeDiscardStringContext
    ;

  stagingRoot = "/var/lib/sysupdate-rsync-ingress";
  readyDir = "${stagingRoot}/ready";
  stockSourcePath = "/var/lib/sysupdate";
  fixtureDevice = "/dev/disk/by-label/sysupdate-ingress";
  tailscaleAuthService = "builder-tailscale-auth.service";
  transferNames = [
    "10-root-verity"
    "20-root"
    "30-uki"
  ];
  ingressServices = [
    "sysupdate-rsync-ingress-dirs"
    "sysupdate-rsync-ingress-publisher"
    "sysupdate-rsync-ingress-serve"
  ];
  ingressUsers = [
    "sysupdate-publisher"
    "sysupdate-rsync"
  ];
  ingressGroups = [ "sysupdate-rsync" ];
  ingressSecrets = [
    "sysupdate-rsync-release-pinned-cert"
    "sysupdate-rsync-credential"
  ];

  host = nixosConfigurations.hephaestus;
  stockHost = host.extendModules {
    modules = [ ../../tests/sysupdate-rsync/disabled.nix ];
  };
  selectedHost = host.extendModules {
    modules = [ ../../tests/sysupdate-rsync/selected.nix ];
  };
  disabledHost = selectedHost.extendModules {
    modules = [ ../../tests/sysupdate-rsync/disabled.nix ];
  };
  quotaHost = host.extendModules {
    modules = [
      {
        sysupdateRsyncIngress.enable = true;
      }
    ];
  };
  stock = stockHost.config;
  selected = selectedHost.config;
  disabled = disabledHost.config;
  quota = quotaHost.config;

  # Projection helper used for report values and for baseline comparisons
  # that must not pull Linux store paths into the Darwin check closure.
  scrub =
    value:
    if isString value then
      unsafeDiscardStringContext value
    else if isList value then
      map scrub value
    else if isAttrs value then
      builtins.mapAttrs (_: scrub) value
    else
      value;

  sourcePaths =
    config: map (name: config.systemd.sysupdate.transfers.${name}.Source.Path) transferNames;

  transferNamesOf = config: lib.sort (a: b: a < b) (attrNames config.systemd.sysupdate.transfers);

  transfersShape =
    config:
    lib.mapAttrs (
      _: transfer:
      scrub {
        Transfer = transfer.Transfer or { };
        Source = removeAttrs (transfer.Source or { }) [ "Path" ];
        Target = transfer.Target or { };
      }
    ) config.systemd.sysupdate.transfers;

  sshProjection =
    config:
    scrub {
      enable = config.services.openssh.enable;
      ports = config.services.openssh.ports;
      settings = config.services.openssh.settings;
      hostKeys = map (
        key: if isAttrs key then { inherit (key) type; } else key
      ) config.services.openssh.hostKeys;
    };

  firewallProjection =
    config:
    scrub {
      enable = config.networking.firewall.enable;
      allowedTCPPorts = config.networking.firewall.allowedTCPPorts;
      allowedUDPPorts = config.networking.firewall.allowedUDPPorts;
      allowedTCPPortRanges = config.networking.firewall.allowedTCPPortRanges;
      allowedUDPPortRanges = config.networking.firewall.allowedUDPPortRanges;
      trustedInterfaces = config.networking.firewall.trustedInterfaces;
      interfaces = config.networking.firewall.interfaces;
    };

  schedulingProjection =
    config:
    scrub {
      sysupdateEnable = config.systemd.sysupdate.enable;
      sysupdateTimerConfig = config.systemd.sysupdate.timerConfig;
      rebootEnable = config.systemd.sysupdate.reboot.enable;
      updateTimer = {
        enable = config.systemd.timers."systemd-sysupdate-update".enable;
        timerConfig = config.systemd.timers."systemd-sysupdate-update".timerConfig;
        wantedBy = config.systemd.timers."systemd-sysupdate-update".wantedBy;
      };
      rebootTimer =
        if hasAttr "systemd-sysupdate-reboot" config.systemd.timers then
          {
            enable = config.systemd.timers."systemd-sysupdate-reboot".enable;
            timerConfig = config.systemd.timers."systemd-sysupdate-reboot".timerConfig;
            wantedBy = config.systemd.timers."systemd-sysupdate-reboot".wantedBy;
          }
        else
          null;
      upstreamUnits = config.systemd.additionalUpstreamSystemUnits;
    };

  updateServiceProjection =
    config:
    scrub {
      enable = config.systemd.services.systemd-sysupdate-update.enable;
      path = map toString config.systemd.services.systemd-sysupdate-update.path;
      serviceConfig = config.systemd.services.systemd-sysupdate-update.serviceConfig;
      after = config.systemd.services.systemd-sysupdate-update.after;
      requires = config.systemd.services.systemd-sysupdate-update.requires;
      wantedBy = config.systemd.services.systemd-sysupdate-update.wantedBy;
    };

  repartProjection = config: scrub config.systemd.repart.partitions;
  tmpfilesProjection = config: scrub config.systemd.tmpfiles.rules;

  featureServicesPresent =
    config: lib.all (name: hasAttr name config.systemd.services) ingressServices;
  featureServicesAbsent =
    config: lib.all (name: !(hasAttr name config.systemd.services)) ingressServices;
  featureUsersPresent = config: lib.all (name: hasAttr name config.users.users) ingressUsers;
  featureUsersAbsent = config: lib.all (name: !(hasAttr name config.users.users)) ingressUsers;
  featureGroupsPresent = config: lib.all (name: hasAttr name config.users.groups) ingressGroups;
  featureGroupsAbsent = config: lib.all (name: !(hasAttr name config.users.groups)) ingressGroups;
  featureSecretsPresent = config: lib.all (name: hasAttr name config.sops.secrets) ingressSecrets;
  featureSecretsAbsent = config: lib.all (name: !(hasAttr name config.sops.secrets)) ingressSecrets;
  featureMountPresent = config: hasAttr stagingRoot config.fileSystems;
  featureMountAbsent = config: !(hasAttr stagingRoot config.fileSystems);

  stockSourceRule = "d /var/lib/sysupdate 0755 root root -";
  noStagingDeletionRule =
    config: !(lib.any (rule: lib.hasInfix stagingRoot rule) config.systemd.tmpfiles.rules);

  # Exact baseline transfer shape for the stock host. Any change here means
  # the ingress feature altered patterns, targets, or ProtectVersion instead
  # of only overriding Source.Path when selected.
  stockTransferShape = {
    "10-root-verity" = {
      Transfer = {
        ProtectVersion = "%A";
      };
      Source = {
        MatchPattern = "nixos_@v_@u.verity nixos_@v_@u.verity.zst";
        Type = "regular-file";
      };
      Target = {
        InstancesMax = 2;
        MatchPartitionType = "2C7357ED-EBD2-46D9-AEC1-23D437EC2BF5";
        MatchPattern = "v_@v nixos_@v_verity @v";
        Path = "auto";
        Type = "partition";
      };
    };
    "20-root" = {
      Transfer = {
        ProtectVersion = "%A";
      };
      Source = {
        MatchPattern = "nixos_@v_@u.root nixos_@v_@u.root.zst";
        Type = "regular-file";
      };
      Target = {
        InstancesMax = 2;
        MatchPartitionType = "root-x86-64";
        MatchPattern = "n_@v nixos_@v @v";
        Path = "auto";
        Type = "partition";
      };
    };
    "30-uki" = {
      Transfer = {
        ProtectVersion = "%A";
      };
      Source = {
        MatchPattern = "nixos_@v.efi nixos_@v.efi.zst";
        Type = "regular-file";
      };
      Target = {
        InstancesMax = 2;
        MatchPattern = "nixos_@v+@l-@d.efi nixos_@v+@l.efi nixos_@v.efi";
        Mode = "0444";
        Path = "/EFI/Linux";
        PathRelativeTo = "boot";
        TriesDone = 0;
        TriesLeft = 3;
        Type = "regular-file";
      };
    };
  };

  updateUnitRequiresMount =
    config:
    lib.elem stagingRoot (
      config.systemd.services.systemd-sysupdate-update.unitConfig.RequiresMountsFor or [ ]
    );
  sysupdatedUnitRequiresMount =
    config:
    lib.elem stagingRoot (
      config.systemd.services.systemd-sysupdated.unitConfig.RequiresMountsFor or [ ]
    );
  updateUnitRequiresMountStock = updateUnitRequiresMount stock;
  sysupdatedUnitRequiresMountStock = sysupdatedUnitRequiresMount stock;

  rsyncd = selected.services.rsyncd;
  rsyncdSettings = rsyncd.settings;
  rsyncdGlobal = rsyncdSettings.globalSection;
  imagesSection = rsyncdSettings.sections.images;
  acceptedSection = rsyncdSettings.sections.accepted;
  refuseOptions = lib.splitString " " imagesSection."refuse options";

  dirsUnit = selected.systemd.services.sysupdate-rsync-ingress-dirs;
  publisherUnit = selected.systemd.services.sysupdate-rsync-ingress-publisher;
  quotaPublisherUnit = quota.systemd.services.sysupdate-rsync-ingress-publisher;
  rsyncUnit = selected.systemd.services.rsync;
  serveUnit = selected.systemd.services.sysupdate-rsync-ingress-serve;

  selectedMount = selected.fileSystems.${stagingRoot};
  publisherUser = selected.users.users.sysupdate-publisher;
  uploadUser = selected.users.users.sysupdate-rsync;
  sharedGroup = selected.users.groups.sysupdate-rsync;
  pinnedCertSecret = selected.sops.secrets.sysupdate-rsync-release-pinned-cert;
  credentialSecret = selected.sops.secrets.sysupdate-rsync-credential;

  checks = [
    {
      name = "stock-unselected";
      ok =
        stock.sysupdateRsyncIngress.enable == false
        && stock.sysupdateRsyncIngress.target == "hephaestus"
        && stock.sysupdateRsyncIngress.servePrerequisiteServices == [ tailscaleAuthService ]
        && stock.sysupdateRsyncIngress.volumeDevice == null
        &&
          sourcePaths stock == [
            stockSourcePath
            stockSourcePath
            stockSourcePath
          ]
        && featureServicesAbsent stock
        && featureUsersAbsent stock
        && featureGroupsAbsent stock
        && featureSecretsAbsent stock
        && featureMountAbsent stock
        && !(hasAttr "rsync" stock.systemd.services)
        && stock.services.rsyncd.enable == false
        && !(updateUnitRequiresMount stock)
        && !(sysupdatedUnitRequiresMount stock)
        && lib.elem stockSourceRule stock.systemd.tmpfiles.rules
        && transfersShape stock == stockTransferShape
        && stock.systemd.sysupdate.enable == true
        && stock.systemd.sysupdate.timerConfig == { }
        && stock.systemd.sysupdate.reboot.enable == false
        && stock.systemd.timers."systemd-sysupdate-update".enable == true
        && stock.systemd.timers."systemd-sysupdate-update".timerConfig == { }
        && stock.systemd.timers."systemd-sysupdate-update".wantedBy == [ "timers.target" ]
        && stock.systemd.services.systemd-sysupdate-update.enable == true
        && stock.services.openssh.enable
        && lib.elem "builder" (stock.services.openssh.settings.AllowGroups or [ ])
        && lib.elem "wheel" (stock.services.openssh.settings.AllowGroups or [ ])
        && stock.services.openssh.settings.PasswordAuthentication == false
        && stock.services.openssh.settings.KbdInteractiveAuthentication == false
        && stock.services.openssh.settings.PermitRootLogin == "no"
        && stock.services.openssh.settings.DenyUsers == null
        && stock.networking.firewall.enable == true
        && stock.networking.firewall.allowedTCPPorts == [ ]
        && stock.networking.firewall.interfaces.tailscale0.allowedTCPPorts == [ 22 ]
        && !(lib.elem 873 stock.networking.firewall.allowedTCPPorts)
        && !(lib.elem 18730 stock.networking.firewall.allowedTCPPorts)
        && lib.elem "prjquota" (stock.fileSystems."/var".options or [ ]);
      message = "stock host must stay unselected with the stock /var/lib/sysupdate source, baseline transfers/timer/SSH/firewall, and no ingress listener, units, users, secrets, or mount";
    }
    {
      name = "selected-source-paths";
      ok =
        selected.sysupdateRsyncIngress.enable == true
        &&
          sourcePaths selected == [
            readyDir
            readyDir
            readyDir
          ]
        && transferNamesOf selected == transferNamesOf stock
        && updateUnitRequiresMount selected
        && sysupdatedUnitRequiresMount selected
        && !updateUnitRequiresMountStock
        && !sysupdatedUnitRequiresMountStock;
      message = "selected host must point all three sysupdate transfers at ${readyDir} with the staging mount guarded on the sysupdate units";
    }
    {
      name = "selected-only-source-change";
      ok =
        transfersShape selected == transfersShape stock
        && transferNamesOf selected == transferNamesOf stock
        && updateServiceProjection selected == updateServiceProjection stock
        && schedulingProjection selected == schedulingProjection stock
        && sshProjection selected == sshProjection stock
        && firewallProjection selected == firewallProjection stock
        && repartProjection selected == repartProjection stock
        && lib.elem stockSourceRule selected.systemd.tmpfiles.rules;
      message = "selected host must preserve transfer patterns/targets/ProtectVersion, update scheduling, SSH, firewall, and repart slots";
    }
    {
      name = "selected-mount";
      ok =
        selected.sysupdateRsyncIngress.volumeDevice == fixtureDevice
        && featureMountPresent selected
        && selectedMount.device == fixtureDevice
        && selectedMount.fsType == "ext4"
        &&
          (selectedMount.options or [ ]) == [
            "noatime"
            "nodev"
            "nosuid"
            "prjquota"
          ]
        && !(selectedMount.autoFormat or false);
      message = "selected host must carry the dedicated ext4 staging mount declared from volumeDevice with project quotas and without auto-format";
    }
    {
      name = "quota-staging-wiring";
      ok =
        quota.sysupdateRsyncIngress.enable == true
        && quota.sysupdateRsyncIngress.volumeDevice == null
        && lib.elem "prjquota" (quota.fileSystems."/var".options or [ ])
        && quotaPublisherUnit.serviceConfig.StateDirectory == "sysupdate-rsync-ingress"
        && quotaPublisherUnit.serviceConfig.StateDirectoryMode == "0750"
        && quotaPublisherUnit.serviceConfig.StateDirectoryQuota == "${toString (16 * 1024 * 1024 * 1024)}B";
      message = "quota-selected host must enable project quotas on /var and manage the staging StateDirectory quota through systemd";
    }
    {
      name = "selected-identities-and-secrets";
      ok =
        featureServicesPresent selected
        && hasAttr "rsync" selected.systemd.services
        && selected.services.rsyncd.enable == true
        && featureUsersPresent selected
        && featureGroupsPresent selected
        && featureSecretsPresent selected
        && publisherUser.uid == 921
        && publisherUser.isSystemUser
        && publisherUser.group == "sysupdate-rsync"
        && uploadUser.uid == 922
        && uploadUser.isSystemUser
        && uploadUser.group == "sysupdate-rsync"
        && sharedGroup.gid == 920
        && pinnedCertSecret.path == "/run/secrets/sysupdate-rsync-release-pinned-cert"
        && pinnedCertSecret.owner == "sysupdate-publisher"
        && pinnedCertSecret.group == "sysupdate-rsync"
        && pinnedCertSecret.mode == "0400"
        && credentialSecret.path == "/run/secrets/sysupdate-rsync-credential"
        && credentialSecret.owner == "sysupdate-rsync"
        && credentialSecret.group == "sysupdate-rsync"
        && credentialSecret.mode == "0400";
      message = "selected host must provision the ingress units, fixed users/groups, and 0400 SOPS secrets";
    }
    {
      name = "selected-rsyncd";
      ok =
        rsyncd.port == 18730
        && rsyncd.socketActivated == false
        && rsyncdGlobal.address == "127.0.0.1"
        && rsyncdGlobal."max connections" == "1"
        && rsyncdGlobal."hosts allow" == "127.0.0.1"
        && rsyncdGlobal."use chroot" == "false"
        && rsyncdGlobal."strict modes" == "true"
        && imagesSection.path == "${stagingRoot}/incoming"
        && imagesSection."read only" == "false"
        && imagesSection."write only" == "true"
        && imagesSection."auth users" == "sysupdate-rsync"
        && imagesSection."secrets file" == "/run/secrets/sysupdate-rsync-credential"
        && acceptedSection.path == "${stagingRoot}/accepted"
        && acceptedSection."read only" == "true"
        && acceptedSection."write only" == "false"
        && acceptedSection."auth users" == "sysupdate-rsync"
        && acceptedSection."secrets file" == "/run/secrets/sysupdate-rsync-credential"
        && imagesSection."max connections" == "1"
        && acceptedSection."max connections" == "2"
        && lib.all (option: lib.elem option refuseOptions) [
          "delete"
          "inplace"
          "recursive"
          "archive"
          "links"
          "devices"
          "specials"
        ]
        && lib.hasInfix " hook-early --config " imagesSection."early exec"
        && lib.hasInfix " hook-pre-xfer --config " imagesSection."pre-xfer exec"
        && lib.hasInfix " hook-post-xfer --config " imagesSection."post-xfer exec"
        && rsyncUnit.serviceConfig.User == "sysupdate-rsync"
        && rsyncUnit.serviceConfig.Group == "sysupdate-rsync"
        && rsyncUnit.environment.RSYNC_SHELL == host.pkgs.runtimeShell
        && lib.elem stagingRoot (rsyncUnit.unitConfig.RequiresMountsFor or [ ]);
      message = "selected host must bind loopback rsyncd with auth, write-only images, read-only accepted, refused options, and hooks";
    }
    {
      name = "selected-staging-services";
      ok =
        lib.elem stagingRoot (dirsUnit.unitConfig.RequiresMountsFor or [ ])
        && lib.hasInfix stagingRoot dirsUnit.script
        && publisherUnit.serviceConfig.User == "sysupdate-publisher"
        && publisherUnit.serviceConfig.Group == "sysupdate-rsync"
        && publisherUnit.serviceConfig.StateDirectory == "sysupdate-rsync-ingress"
        && publisherUnit.serviceConfig.StateDirectoryMode == "0750"
        && publisherUnit.serviceConfig.StateDirectoryQuota == "${toString (16 * 1024 * 1024 * 1024)}B"
        && lib.elem stagingRoot (publisherUnit.unitConfig.RequiresMountsFor or [ ])
        && lib.elem stagingRoot (publisherUnit.serviceConfig.ReadWritePaths or [ ])
        && lib.hasInfix " publisher --config " publisherUnit.serviceConfig.ExecStart;
      message = "selected host must wire the dirs and publisher services around the staging mount";
    }
    {
      name = "selected-serve";
      ok =
        selected.sysupdateRsyncIngress.servePrerequisiteServices == [ tailscaleAuthService ]
        && selected.sysupdateRsyncIngress.servePort == 873
        && selected.sysupdateRsyncIngress.rsyncPort == 18730
        && serveUnit.serviceConfig.Type == "oneshot"
        && serveUnit.serviceConfig.RemainAfterExit == true
        && lib.hasSuffix "/bin/tailscale serve --bg --yes --tcp=873 tcp://localhost:18730" serveUnit.serviceConfig.ExecStart
        && lib.hasSuffix "/bin/tailscale serve --tcp=873 off" serveUnit.serviceConfig.ExecStop
        && lib.elem tailscaleAuthService serveUnit.requires
        && lib.elem tailscaleAuthService serveUnit.after
        && lib.elem "sysupdate-rsync-ingress-publisher.service" serveUnit.requires
        && lib.elem "rsync.service" serveUnit.requires;
      message = "selected host must expose only the dedicated Serve port after builder-tailscale-auth.service";
    }
    {
      name = "selected-no-lan-listener";
      ok = firewallProjection selected == firewallProjection stock;
      message = "selected host must not open any LAN or public firewall port for ingress";
    }
    {
      name = "disabled-removes-wiring";
      ok =
        disabled.sysupdateRsyncIngress.enable == false
        &&
          sourcePaths disabled == [
            stockSourcePath
            stockSourcePath
            stockSourcePath
          ]
        && featureServicesAbsent disabled
        && featureUsersAbsent disabled
        && featureGroupsAbsent disabled
        && featureSecretsAbsent disabled
        && featureMountAbsent disabled
        && !(hasAttr "rsync" disabled.systemd.services)
        && disabled.services.rsyncd.enable == false
        && !(updateUnitRequiresMount disabled)
        && !(sysupdatedUnitRequiresMount disabled)
        && lib.attrNames disabled.fileSystems == lib.attrNames stock.fileSystems
        && lib.elem "prjquota" (disabled.fileSystems."/var".options or [ ])
        && noStagingDeletionRule disabled
        && noStagingDeletionRule selected
        && lib.elem stockSourceRule disabled.systemd.tmpfiles.rules;
      message = "disabling after selection must remove the listener, mount, and source override without any deletion rule targeting staging data";
    }
    {
      name = "disabled-restores-baseline";
      ok =
        transfersShape disabled == transfersShape stock
        && updateServiceProjection disabled == updateServiceProjection stock
        && schedulingProjection disabled == schedulingProjection stock
        && sshProjection disabled == sshProjection stock
        && firewallProjection disabled == firewallProjection stock
        && repartProjection disabled == repartProjection stock
        && tmpfilesProjection disabled == tmpfilesProjection stock
        && (disabled.systemd.services.systemd-sysupdate-update.unitConfig == { })
        && (disabled.systemd.services.systemd-sysupdated.unitConfig == { });
      message = "disabling after selection must restore the stock source, targets, scheduling, SSH, firewall, repart, and tmpfiles baseline";
    }
  ];

  failed = filter (check: !check.ok) checks;
  failedNames = concatStringsSep ", " (map (check: check.name) failed);

  report = scrub {
    checks = map (check: {
      inherit (check) name ok;
    }) checks;
    stock = {
      enable = stock.sysupdateRsyncIngress.enable;
      sources = sourcePaths stock;
    };
    selected = {
      enable = selected.sysupdateRsyncIngress.enable;
      sources = sourcePaths selected;
      servePrerequisites = selected.sysupdateRsyncIngress.servePrerequisiteServices;
      mountDevice = selectedMount.device;
      mountFsType = selectedMount.fsType;
      rsyncAddress = rsyncdGlobal.address;
      serveExecStart = serveUnit.serviceConfig.ExecStart;
      serveExecStop = serveUnit.serviceConfig.ExecStop;
      updateRequiresMountsFor =
        selected.systemd.services.systemd-sysupdate-update.unitConfig.RequiresMountsFor or [ ];
      sysupdatedRequiresMountsFor =
        selected.systemd.services.systemd-sysupdated.unitConfig.RequiresMountsFor or [ ];
    };
    disabled = {
      enable = disabled.sysupdateRsyncIngress.enable;
      sources = sourcePaths disabled;
      hasFeatureServices = featureServicesPresent disabled;
      hasFeatureMount = featureMountPresent disabled;
    };
  };
in
assert lib.assertMsg (failed == [ ])
  "sysupdate-rsync-ingress-host-wiring: ${toString (builtins.length failed)} check(s) failed: ${failedNames}";
pkgs.runCommand "sysupdate-rsync-ingress-host-wiring"
  {
    report = pkgs.writeText "sysupdate-rsync-ingress-host-wiring.json" (builtins.toJSON report);
  }
  ''
    cp "$report" "$out"
  ''
