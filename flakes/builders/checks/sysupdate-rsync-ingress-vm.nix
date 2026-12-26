# Local VM validation of the production sysupdate-rsync-ingress receiver
# boundary (spec sysupdate-rsync-ingress, task 5.1; requirements 1.2, 2.1,
# 2.2, 3.1, 3.2, 4.1, 4.2, 5.1, 5.2, 6.3, 6.4).
#
# The node runs the packaged receiver CLI, the production-style loopback
# rsyncd configuration and hooks, the publisher service, and the real
# systemd-sysupdate 262.2 binary over a small disposable ext4 loop mount.
# It proves one valid signed submission is listed and receipted while bad
# credentials, an untrusted signer, declared oversize, changed payload with
# rsync exit zero, and a real ENOSPC from a larger-than-declared payload never
# create a candidate. No boot slots or real targets are touched and no
# sysupdate timer or reboot is scheduled.
#
# `disableKvm` exists only so the same test can run under emulation in a
# KVM-less disposable Linux VM (for example a Lima guest); CI keeps the default
# `disableKvm = false`, which preserves the KVM feature requirement.
{
  pkgs,
  disableKvm ? false,
}:
let
  receiver = pkgs.callPackage ../scripts/sysupdate-rsync-ingress/package.nix { };

  stagingRoot = "/var/lib/sysupdate-rsync-ingress";
  inboxDir = "${stagingRoot}/incoming";
  hookDir = "${stagingRoot}/.hooks";
  pendingDir = "${stagingRoot}/pending";
  readyDir = "${stagingRoot}/ready";
  acceptedDir = "${stagingRoot}/accepted";
  handoffSocket = "/run/sysupdate-rsync-ingress/publisher.sock";
  rsyncRuntimeDir = "/run/sysupdate-rsync-ingress-rsync";
  pinnedReleaseCertFile = "/run/secrets/sysupdate-rsync-release-pinned-cert";
  rsyncCredentialFile = "/run/secrets/sysupdate-rsync-credential";
  targetDir = "/var/lib/sysupdate-test/target";
  systemdAnalyze = "${pkgs.systemd}/bin/systemd-analyze";

  refuseOptions = pkgs.lib.concatStringsSep " " [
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

  configFile = pkgs.writeText "sysupdate-rsync-ingress-vm-config.json" (
    builtins.toJSON {
      staging_root = stagingRoot;
      inbox_dir = inboxDir;
      pending_dir = pendingDir;
      ready_dir = readyDir;
      accepted_dir = acceptedDir;
      hook_dir = hookDir;
      expected_mount_point = stagingRoot;
      expected_device_id = 0;
      expected_filesystem = "ext4";
      minimum_capacity_bytes = 32 * 1024 * 1024;
      metadata_reserve_bytes = 512 * 1024;
      headroom_bytes = 2 * 1024 * 1024;
      expected_owner = [
        921
        920
      ];
      expected_target = "hephaestus";
      pinned_release_cert = pinnedReleaseCertFile;
      handoff_socket = handoffSocket;
      inbox_gid = 920;
      socket_gid = 920;
      allowed_client_uids = [ 922 ];
      session_timeout_seconds = 300;
      running_version = "1.0.0";
      systemd_analyze = systemdAnalyze;
    }
  );
in
pkgs.testers.runNixOSTest {
  name = "sysupdate-rsync-ingress-vm";
  requiredFeatures.kvm = !disableKvm;

  nodes.machine =
    {
      lib,
      pkgs,
      ...
    }:
    {
      virtualisation.memorySize = 2048;

      environment.systemPackages = [
        pkgs.coreutils
        pkgs.e2fsprogs
        pkgs.netcat
        pkgs.openssl
        pkgs.rsync
        pkgs.systemd
        pkgs.util-linux
      ];

      users = {
        groups.sysupdate-rsync.gid = 920;
        users.sysupdate-publisher = {
          isSystemUser = true;
          uid = 921;
          group = "sysupdate-rsync";
          description = "sysupdate rsync ingress publisher";
          home = "/var/empty";
          createHome = false;
        };
        users.sysupdate-rsync = {
          isSystemUser = true;
          uid = 922;
          group = "sysupdate-rsync";
          description = "sysupdate rsync ingress upload daemon";
          home = "/var/empty";
          createHome = false;
        };
      };

      # Use the production NixOS transfer option so /etc/sysupdate.d is
      # generated for the real systemd-sysupdate CLI with the Hephaestus source
      # patterns pointed at the verified ready directory. Targets are disposable
      # regular files and the automatic update/reload timers stay disabled.
      systemd = {
        sysupdate = {
          enable = true;
          reboot.enable = false;
          transfers = {
            "10-root-verity" = {
              Transfer.ProtectVersion = "1.0.0";
              Source = {
                Type = "regular-file";
                Path = readyDir;
                MatchPattern = "nixos_@v_@u.verity nixos_@v_@u.verity.zst";
              };
              Target = {
                Type = "regular-file";
                Path = targetDir;
                MatchPattern = "nixos_@v_@u.verity.zst";
              };
            };
            "20-root" = {
              Transfer.ProtectVersion = "1.0.0";
              Source = {
                Type = "regular-file";
                Path = readyDir;
                MatchPattern = "nixos_@v_@u.root nixos_@v_@u.root.zst";
              };
              Target = {
                Type = "regular-file";
                Path = targetDir;
                MatchPattern = "nixos_@v_@u.root.zst";
              };
            };
            "30-uki" = {
              Transfer.ProtectVersion = "1.0.0";
              Source = {
                Type = "regular-file";
                Path = readyDir;
                MatchPattern = "nixos_@v.efi nixos_@v.efi.zst";
              };
              Target = {
                Type = "regular-file";
                Path = targetDir;
                MatchPattern = "nixos_@v.efi.zst";
              };
            };
          };
        };

        timers.systemd-sysupdate-update = {
          wantedBy = lib.mkForce [ ];
          enable = lib.mkForce false;
        };

        services = {
          systemd-sysupdate-update.enable = lib.mkForce false;

          sysupdate-rsync-ingress-publisher = {
            description = "Verify, publish, and serve receipts for sysupdate rsync ingress releases";
            wantedBy = lib.mkForce [ ];
            serviceConfig = {
              Type = "simple";
              User = "sysupdate-publisher";
              Group = "sysupdate-rsync";
              ExecStart = "${receiver}/bin/sysupdate-rsync-ingress publisher --config ${configFile}";
              RuntimeDirectory = "sysupdate-rsync-ingress";
              RuntimeDirectoryMode = "0770";
              Restart = "on-failure";
              RestartSec = 1;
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
                stagingRoot
                "/run/sysupdate-rsync-ingress"
              ];
              InaccessiblePaths = [
                "-/boot"
                "-${rsyncCredentialFile}"
              ];
            };
          };

          rsync = {
            wantedBy = lib.mkForce [ ];
            serviceConfig = {
              User = "sysupdate-rsync";
              Group = "sysupdate-rsync";
              RuntimeDirectory = "sysupdate-rsync-ingress-rsync";
              RuntimeDirectoryMode = "0770";
              Restart = "on-failure";
              RestartSec = 1;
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
              ReadWritePaths = [
                stagingRoot
                rsyncRuntimeDir
              ];
              InaccessiblePaths = [
                "-/boot"
                "-${pinnedReleaseCertFile}"
                "-${pendingDir}"
                "-${readyDir}"
              ];
            };
          };
        };
      };

      services.rsyncd = {
        enable = true;
        port = 18730;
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
              "auth users" = "sysupdate-rsync";
              "secrets file" = rsyncCredentialFile;
              "max connections" = "1";
              "list" = "false";
              "incoming chmod" = "0660";
              "refuse options" = refuseOptions;
              "early exec" = "${receiver}/bin/sysupdate-rsync-ingress hook-early --config ${configFile}";
              "pre-xfer exec" = "${receiver}/bin/sysupdate-rsync-ingress hook-pre-xfer --config ${configFile}";
              "post-xfer exec" = "${receiver}/bin/sysupdate-rsync-ingress hook-post-xfer --config ${configFile}";
            };
            accepted = {
              path = acceptedDir;
              comment = "Read-only accepted release receipts";
              "read only" = "true";
              "write only" = "false";
              "auth users" = "sysupdate-rsync";
              "secrets file" = rsyncCredentialFile;
              "max connections" = "1";
              "list" = "false";
              "refuse options" = refuseOptions;
            };
          };
        };
      };
    };

  testScript = ''
    machine.start()
    machine.wait_for_unit("multi-user.target")

    STAGING_ROOT = "${stagingRoot}"
    INBOX = "${inboxDir}"
    HOOKS = "${hookDir}"
    PENDING = "${pendingDir}"
    READY = "${readyDir}"
    ACCEPTED = "${acceptedDir}"
    HANDOFF_SOCKET = "${handoffSocket}"
    TARGET_DIR = "${targetDir}"
    RECEIVER = "${receiver}/bin/sysupdate-rsync-ingress"
    SYSTEMD_SYSUPDATE = "${pkgs.systemd}/lib/systemd/systemd-sysupdate"
    WORK = "/run/sysupdate-test"
    CERT_DIR = WORK + "/certs"
    SIGNER_CERT = CERT_DIR + "/signer.crt"
    SIGNER_KEY = CERT_DIR + "/signer.key"
    ATTACKER_CERT = CERT_DIR + "/attacker.crt"
    ATTACKER_KEY = CERT_DIR + "/attacker.key"
    PINNED_CERT = "${pinnedReleaseCertFile}"
    DAEMON_CREDENTIAL = "${rsyncCredentialFile}"
    VALID_PASS = WORK + "/upload.pass"
    WRONG_PASS = WORK + "/wrong.pass"
    CREDENTIAL = "vm-upload-credential-SENTINEL-9f3a"
    WRONG_CREDENTIAL = "vm-wrong-credential-SENTINEL-7c21"
    DATA_UUID = "01234567-89ab-cdef-0123-456789abcdef"
    HASH_UUID = "fedcba98-7654-3210-fedc-ba9876543210"
    VALID_VERSION = "1.1.0"

    def shell_value(cmd):
        return machine.succeed(cmd).strip()

    def stat_fields(path):
        return shell_value("stat -c '%a %u %g' " + path)

    def assert_empty_dir(path):
        machine.wait_until_succeeds("test -d " + path + " && test -z \"$(ls -A " + path + ")\"")

    def names_for(version):
        return [
            "nixos_" + version + "_" + DATA_UUID + ".root.zst",
            "nixos_" + version + "_" + HASH_UUID + ".verity.zst",
            "nixos_" + version + ".efi.zst",
        ]

    def release_paths(version):
        directory = WORK + "/releases/" + version
        return [directory + "/" + name for name in names_for(version)]

    def make_release(version, root_size, verity_size, uki_size):
        directory = WORK + "/releases/" + version
        machine.succeed("mkdir -p " + directory)
        for path, size in zip(release_paths(version), [root_size, verity_size, uki_size]):
            machine.succeed("truncate -s " + size + " " + path)
        return release_paths(version)

    def sign_release(version, cert, key):
        root, verity, uki = release_paths(version)
        envelope = WORK + "/envelopes/" + version + ".der"
        digest = shell_value(
            RECEIVER
            + " sign --target hephaestus --version "
            + version
            + " --root "
            + root
            + " --verity "
            + verity
            + " --uki "
            + uki
            + " --cert "
            + cert
            + " --key "
            + key
            + " --out "
            + envelope
        )
        assert len(digest) == 64, "unexpected sign digest: " + digest
        assert shell_value("sha256sum " + envelope + " | cut -d' ' -f1") == digest
        return envelope, digest

    def upload_command(files, envelope, password_file):
        remote = "rsync://sysupdate-rsync@127.0.0.1:18730/images/"
        return (
            "rsync --early-input="
            + envelope
            + " --password-file="
            + password_file
            + " "
            + " ".join(files)
            + " "
            + remote
            + " 2>&1"
        )

    def assert_no_secret(output):
        assert CREDENTIAL not in output, "sanitized output leaked the upload credential"
        assert WRONG_CREDENTIAL not in output, "sanitized output leaked a rejected credential"

    machine.succeed("rsync --version | grep -F 'rsync  version 3.5.2'")
    machine.succeed(SYSTEMD_SYSUPDATE + " --version | grep -F '262.2'")
    machine.succeed("test -x " + RECEIVER)
    machine.succeed("test -x ${pkgs.openssl}/bin/openssl")

    # No real boot/ESP target is configured and no sysupdate or reboot unit is
    # scheduled or active in this disposable VM.
    machine.fail("systemctl is-active systemd-sysupdate-update.timer")
    machine.fail("systemctl is-active systemd-sysupdate-update.service")
    machine.fail("systemctl is-active systemd-sysupdate-reboot.timer")
    machine.fail("systemctl list-timers --all --no-pager | grep -F systemd-sysupdate")
    machine.succeed("grep -R -F 'Path=" + TARGET_DIR + "' /etc/sysupdate.d")
    machine.fail("grep -R -F '/boot' /etc/sysupdate.d")
    machine.fail("grep -R -F '/EFI' /etc/sysupdate.d")
    machine.succeed("install -d -m 0755 /var/lib/sysupdate-test " + TARGET_DIR)
    assert_empty_dir(TARGET_DIR)

    machine.succeed("mkdir -p " + STAGING_ROOT)
    machine.succeed("truncate -s 64M /tmp/ingress-volume.img")
    machine.succeed("mkfs.ext4 -F -q /tmp/ingress-volume.img")
    machine.succeed("mount -o loop /tmp/ingress-volume.img " + STAGING_ROOT)
    machine.succeed("findmnt -n -o FSTYPE " + STAGING_ROOT + " | grep -x ext4")

    machine.succeed("install -d -m 0750 -o 921 -g 920 " + STAGING_ROOT)
    machine.succeed("install -d -m 0770 -o 921 -g 920 " + INBOX + " " + HOOKS)
    machine.succeed("install -d -m 0700 -o 921 -g 920 " + PENDING)
    machine.succeed("install -d -m 0750 -o 921 -g 920 " + READY + " " + ACCEPTED)
    assert stat_fields(STAGING_ROOT) == "750 921 920"
    assert stat_fields(INBOX) == "770 921 920"
    assert stat_fields(HOOKS) == "770 921 920"
    assert stat_fields(PENDING) == "700 921 920"
    assert stat_fields(READY) == "750 921 920"
    assert stat_fields(ACCEPTED) == "750 921 920"

    machine.succeed("install -d -m 0755 " + WORK + " " + CERT_DIR)
    machine.succeed("install -d -m 0755 " + WORK + "/releases " + WORK + "/envelopes")
    machine.succeed("install -d -m 0755 /run/secrets")
    machine.succeed(
        "openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes "
        "-keyout "
        + SIGNER_KEY
        + " -out "
        + SIGNER_CERT
        + " -subj /CN=vm-trusted-release-signer -days 2 2>&1"
    )
    machine.succeed(
        "openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes "
        "-keyout "
        + ATTACKER_KEY
        + " -out "
        + ATTACKER_CERT
        + " -subj /CN=vm-untrusted-release-signer -days 2 2>&1"
    )
    machine.succeed("install -m 0400 -o 921 -g 920 " + SIGNER_CERT + " " + PINNED_CERT)
    machine.succeed("printf '%s\\n' 'sysupdate-rsync:" + CREDENTIAL + "' > " + DAEMON_CREDENTIAL)
    machine.succeed("chown 922:920 " + DAEMON_CREDENTIAL)
    machine.succeed("chmod 0400 " + DAEMON_CREDENTIAL)
    machine.succeed("printf '%s\\n' '" + CREDENTIAL + "' > " + VALID_PASS)
    machine.succeed("chmod 0400 " + VALID_PASS)
    machine.succeed("printf '%s\\n' '" + WRONG_CREDENTIAL + "' > " + WRONG_PASS)
    machine.succeed("chmod 0400 " + WRONG_PASS)

    machine.succeed("systemctl start sysupdate-rsync-ingress-publisher")
    machine.wait_until_succeeds("test -S " + HANDOFF_SOCKET)
    machine.succeed("systemctl start rsync")
    machine.wait_for_unit("rsync")
    machine.wait_for_open_port(18730, "127.0.0.1")
    machine.succeed("test -d " + INBOX + " && test -z \"$(ls -A " + INBOX + ")\"")

    # Valid synthetic triplet: signed, uploaded with the authenticated
    # write-only module, published, and confirmed through the read-only
    # accepted module.
    valid_files = make_release(VALID_VERSION, "128K", "64K", "32K")
    valid_envelope, valid_digest = sign_release(VALID_VERSION, SIGNER_CERT, SIGNER_KEY)
    valid_upload = machine.succeed(upload_command(valid_files, valid_envelope, VALID_PASS))
    assert_no_secret(valid_upload)
    assert_empty_dir(INBOX)
    assert_empty_dir(PENDING)
    assert_empty_dir(HOOKS)

    ready_names = set(shell_value("ls -1 " + READY).splitlines())
    assert ready_names == set(names_for(VALID_VERSION)), "unexpected ready listing: " + repr(ready_names)
    assert shell_value("ls -1 " + ACCEPTED) == VALID_VERSION + ".der"
    for source, name in zip(valid_files, names_for(VALID_VERSION)):
        machine.succeed("cmp " + source + " " + READY + "/" + name)
    machine.succeed("cmp " + valid_envelope + " " + ACCEPTED + "/" + VALID_VERSION + ".der")
    assert stat_fields(ACCEPTED + "/" + VALID_VERSION + ".der") == "440 921 920"
    ready_stat = stat_fields(READY + "/" + names_for(VALID_VERSION)[0])
    assert ready_stat.split()[1:] == ["921", "920"], "ready file ownership: " + ready_stat
    assert int(ready_stat.split()[0], 8) & 0o022 == 0, "ready file is group/world writable"
    assert_empty_dir(HOOKS)

    fetched_receipt = WORK + "/receipt-" + VALID_VERSION + ".der"
    machine.succeed("rm -f " + fetched_receipt)
    receipt_output = machine.succeed(
        "rsync --password-file="
        + VALID_PASS
        + " rsync://sysupdate-rsync@127.0.0.1:18730/accepted/"
        + VALID_VERSION
        + ".der "
        + fetched_receipt
        + " 2>&1"
    )
    assert_no_secret(receipt_output)
    machine.succeed("cmp " + valid_envelope + " " + fetched_receipt)
    assert shell_value("sha256sum " + fetched_receipt + " | cut -d' ' -f1") == valid_digest

    read_only_output = machine.fail(
        "rsync --password-file="
        + VALID_PASS
        + " "
        + valid_envelope
        + " rsync://sysupdate-rsync@127.0.0.1:18730/accepted/ 2>&1"
    )
    assert_no_secret(read_only_output)
    assert "read only" in read_only_output.lower(), read_only_output
    assert shell_value("ls -1 " + ACCEPTED) == VALID_VERSION + ".der"
    assert shell_value("sha256sum " + ACCEPTED + "/" + VALID_VERSION + ".der | cut -d' ' -f1") == valid_digest

    listing = machine.succeed(
        SYSTEMD_SYSUPDATE + " list --definitions=/etc/sysupdate.d 2>&1"
    )
    print("systemd-sysupdate list output:\n" + listing)
    assert VALID_VERSION in listing, "valid version not listed by systemd-sysupdate"

    ready_baseline = shell_value("sha256sum " + READY + "/* | sort")
    accepted_baseline = shell_value("sha256sum " + ACCEPTED + "/* | sort")

    def assert_rejected_state(version):
        assert_empty_dir(INBOX)
        assert_empty_dir(PENDING)
        assert_empty_dir(HOOKS)
        assert shell_value("sha256sum " + READY + "/* | sort") == ready_baseline
        assert shell_value("sha256sum " + ACCEPTED + "/* | sort") == accepted_baseline
        machine.fail("test -e " + ACCEPTED + "/" + version + ".der")

    # Bad credentials are refused by rsyncd authentication before any hook or
    # inbox allocation.
    bad_cred_version = "1.2.0"
    make_release(bad_cred_version, "128K", "64K", "32K")
    bad_cred_envelope, _ = sign_release(bad_cred_version, SIGNER_CERT, SIGNER_KEY)
    bad_cred_output = machine.fail(
        upload_command(release_paths(bad_cred_version), bad_cred_envelope, WRONG_PASS)
    )
    assert_no_secret(bad_cred_output)
    assert "auth failed" in bad_cred_output.lower(), bad_cred_output
    assert_rejected_state(bad_cred_version)

    # A valid manifest signed by an untrusted key is rejected during pre-xfer
    # verification before any payload write.
    wrong_signer_version = "1.3.0"
    make_release(wrong_signer_version, "128K", "64K", "32K")
    wrong_signer_envelope, _ = sign_release(wrong_signer_version, ATTACKER_CERT, ATTACKER_KEY)
    wrong_signer_output = machine.fail(
        upload_command(release_paths(wrong_signer_version), wrong_signer_envelope, VALID_PASS)
    )
    assert_no_secret(wrong_signer_output)
    assert "verification" in wrong_signer_output.lower()
    assert_rejected_state(wrong_signer_version)

    # A valid signed envelope declaring more bytes than the small true ext4
    # capacity can admit is rejected before payload transfer.
    oversize_version = "1.4.0"
    make_release(oversize_version, "32M", "32M", "32M")
    oversize_envelope, _ = sign_release(oversize_version, SIGNER_CERT, SIGNER_KEY)
    oversize_output = machine.fail(
        upload_command(release_paths(oversize_version), oversize_envelope, VALID_PASS)
    )
    assert_no_secret(oversize_output)
    assert "capacity" in oversize_output.lower()
    assert_rejected_state(oversize_version)

    # Tamper with the uploaded payload after signing without changing its
    # length. rsync reports success (exit zero), while the publisher must
    # reject the digest mismatch and never create a candidate.
    changed_version = "1.5.0"
    changed_files = make_release(changed_version, "128K", "64K", "32K")
    changed_envelope, _ = sign_release(changed_version, SIGNER_CERT, SIGNER_KEY)
    machine.succeed(
        "printf 'X' | dd of=" + changed_files[0] + " bs=1 seek=0 conv=notrunc status=none"
    )
    changed_output = machine.succeed(
        upload_command(changed_files, changed_envelope, VALID_PASS)
    )
    assert_no_secret(changed_output)
    assert_rejected_state(changed_version)
    machine.wait_until_succeeds(
        "journalctl -u rsync --no-pager | grep -F 'SHA-256 does not match'"
    )

    # Sign a small declaration, then replace the root payload with far more
    # bytes than the declared size. Admission passes, the real ext4 volume
    # fills, rsync fails with ENOSPC, and the post-hook cleans up unverified
    # state without touching the accepted release.
    enospc_version = "1.6.0"
    enospc_files = make_release(enospc_version, "128K", "64K", "32K")
    enospc_envelope, _ = sign_release(enospc_version, SIGNER_CERT, SIGNER_KEY)
    machine.succeed("truncate -s 80M " + enospc_files[0])
    enospc_output = machine.fail(
        upload_command(enospc_files, enospc_envelope, VALID_PASS)
    )
    assert_no_secret(enospc_output)
    rsync_journal = machine.succeed("journalctl -u rsync --no-pager")
    assert (
        "no space left on device" in enospc_output.lower()
        or "no space left on device" in rsync_journal.lower()
    ), "rsync failure did not report ENOSPC"
    assert_rejected_state(enospc_version)

    final_listing = machine.succeed(
        SYSTEMD_SYSUPDATE + " list --definitions=/etc/sysupdate.d 2>&1"
    )
    assert VALID_VERSION in final_listing
    for rejected_version in [
        bad_cred_version,
        wrong_signer_version,
        oversize_version,
        changed_version,
        enospc_version,
    ]:
        assert rejected_version not in final_listing, (
            "rejected version became eligible: " + rejected_version
        )

    assert_empty_dir(TARGET_DIR)
    assert_empty_dir(INBOX)
    assert_empty_dir(PENDING)
    assert_empty_dir(HOOKS)
    assert stat_fields(STAGING_ROOT) == "750 921 920"
    assert stat_fields(INBOX) == "770 921 920"
    assert stat_fields(HOOKS) == "770 921 920"
    assert stat_fields(PENDING) == "700 921 920"
    assert stat_fields(READY) == "750 921 920"
    assert stat_fields(ACCEPTED) == "750 921 920"
    machine.fail("systemctl is-active systemd-sysupdate-update.timer")
    machine.fail("systemctl is-active systemd-sysupdate-update.service")
    machine.fail("systemctl is-active systemd-sysupdate-reboot.timer")
    machine.fail("systemctl list-timers --all --no-pager | grep -F systemd-sysupdate")
    machine.fail("test -e /EFI")
    machine.fail("test -e /run/systemd/shutdown/scheduled")
    service_logs = machine.succeed(
        "journalctl -u rsync -u sysupdate-rsync-ingress-publisher --no-pager"
    )
    assert_no_secret(service_logs)
  '';
}
