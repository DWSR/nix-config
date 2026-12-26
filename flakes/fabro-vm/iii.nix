# Loopback-only iii engine: local workers use the trusted listener on 49134.
# Hosts can add a separate RBAC listener for remote workers without changing
# the endpoint used by Compose or the auth worker.
#
# `iii.service` supervises one engine process from the store binary
# (`lib.getExe config.iii.engine.package`, i.e. `pkgs.iii`) under the local
# `iii-supervisor`: the supervisor is the unit's main process, preflight-binds
# each configured endpoint, spawns the engine as its child, and only reports
# readiness after the child owns all configured listeners. It sends watchdog
# keep-alives and forwards SIGTERM with a bounded SIGKILL escalation. It runs as
# a DynamicUser: no static account, no secret, and no `EnvironmentFile`. The
# configuration is a read-only store path passed via `--config`, so a rendered
# change alters `ExecStart` and `switch-to-configuration` restarts the unit on
# the new config. Runtime state lives in the systemd state directory
# `/var/lib/iii` (never on the `/var/lib/fabro` Lima share), which survives
# service restarts, reboots, and switches. `--no-update-check` disables the
# engine's update and advisory checks and `III_TELEMETRY_ENABLED=false` its
# telemetry. The token is only loaded into the separate auth worker.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.iii.engine;

  # The unit's main process: a repository-owned Rust supervisor that owns the
  # readiness gate, the systemd watchdog, and signal forwarding, and spawns the
  # engine as its direct child.
  supervisorPackage = pkgs.rustPlatform.buildRustPackage {
    pname = "iii-supervisor";
    version = "0.1.0";
    src = lib.cleanSource ./iii-supervisor;
    cargoLock.lockFile = ./iii-supervisor/Cargo.lock;
    meta = {
      description = "Readiness-gated systemd supervisor for the iii engine";
      mainProgram = "iii-supervisor";
    };
  };

  remoteEnabled = cfg.remote.tokenFile != null;
  remoteAuthPackage = pkgs.rustPlatform.buildRustPackage {
    pname = "iii-remote-auth";
    version = "0.1.0";
    src = lib.cleanSource ./iii-remote-auth;
    cargoLock.lockFile = ./iii-remote-auth/Cargo.lock;
    meta.mainProgram = "iii-remote-auth";
  };
  defaultConfig = {
    workers = [
      {
        name = "iii-worker-manager";
        config = {
          inherit (cfg) host port;
        };
      }
    ]
    ++ lib.optional remoteEnabled {
      name = "iii-worker-manager";
      config = {
        host = "127.0.0.1";
        inherit (cfg.remote) port;
        rbac = {
          auth_function_id = "remote-auth::authorize";
          on_observer_registration_function_id = "remote-auth::deny-observer";
          expose_functions = cfg.remote.exposeFunctions;
        };
      };
    };
  };

  configFormat = pkgs.formats.yaml { };
in
{
  options.iii.engine = {
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.iii;
      description = ''
        Pinned iii engine package rendered by this configuration and executed
        as the child of the guest's `iii-supervisor`.
      '';
    };

    supervisorPackage = lib.mkOption {
      type = lib.types.package;
      readOnly = true;
      default = supervisorPackage;
      description = ''
        Read-only local `iii-supervisor` package built from
        `flakes/fabro-vm/iii-supervisor/`. It is the main process of
        `iii.service` and spawns {option}`iii.engine.package`.
      '';
    };

    watchdogSec = lib.mkOption {
      type = lib.types.ints.positive;
      default = 30;
      description = ''
        systemd `WatchdogSec` interval. The supervisor sends `WATCHDOG=1` at
        half this interval while the engine child runs; a missed deadline makes
        systemd restart the unit.
      '';
    };

    readinessTimeoutSec = lib.mkOption {
      type = lib.types.ints.positive;
      default = 15;
      description = ''
        Seconds the supervisor waits for the engine child to own all configured
        listeners before it kills the child and fails the start.
      '';
    };

    stopTimeoutSec = lib.mkOption {
      type = lib.types.ints.positive;
      default = 10;
      description = ''
        Seconds the supervisor waits after forwarding SIGTERM before it sends
        SIGKILL to the engine child.
      '';
    };

    host = lib.mkOption {
      type = lib.types.str;
      default = "127.0.0.1";
      description = ''
        Loopback address of the trusted worker manager for local workers.
      '';
    };

    port = lib.mkOption {
      type = lib.types.port;
      default = 49134;
      description = ''
        TCP port the worker manager binds on {option}`iii.engine.host`.
      '';
    };

    remote.port = lib.mkOption {
      type = lib.types.port;
      default = 49135;
      description = "Loopback port of the authenticated worker listener.";
    };

    remote.exposeFunctions = lib.mkOption {
      type = lib.types.listOf (
        lib.types.submodule {
          options = {
            match = lib.mkOption { type = lib.types.str; };
            namespace = lib.mkOption { type = lib.types.str; };
          };
        }
      );
      default = [ ];
      description = "Explicit namespace and function grants for authenticated remote workers.";
    };

    remote.tokenFile = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Runtime file with the remote worker bearer token, or null to disable the remote listener.";
    };

    config = lib.mkOption {
      type = lib.types.attrs;
      readOnly = true;
      default = defaultConfig;
      description = ''
        Read-only rendered engine configuration. It declares the trusted
        listener and, if configured, the authenticated remote listener.
      '';
    };

    configFile = lib.mkOption {
      type = lib.types.path;
      readOnly = true;
      default = configFormat.generate "iii-config.yaml" cfg.config;
      description = ''
        Read-only Nix store path of the YAML rendered from
        {option}`iii.engine.config`.
      '';
    };
  };

  config = {
    assertions = lib.optional remoteEnabled {
      assertion = cfg.remote.port != cfg.port;
      message = "The authenticated iii listener must use a different port from the trusted listener.";
    };

    systemd.services.iii-remote-auth = lib.mkIf remoteEnabled {
      description = "Authorize remote iii workers";
      wantedBy = [ "multi-user.target" ];
      after = [ "iii.service" ];
      requires = [ "iii.service" ];
      partOf = [ "iii.service" ];
      unitConfig.ConditionPathExists = cfg.remote.tokenFile;
      environment = {
        III_URL = "ws://${cfg.host}:${toString cfg.port}";
        III_REMOTE_NAMESPACES = builtins.toJSON (
          lib.genAttrs ([ "default" ] ++ map (grant: grant.namespace) cfg.remote.exposeFunctions) (_: [ ])
        );
      };
      serviceConfig = {
        ExecStart = lib.getExe remoteAuthPackage;
        LoadCredential = "token:${cfg.remote.tokenFile}";
        DynamicUser = true;
        NoNewPrivileges = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        Restart = "on-failure";
        RestartSec = 2;
      };
    };

    # One supervised engine process: the supervisor named by
    # `iii.engine.supervisorPackage` is the unit's main process; it receives the
    # loopback listen addresses and timeouts, then spawns the store engine
    # named by `iii.engine.package` (`lib.getExe` reads
    # `meta.mainProgram = "iii"`) with the read-only rendered config. No
    # dependency on the tailnet: before registration the engine is reachable on
    # loopback only.
    systemd.services.iii = {
      description = "iii engine (loopback-only, readiness-gated by iii-supervisor)";
      wantedBy = [ "multi-user.target" ];
      # A bounded start limit is explicit: with the required RestartSec=2 the
      # default 5-starts-per-10s window sits exactly at the restart rate and
      # resets instead of tripping, so a permanently broken start would retry
      # forever instead of reaching `failed`. The wider window keeps
      # Restart=always for transient exits while still ending a permanently
      # broken unit in `failed` with the error in the journal.
      unitConfig.StartLimitIntervalSec = 120;
      unitConfig.StartLimitBurst = 5;
      serviceConfig = {
        # Readiness is explicit: only the supervisor may notify, and it sends
        # READY=1 after the engine child owns its loopback listeners. The finite
        # watchdog and start/stop timeouts bound a hung start, a dead
        # supervisor, and a slow child shutdown.
        Type = "notify";
        NotifyAccess = "main";
        WatchdogSec = toString cfg.watchdogSec;
        TimeoutStartSec = toString (cfg.readinessTimeoutSec * 2);
        TimeoutStopSec = toString (cfg.stopTimeoutSec * 2);

        ExecStart = lib.escapeShellArgs (
          [
            (lib.getExe cfg.supervisorPackage)
            "--listen"
            "${cfg.host}:${toString cfg.port}"
          ]
          ++ lib.optionals remoteEnabled [
            "--listen"
            "127.0.0.1:${toString cfg.remote.port}"
          ]
          ++ [
            "--ready-timeout"
            (toString cfg.readinessTimeoutSec)
            "--stop-timeout"
            (toString cfg.stopTimeoutSec)
            "--"
            (lib.getExe cfg.package)
            "--config"
            (toString cfg.configFile)
            "--no-update-check"
          ]
        );

        # Dynamic identity: no static account is declared anywhere, and the
        # state directory is the only writable path systemd creates for it.
        DynamicUser = true;
        StateDirectory = [ "iii" ];
        WorkingDirectory = "/var/lib/iii";

        # A DynamicUser gets no $HOME from systemd; the engine writes its
        # runtime state under the same state directory. Telemetry is off.
        Environment = [
          "HOME=/var/lib/iii"
          "III_TELEMETRY_ENABLED=false"
        ];

        # Restart on any unexpected exit; the explicit start limit above still
        # ends a permanently broken unit in `failed` with the error in the
        # journal.
        Restart = "always";
        RestartSec = 2;

        # Hardening in the fabro-service style. StateDirectory already
        # implies the state-dir write path; ReadWritePaths is kept explicit
        # for legibility.
        NoNewPrivileges = true;
        PrivateTmp = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        RestrictAddressFamilies = [
          "AF_UNIX"
          "AF_INET"
          "AF_INET6"
        ];
        ReadWritePaths = [ "/var/lib/iii" ];
      };
    };
  };
}
