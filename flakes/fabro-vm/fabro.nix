# Fabro server on the fabro host: the workflow engine's API server + web UI
# as a systemd service (the mac's `programs.fabro` launchd agent, minus its
# Keychain machinery). Depends on LiteLLM (model routing) and the container
# engine API (Podman's Docker-compatible socket; the docker sandbox
# provider) with hard `requires` semantics: stopping either stops fabro,
# and both are up before fabro starts.
#
# This module is exported by `flakes/fabro-vm/`; the VM consumer imports it
# and keeps the deployed identity (the Lima cidata user and its podman group),
# the sops declarations/templates, and the network bindings; this module only
# references the rendered sops env file and declares the unit behavior.
#
# The ported settings keep the runtime-verified values the mac agent
# deployed (same fabro build channel), with the guest paths substituted:
#   * artifacts local.root: <FABRO_STORAGE_DIR>/objects (was the mac's
#     ~/.local/share/fabro/objects).
#   * `server.auth.methods = ["dev-token"]` is REQUIRED by fabro (the field
#     has no "none": the server refuses to start without a bootstrap
#     method, and dev-token start requires the SESSION_SECRET +
#     FABRO_DEV_TOKEN pair). The pair is NOT in the Nix store: systemd
#     loads it from the sops-nix-rendered env file
#     (`sops.templates."fabro-env"` in the VM consumer:
#     decrypted from secrets/fabro.fabro.yaml into /run/secrets at
#     activation, then rendered as an EnvironmentFile). The template carries
#     the 1Password Fabro pair, so switching to it invalidates web/CLI
#     sessions bound to the pair the VM previously generated in-guest.
#
# settings.toml is installed into FABRO_HOME before every start (the
# state root /var/lib/fabro is Lima's writable virtiofs share of the
# host's ~/.local/state/fabro, so the fabro state physically lives on
# the macOS host and survives VM recreation). VZ maps the whole share to
# the Lima cidata user, so the guest binds that identity rather than a
# DynamicUser in the VM consumer; this module needs
# explicit ReadWritePaths under ProtectSystem=strict and waits for
# lima-init's fstab-derived mount units. The install keeps
# the declarative-wins semantics: the generated settings.toml overwrites
# runtime wizard edits on every start.
{
  config,
  lib,
  litellmFabroCatalog,
  pkgs,
  ...
}:
let
  tomlFormat = pkgs.formats.toml { };

  fabroStateDir = "/var/lib/fabro/home";
  fabroDataDir = "/var/lib/fabro/storage";

  fabroSettings = tomlFormat.generate "fabro-settings.toml" {
    llm.providers.litellm = {
      enabled = true;
      base_url = "http://127.0.0.1:4000/v1";
      # DeepSeek V4.1 Flash is the catalog's default model. Workflows that
      # need another logical model select it by its provider-free catalog
      # id; there is no cross-model fallback, so a rate-limited model fails
      # over only inside its own group.
      default_model = litellmFabroCatalog.defaultModel;

      # OpenCode's Go gateway rejects requests without a stable
      # x-opencode-session id; fabro never sends one itself (its lithos
      # client sends only content-type/authorization/accept/user-agent),
      # so attach a static id at the provider level. This header satisfies
      # that upstream requirement; it is NOT the affinity identity. The
      # affinity identity is the per-conversation `prompt_cache_key` fabro
      # emits for records whose catalog capabilities set `caching` /
      # `cache_routing`, which the gateway derives the session id from.
      default_headers."x-opencode-session" = "fabro-litellm";

      # Model records are supplied by the LiteLLM catalog projection: one per
      # logical model, keyed by provider-free logical id with `api_model`
      # equal to the key.
      inherit (litellmFabroCatalog) models;
    };

    cli = {
      exec.model = {
        provider = "litellm";
        name = litellmFabroCatalog.defaultModel;
      };

      target = {
        type = "http";
        url = "http://127.0.0.1:32276/api/v1";
      };
    };

    run = {
      environment.id = "default";
      model.name = litellmFabroCatalog.defaultModel;

      # Push every checkpoint: after each node commits to fabro/run/<id>,
      # publish the branch to origin so checkpoint timeline, fork, and
      # rewind can resolve checkpoints against the remote branch.
      run_branch = {
        enabled = true;
        push = true;
      };
    };

    server = {
      api.url = "http://127.0.0.1:32276/api/v1";

      artifacts = {
        prefix = "artifacts";
        provider = "local";
        local.root = "${fabroDataDir}/objects";
      };

      auth = {
        methods = [ "dev-token" ];
        # Fabro refuses to start when github auth is enabled with an empty
        # allowlist. The sandbox server configuration derives from this file,
        # and the oneshot reviewer runs `fabro preflight` for workflow diffs,
        # so leaving the list empty turns every such review into an
        # environment block. The guest supplies the only accounts that may
        # sign in through the web UI.
        github.allowed_usernames = config.fabro.server.githubAllowedUsernames;
      };

      integrations.github.strategy = "token";

      listen = {
        address = "127.0.0.1:32276";
        type = "tcp";
      };

      # `docker` is fabro's provider name: it speaks the Docker API,
      # served here by podman's compatibility socket (/run/docker.sock).
      sandbox.providers = {
        daytona.enabled = false;
        docker.enabled = true;
        local.enabled = true;
      };

      scheduler.max_concurrent_runs = 8;

      web = {
        enabled = true;
        # The tailnet-facing URL (svc:fabro is advertised at 443 by
        # tailscale.nix): the server redirects the web UI root here, and a
        # loopback self-reference would point tailnet clients at themselves.
        # The guest binds the deployed name; the API URL below stays
        # loopback-only — the in-guest CLI consumer does not traverse the
        # tailnet.
        url = config.fabro.server.webUrl;
      };
    };
  };
  # ExecStartPost health gate (same contract as litellm.nix's
  # litellmHealthGate): poll the API's /api/v1/health so "active"
  # means the listener answers, not just that the process spawned.
  # Curl's -f fails on 4xx/5xx, so a not-yet-ready response loops too.
  fabroHealthGate = pkgs.writeShellApplication {
    name = "fabro-health-gate";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.curl
    ];
    text = ''
      attempts=30
      for (( i = 1; i <= attempts; i++ )); do
        if curl -fsS --connect-timeout 2 --max-time 4 -o /dev/null 'http://127.0.0.1:32276/api/v1/health'; then
          exit 0
        fi
        echo "fabro-health-gate: probe $i/$attempts failed, retrying" >&2
        sleep 2
      done
      echo "fabro-health-gate: /api/v1/health never returned 200" >&2
      exit 1
    '';
  };
in
{
  # Deployment-owned values consumed by the settings rendered below. The
  # companion module owns the schema; this module reads the values, and the
  # consumer (the root guest or the standalone fixture) supplies them.
  imports = [ ./fabro-server-options.nix ];

  systemd.services.fabro = {
    description = "Fabro workflow engine server (API + web UI)";
    wantedBy = [ "multi-user.target" ];

    # Fabro relies on LiteLLM (model routing via llm.providers.litellm) and
    # the container engine API (podman.socket; the docker sandbox provider
    # connects through /run/docker.sock): hard dependencies, so stopping
    # either takes fabro down, and both are up before fabro. podman.service
    # is deliberately not named: it is socket-activated and exits when idle
    # while podman.socket stays listening. lima-init is the unit that writes
    # /etc/fstab entries for Lima's mounts and restarts local-fs.target —
    # the state share is guaranteed up only after it (RequiresMountsFor
    # below adds the mount-unit ordering too).
    after = [
      "podman.socket"
      "litellm.service"
      "lima-init.service"
      # The repo-built sandbox image is loaded into the local Podman store
      # before fabro's `default` environment can use it.
      "fabro-sandbox-image-load.service"
    ];
    requires = [
      "podman.socket"
      "litellm.service"
    ];
    wants = [ "fabro-sandbox-image-load.service" ];

    environment = {
      # Same FABRO_HOME/FABRO_STORAGE_DIR split the upstream Docker image
      # performs and the mac HM module mirrored.
      FABRO_HOME = fabroStateDir;
      FABRO_STORAGE_DIR = fabroDataDir;
      # Log to stdout so journald captures the stream.
      FABRO_LOG_DESTINATION = "stdout";
      # The store-path binary cannot self-upgrade; suppress the upgrade
      # check (same value the upstream CLI env docs document).
      FABRO_NO_UPGRADE_CHECK = "true";
      # Suppress Segment telemetry for the supervised server.
      FABRO_TELEMETRY = "off";
      HOME = "/var/lib/fabro";
    };

    # Workflow nodes (shell executors spawned by fabro runs) and host
    # hooks (`[[run.hooks]]` with `sandbox = false`, spawned by the
    # server as `sh -c`) resolve PATH here; git mirrors the dependency
    # the upstream Docker image installs, and bashInteractive supplies
    # the shell those host hooks spawn.
    path = [
      pkgs.git
      pkgs.coreutils
      pkgs.curl
      pkgs.jq
      pkgs.bashInteractive
    ];

    # The state subpaths must be writable explicitly under
    # ProtectSystem=strict (StateDirectory is unusable on a mount it
    # would chown), and start-up must wait for the mount unit so a
    # failed share fails loudly instead of silently writing into the
    # guest's root filesystem. unitConfig is a SIBLING of serviceConfig —
    # RequiresMountsFor inside serviceConfig would fail the unit-file
    # render with a set-coercion error.
    unitConfig.RequiresMountsFor = "/var/lib/fabro";

    serviceConfig = {
      # The dev-token auth pair (SESSION_SECRET, FABRO_DEV_TOKEN) and the
      # GitHub PAT (GITHUB_TOKEN; the token-strategy GitHub integration
      # itself reads it from the server vault — see the github-token
      # comment in default.nix — this export is the rendered source for
      # that one imperative `fabro secret set`) from the sops-nix template
      # env (rendered at activation from secrets/fabro.fabro.yaml; see
      # default.nix). Missing entries fail start-up loudly: dev-token auth
      # refuses to run without them anyway.
      EnvironmentFile = config.sops.templates."fabro-env".path;
      ExecStartPre = [
        # The state subdirectories live inside the host-owned share and
        # must exist before the settings install (and before the first
        # start ever saw them); idempotent, runs as the service user who
        # owns the share.
        "${pkgs.coreutils}/bin/mkdir -p ${fabroStateDir} ${fabroDataDir}"
        "${pkgs.coreutils}/bin/install -m 0600 -T ${fabroSettings} ${fabroStateDir}/settings.toml"
      ];
      ExecStart = "${lib.getExe pkgs.fabro} server start --foreground";
      ExecStartPost = lib.getExe fabroHealthGate;

      # explicit ReadWritePaths under ProtectSystem=strict.
      ReadWritePaths = [ "/var/lib/fabro" ];

      # The guest binds the deployed service identity (the Lima cidata user
      # that owns the state share) and the `podman` supplementary group in
      # the VM consumer. A reusable area module must not hardcode a host
      # identity.
      Restart = "on-failure";
      RestartSec = 5;
      NoNewPrivileges = true;
      PrivateTmp = true;
      ProtectSystem = "strict";
      ProtectHome = true;
      ProtectKernelLogs = true;
      ProtectKernelModules = true;
      ProtectKernelTunables = true;
      RestrictAddressFamilies = [
        "AF_UNIX"
        "AF_INET"
        "AF_INET6"
      ];
    };
  };
}
