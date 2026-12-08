# NixOS guest configuration for the fabro Lima VM
# (flake output `nixosConfigurations.fabro-vm`, image
# `packages.aarch64-linux.fabro-vm-image`).
#
# Mirrors upstream nixos-lima's lima.nix base (qcow-efi layout, lima-init +
# guestagent, passwordless-sudo wheel user created from Lima's cidata) with
# the repo's flake nixpkgs for userspace and a stationary upstream kernel
# pin (see flakes/fabro-vm/boot.nix) so rebuilds reuse the release image's
# kernel derivation. The VM the
# personal host boots today is the pinned upstream RELEASE image
# (flakes/builders/modules/lima-vm.nix `image` default); this configuration
# matters once a Linux builder exists to build a custom image (then switch
# the module's `image.location` to the store path) or for remote deployment
# into the running instance (`nixos-rebuild --target`). The guest runs
# Podman with a Docker-compatible API socket (fabro's docker sandbox
# provider) plus the fabro, LiteLLM, and OpenCode services (with their
# secrets from sops-nix, `sops` block below), a loopback-only iii engine
# (flakes/fabro-vm/iii.nix) with its ADE console project
# (flakes/fabro-vm/iii-console.nix) and the `software-factory` llm-router
# project (flakes/fabro-vm/iii-software-factory.nix), and joins the tailnet as
# a Tailscale Services host advertising the applications (./tailscale.nix).
{
  areaFabroVm,
  areaLitellm,
  rsync34,
  config,
  lib,
  pkgs,
  ...
}:
let
  # Keys in `fabro.onePasswordSecrets` that have no matching entry in
  # `config.sops.secrets` — hits the assertions block in config.
  onePasswordUndeclared = lib.filter (name: !config.sops.secrets ? "${name}") (
    lib.attrNames config.fabro.onePasswordSecrets
  );
in
{
  imports = [
    # Reusable boot/disk/mount wiring exported by the fabro-vm area: the
    # qemu-guest profile, the stationary kernel, the qcow-efi disk layout,
    # the /var/lib/fabro virtiofs entry (tag supplied via specialArgs from
    # the HOST's Lima mounts), and the lima-init duplicate-fstab cleaner.
    areaFabroVm.nixosModules.boot
    # `system.build.qcow-efi` for packages.aarch64-linux.fabro-vm-image
    # (grows the root partition into the Lima-assigned disk size).
    areaFabroVm.nixosModules.image
    # The reusable Fabro server service module exported by the fabro-vm area;
    # the guest below binds its identity, sops references, and container-engine
    # dependencies.
    areaFabroVm.nixosModules.fabro
    # The repo-owned sandbox image (fabro.sandboxImage: the nix-snapshotter
    # OCI archive) that becomes Fabro's `default` environment image, plus
    # the loader unit that publishes it into the local Podman store. Both are
    # exported by the fabro-vm area; the guest below binds its sops template,
    # prewarmed flake inputs, and Podman policy.
    areaFabroVm.nixosModules.sandbox-image
    areaFabroVm.nixosModules.sandbox
    ./darwin-dispatch.nix
    areaLitellm.nixosModules.litellm
    # The reusable `fabro.postgres` declaration surface exported by the
    # fabro-vm area; the guest below enables it and the workload modules
    # extend it.
    areaFabroVm.nixosModules.postgres
    # LiteLLM's `fabro.postgres` declarations and fixed system accounts.
    areaLitellm.nixosModules.litellm-db
    # The reusable podman-bridge API bridge implementation exported by the
    # fabro-vm area: lets dispatch workflow sandboxes create and start
    # (and the bridge transparently approves) child runs without a Fabro
    # credential in any sandbox environment. The guest owns its identity and
    # the firewall binding below.
    areaFabroVm.nixosModules.fabro-api-bridge
    # The OpenCode v1 web console (DynamicUser service; svc:opencode).
    ./opencode.nix
    # The loopback-only iii engine: the `fabro.iii` configuration
    # rendered to a store path plus `iii.service` (DynamicUser, state in
    # /var/lib/iii) that executes the `iii` package installed below.
    areaFabroVm.nixosModules.iii
    # The iii console: `iii-console.service` runs the pinned `ade` worker
    # inside a generated `console` Compose project against the loopback
    # engine, with its state in /var/lib/iii-console.
    areaFabroVm.nixosModules.iii-console
    # The `software-factory` iii Compose project: the pinned `llm-router`,
    # `provider-openai`, `state`, `session-manager`, `queue`,
    # `context-manager`, `harness`, `worktree`, `workflow`, `cron`, `github`,
    # `ide`, `kanban`, `judge`, and source-built `judge-openai` workers,
    # pointed at the loopback LiteLLM proxy, with its state in
    # /var/lib/iii-software-factory.
    areaFabroVm.nixosModules.iii-software-factory
    # Tailnet registration (OAuth credential auth key) and advertisement
    # of the fabro, litellm, opencode, iii, and iii-console services
    # (svc:fabro / svc:litellm / svc:opencode / svc:iii / svc:iii-console).
    ./tailscale.nix
  ];

  # 1Password source manifest for the guest's sops store
  # (secrets/fabro-vm.yaml): each entry maps a `sops.secrets` name to
  # the 1Password item field it is mirrored from. Nothing on the guest
  # reads this option at runtime — sops-nix deploys the decrypted store —
  # it is evaluated by `nix run '.#fabro-sync-from-1password'` (see
  # flakes/fabro/scripts/fabro-sync-from-1password.nix), which `op read`s every URI
  # and rewrites the encrypted store. Keys declared in `sops.secrets`
  # without an entry here are carried forward from the prior store by
  # that sync instead. Editing a URI here takes effect on the next sync
  # run without rebuilding anything.
  options.fabro.onePasswordSecrets = lib.mkOption {
    type = lib.types.attrsOf lib.types.str;
    default = { };
    description = ''
      Map of sops secret name to the 1Password URI its value is mirrored
      from, consumed by the fabro-sync-from-1password helper.
    '';
  };

  config = {
    fabro.darwinBuilder.enable = true;
    # Deployed public endpoint and sign-in identity for the reusable Fabro
    # server module (schema in flakes/fabro-vm/fabro-server-options.nix). The
    # tailnet service name is advertised by tailscale.nix; only this guest's
    # account may sign in through the web UI.
    fabro.server = {
      webUrl = "https://fabro.tuxedo-musical.ts.net";
      githubAllowedUsernames = [ "DWSR" ];
    };
    # The single socket-only PostgreSQL 18.7 cluster and its declaration
    # surface (flakes/fabro-vm/postgres.nix). Workload modules extend the
    # declarations.
    fabro.postgres.enable = true;
    # lima-init reconfigures the system from Lima's cidata userdata at boot
    # (user, SSH keys, mounts) and runs the lima-guestagent daemon as a
    # systemd service.
    services.lima.enable = true;

    # Deployed identities for the reusable service modules under
    # flakes/fabro-vm/: both run as the Lima cidata user that owns the VZ
    # state share and holds the podman group for the Docker-compatible
    # socket. The state root /var/lib/fabro is a virtiofs share of the
    # host's ~/.local/state/fabro; VZ maps the whole share to the cidata
    # user, so any other identity (a DynamicUser above all) fails EPERM
    # against even a chown of the state dirs. The modules keep the unit
    # behavior; only the guest binds who the units run as.
    systemd.services.fabro.serviceConfig = {
      User = "brandonmcnama";
      SupplementaryGroups = [ "podman" ];
    };
    systemd.services.fabro-api-bridge.serviceConfig = {
      User = "brandonmcnama";
      SupplementaryGroups = [ "podman" ];
    };

    fabro.onePasswordSecrets = {
      "fabro-session-secret" = "op://Private/Fabro/Session Secret";
      "fabro-dev-token" = "op://Private/Fabro/Dev Token";
      "litellm-master-key" = "op://Private/LiteLLM/Master Key";
      "opencode-api-key" = "op://Private/OpenCode/API Key";
      # The fabro host's GitHub PAT (the `Tokens` section of the `GitHub`
      # item holds one field per host). See the github-token entry in
      # sops.secrets below.
      "github-token" = "op://Private/GitHub/Tokens/Fabro";
      "tailscale-oauth-secret" = "op://Infrastructure/Fabro Host Tailscale Credentials/Client Secret";
      "build-client-key" =
        "op://Infrastructure/Fabro nix remote builder key/private key?ssh-format=openssh";
      "build-host-key" = "op://Infrastructure/Fabro mac-builder Build Credentials/Host Public Key";
      # The Fabro VM reuses the same build client key for both the mac and
      # Linux builders, so the Linux builder client key is mirrored from the
      # same 1Password item as build-client-key (not a separate item).
      "linux-builder-client-key" =
        "op://Infrastructure/Fabro nix remote builder key/private key?ssh-format=openssh";
      # The OpenCode v1 server's secrets (opencode.nix): a dedicated
      # GitHub PAT, its basic-auth server password, and the SSH
      # commit-signing key (a 1Password SSH Key item — multi-line value;
      # fabro-sync-from-1password emits it as a YAML double-quoted scalar).
      "opencode-github-token" = "op://Private/GitHub/Tokens/OpenCode";
      "opencode-server-password" = "op://Private/OpenCode/Server Password";
      "opencode-signing-key" = "op://Private/OpenCode Signing Key/private key";
    };

    # nixpkgs' rsync bump to 3.5.0 broke the kernel build's post-install
    # rsync of the module sources (a local-copy regression in
    # RsyncProject/rsync#1050's class: deterministic "error in socket IO
    # (code 10) at io.c(949)" + SIGUSR1 to the generator inside the nix
    # build sandbox). Pin rsync to the 25.05 release (3.4.x) in this
    # guest's package set until nixpkgs ships a fixed 3.5.x.
    nixpkgs.overlays = [
      (
        _: prev:
        let
          old = import rsync34 { system = prev.stdenv.hostPlatform.system; };
        in
        {
          # Dynamic attr access: `old.rsync` trips statix's inherit rule
          # here, and `inherit (old) rsync` loses the overlay's last-arg
          # position.
          rsync = old."rsync";
        }
      )
    ];

    # Keep the sync manifest honest: every URI-mapped key must be
    # declared (an undeclared entry would sync a value the guest never
    # deploys).
    assertions = [
      {
        assertion = onePasswordUndeclared == [ ];
        message =
          "fabro.onePasswordSecrets entries without a matching sops.secrets declaration: "
          + lib.concatStringsSep ", " onePasswordUndeclared;
      }
    ];

    # Encrypted store (secrets/fabro-vm.yaml, recipient `&host_fabro`).
    # The guest's age private key lives outside the repo at
    # /var/lib/sops-nix/key.txt (installed during bootstrap; private copy
    # in the Private vault as `sops-age-key-fabro` — see
    # secrets/README.md). Decryption happens in system activation, before
    # normal units start, so the application services read the rendered
    # env files at systemd start without secrets entering the Nix store.
    sops = {
      defaultSopsFile = ../../secrets/fabro-vm.yaml;

      # Single key source: the age file. Disable the SSH-host-key and GPG
      # probes so decryption only ever uses /var/lib/sops-nix/key.txt.
      age = {
        keyFile = "/var/lib/sops-nix/key.txt";
        sshKeyPaths = [ ];
      };
      gnupg.sshKeyPaths = [ ];

      secrets = {
        fabro-session-secret = { };
        fabro-dev-token = { };
        litellm-master-key = { };
        opencode-api-key = { };
        # OAuth client secret (`tskey-client-…`) consumed as the
        # services.tailscale auth key (tailscale.nix: authKeyFile). Source:
        # op://Infrastructure/Fabro Host Tailscale Credentials/Client
        # Secret.
        tailscale-oauth-secret = { };

        "build-client-key" = {
          path = "/run/secrets/build-client-key";
          mode = "0400";
          owner = "root";
          group = "root";
          restartUnits = [
            "fabro-darwin-builders.service"
            "nix-daemon.service"
          ];
        };
        "build-host-key" = {
          path = "/run/secrets/build-host-key";
          mode = "0400";
          owner = "root";
          group = "root";
          restartUnits = [
            "fabro-darwin-builders.service"
            "nix-daemon.service"
          ];
        };

        "linux-builder-client-key" = {
          path = "/run/secrets/linux-builder-client-key";
          mode = "0400";
          owner = "root";
          group = "root";
          restartUnits = [
            "fabro-darwin-builders.service"
            "nix-daemon.service"
          ];
        };

        # The fabro host's GitHub PAT (source: op://Private/GitHub/Tokens/
        # Fabro, mirrored by fabro-sync-from-1password). Consumed through
        # the fabro-env template below as GITHUB_TOKEN, which is ALSO the
        # rendered source for the server-vault GITHUB_TOKEN the
        # token-strategy GitHub integration actually reads
        # (flakes/fabro-vm/fabro.nix: server.integrations.github.strategy = "token").
        # Verified 2026-10-13: with GITHUB_TOKEN present in both the
        # rendered env file and the server process environment,
        # /api/v1/system/integrations still reported
        # missing_credentials:["GITHUB_TOKEN"]; seeding the server vault
        # (imperative `fabro secret set GITHUB_TOKEN --value-stdin`,
        # sourced from /run/secrets/github-token) flipped it to
        # configured:true immediately. The vault is imperative state on
        # the /var/lib/fabro virtiofs share (it survives VM recreation:
        # LITELLM_API_KEY was already back post-delete), so each FRESH
        # VM needs that one `secret set` run again after the switch.
        github-token = { };

        # OpenCode server secrets (opencode.nix). The dedicated GitHub PAT
        # for the opencode service (source:
        # op://Private/GitHub/Tokens/OpenCode): exported as both
        # GITHUB_TOKEN and GH_TOKEN by the opencode-env template below;
        # git pushes authenticate through `gh auth git-credential`.
        opencode-github-token = { };
        # The opencode server's basic-auth password (source:
        # op://Private/OpenCode/Server Password); the username defaults to
        # `opencode`. The tailnet ACL gates reachability; this gates the
        # app itself.
        opencode-server-password = { };
        # The git SSH commit-signing key (source:
        # op://Private/OpenCode Signing Key — a 1Password SSH Key item,
        # so the value is multi-line; fabro-sync-from-1password emits it
        # as a YAML double-quoted scalar). Handed to the service as a
        # systemd credential (opencode.nix: LoadCredential), never via
        # the environment.
        opencode-signing-key = { };
      };

      # systemd EnvironmentFiles the services consume
      # (flakes/fabro-vm/fabro.nix, flakes/litellm/litellm.nix, and
      # opencode.nix reference config.sops.templates.<name>.path):
      #   * fabro-env — the dev-token auth pair fabro REQUIRES (dev-token
      #     start refuses to run without SESSION_SECRET + FABRO_DEV_TOKEN),
      #     plus GITHUB_TOKEN (the GitHub PAT: the token-strategy
      #     integration reads it from the server vault — see the
      #     github-token sops.secrets comment above — and this export
      #     is the rendered source to seed the vault from).
      #   * litellm-env — LITELLM_MASTER_KEY, which litellm honours as the
      #     proxy master key, and OPENCODE_API_KEY, which the opencode-*
      #     deployments resolve via `os.environ/OPENCODE_API_KEY` (the
      #     same env-var shape the mac launchd wrapper exported; no secret
      #     lands in the config in the store).
      #   * opencode-env — the opencode server's token env (the same PAT
      #     as both GITHUB_TOKEN and GH_TOKEN), the litellm master key for
      #     the provider's `{env:LITELLM_MASTER_KEY}` api key, and the
      #     server's basic-auth password.
      #   * iii-software-factory-env — OPENAI_API_KEY, the credential
      #     fallback read in llm-router's process and judge-openai's proxy
      #     authentication, carrying the LiteLLM master key so both workers
      #     authenticate to the loopback proxy; and GH_TOKEN, the GitHub PAT
      #     the github worker hands to its child gh processes
      #     (flakes/fabro-vm/iii-software-factory.nix).
      #
      # Each template restarts its consumer when the rendered value
      # changes: systemd does not track EnvironmentFile contents, so
      # without restartUnits a rotated secret is only picked up after the
      # next manual restart or reboot.
      templates = {
        "fabro-env" = {
          restartUnits = [ "fabro.service" ];
          content = ''
            SESSION_SECRET=${config.sops.placeholder.fabro-session-secret}
            FABRO_DEV_TOKEN=${config.sops.placeholder.fabro-dev-token}
            GITHUB_TOKEN=${config.sops.placeholder.github-token}
          '';
        };

        "litellm-env" = {
          restartUnits = [ "litellm.service" ];
          content = ''
            LITELLM_MASTER_KEY=${config.sops.placeholder.litellm-master-key}
            OPENCODE_API_KEY=${config.sops.placeholder.opencode-api-key}
          '';
        };

        "opencode-env" = {
          restartUnits = [ "opencode.service" ];
          content = ''
            GITHUB_TOKEN=${config.sops.placeholder."opencode-github-token"}
            GH_TOKEN=${config.sops.placeholder."opencode-github-token"}
            LITELLM_MASTER_KEY=${config.sops.placeholder.litellm-master-key}
            OPENCODE_SERVER_PASSWORD=${config.sops.placeholder."opencode-server-password"}
          '';
        };

        # provider-openai's credential_env_var is OPENAI_API_KEY, read by the
        # llm-router process, and judge-openai reads the same variable to
        # authenticate to the proxy; GH_TOKEN is the github worker's gh
        # credential. The LiteLLM master key is the same value the
        # `litellm-env` template gives the proxy.
        "iii-software-factory-env" = {
          restartUnits = [ "iii-software-factory.service" ];
          content = ''
            OPENAI_API_KEY=${config.sops.placeholder.litellm-master-key}
            GH_TOKEN=${config.sops.placeholder.github-token}
          '';
        };
      };
    };

    # Guest hostname, matching flakes/builders/modules/lima-vm.nix's
    # `hostname` provision (which covers the upstream release image until
    # this configuration can be built into a custom image / deployed).
    networking.hostName = "fabro";

    # Podman is the container engine behind fabro's docker sandbox
    # provider. dockerSocket.enable makes systemd symlink /run/docker.sock
    # -> /run/podman/podman.sock, so the provider's default bollard
    # transport (unix:///var/run/docker.sock) keeps working; dockerCompat
    # adds the docker CLI alias NixOS's docker module used to install. The
    # podman group membership for the cidata user is granted by the Lima
    # module's `provision`, because lima-init creates that user
    # imperatively on each boot and users.users must not declare it
    # (mutableUsers stays true so rebuilds preserve it).
    #
    # autoPrune is the module's generated `podman-prune` oneshot + timer
    # pair: the docker sandbox provider never removes the containers, fetched
    # images, or per-run volumes a finished fabro run leaves in the rootful
    # store, so without a reaper the guest's virtual disk grows until Lima's
    # `disk` size fills. The module renders `podman system prune -f` plus
    # `flags` (`-a` extends the prune to images no container references;
    # `--volumes` also removes volumes no container references — plain
    # `podman system prune` keeps volumes and `-a` does not imply
    # `--volumes`) on `dates` (the module default, weekly, is too slow a
    # reaper for this host); the timer is Persistent (catches up a missed run
    # after a VM stop) with the module's 30-min RandomizedDelaySec jitter.
    virtualisation.podman = {
      enable = true;
      dockerSocket.enable = true;
      dockerCompat = true;
      autoPrune = {
        enable = true;
        flags = [
          "-a"
          "--volumes"
        ];
        dates = "hourly";
      };
    };

    # Serve the Fabro API to sandbox containers on the podman bridge, with
    # per-container identity checks (see flakes/fabro-vm/api-bridge.nix).
    # The allowed slugs are the workflows whose running instances may use
    # the API: dispatch and kiro-impl create children, and oneshot lists
    # live runs to avoid duplicate work for the same issue. The allowed
    # version variables are the pinned child workflow-version ids the
    # bridge accepts in a create request.
    services.fabro-api-bridge = {
      enable = true;
      allowedWorkflowSlugs = [
        "dispatch"
        "kiro-impl"
        "oneshot"
      ];
      allowedVersionVariables = [
        "kiro_spec_workflow_version"
        "oneshot_workflow_version"
        "dependabot_workflow_version"
        "kiro_task_workflow_version"
        "kiro_feedback_workflow_version"
        "security_remediation_workflow_version"
      ];
    };

    # The firewall rule the bridge relies on: sandbox containers hold
    # 10.88.0.0/16 addresses on podman0 and one host-local destination (the
    # bridge) for TCP 32276. Everything else from the bridge stays subject
    # to nixos-fw's defaults. The binding stays at root with the rest of the
    # guest's network configuration; the reusable bridge module only owns
    # the listener.
    networking.firewall.extraCommands = lib.optionalString config.services.fabro-api-bridge.enable ''
      iptables -w -A nixos-fw -p tcp -s 10.88.0.0/16 -d 10.88.0.1 --dport 32276 -j nixos-fw-accept
    '';

    # ssh
    services.openssh.enable = true;

    # Lima provisioning scripts run as the cidata user via passwordless sudo.
    security.sudo.wheelNeedsPassword = false;

    # lima-init imperatively adds the user at startup; `users.mutableUsers`
    # must stay true or a `nixos-rebuild` would overwrite that user and break
    # login (upstream documents the same requirement).
    users.mutableUsers = true;

    # nixos-rebuild's switch-to-configuration reloads user units for every
    # logind user by spawning itself as that user and connecting to the user
    # dbus. lima-init owns the cidata user, so there is no
    # `users.users.brandonmcnama` to hang `linger = true` on. Enable lingering
    # and start the user manager explicitly; otherwise
    # /run/user/501/bus is a stale socket, the child fails with
    # "Failed to open dbus connection", and the switch exits 4.
    systemd.services.fabro-lima-user-manager = {
      description = "Start the Lima cidata user manager for nixos-rebuild";
      wantedBy = [ "multi-user.target" ];
      after = [
        "systemd-logind.service"
        "lima-init.service"
      ];
      requires = [ "systemd-logind.service" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
      };
      # Upholds keeps user@501.service active while this oneshot is active:
      # 501 is the Lima cidata UID, so a manager that dies between switches is
      # restarted automatically (user@.service itself has Restart=no).
      unitConfig.Upholds = "user@501.service";
      script = ''
        ${config.systemd.package}/bin/loginctl enable-linger brandonmcnama
        ${config.systemd.package}/bin/systemctl start "user@$(${pkgs.coreutils}/bin/id -u brandonmcnama).service"
      '';
    };

    # The guest is headless and must not power off on an input event. Apple
    # Virtualization exposes the host keyboard and the ACPI power button to
    # the guest (`/dev/input/event0` PNP0C0C, plus the virtual USB keyboard),
    # and a stray host key mapped to KEY_POWER was logged by systemd-logind as
    # `Power key pressed short` about 30-90 s after boot, shutting the guest
    # down before the reboot-durability check could run. The action is
    # logind's default (`poweroff`), so it is disabled at the source: no
    # guest-side key handler can power the VM off, and the host stays in
    # control of its lifecycle.
    services.logind.settings.Login.HandlePowerKey = "ignore";

    # Remote deployment into the instance's nix store.
    nix.settings = {
      experimental-features = [
        "nix-command"
        "flakes"
      ];
      trusted-users = [ "@wheel" ];
      # Fabro must never build derivations locally; all builds go through the
      # configured remote builders (darwin-dispatch.nix sets the same value
      # alongside distributedBuilds). Keep this here so the policy holds even
      # when dispatch is disabled.
      max-jobs = 0;
    };

    # Store maintenance. GC reaps the generation-per-switch accretion on
    # this deploy target with the repo's shared retention policy
    # (--delete-older-than 7d keeps a week of rollback), and the
    # optimiser hard-links duplicate store paths (nixpkgs' generated unit
    # is nice 19 with idle CPU/IO scheduling behind an AC-power condition,
    # so it does not contend with fabro runs). systemd's `daily` is
    # 00:00 in the guest's zone; both module-generated timers are
    # Persistent, so a run missed while the VM was stopped fires after
    # boot instead.
    nix.gc = {
      automatic = true;
      dates = "daily";
      options = "--delete-older-than 7d";
    };
    nix.optimise = {
      automatic = true;
      dates = [ "daily" ];
    };

    environment.systemPackages = with pkgs; [
      # Packages installed with the pivot off macOS (the mac-side launchd
      # services were removed with it; the systemd services live in
      # flakes/fabro-vm/fabro.nix and flakes/litellm/litellm.nix).
      # `fabro` and `litellm-db-unstable` come
      # from the repo's overlay (applied in flake.nix): the latter is the
      # offline LiteLLM 1.108 proxy build (nixpkgs-unstable) with the
      # generated Prisma client, not nixpkgs' stable litellm.
      fabro
      pkgs.litellm-db-unstable
      # The pinned iii 0.26.0 engine (flakes/fabro-vm/overlays/iii.nix) that
      # iii.service (flakes/fabro-vm/iii.nix) executes with `lib.getExe`.
      iii

      btop
      nextvi # small version of vi
      gitMinimal # minimal version of git
    ];

    system.stateVersion = "26.05";
  };
}
