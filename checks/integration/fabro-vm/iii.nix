# `iii` engine and supervisor assertions for the actual Fabro guest: the
# installed engine package, the supervised unit's identity, state, restart and
# hardening fields, the notify/watchdog supervisor contract, and the rendered
# loopback engine configuration. The function takes the evaluated
# `nixosConfigurations.fabro-vm.config`; `flake.nix` keeps the
# `fabro-vm-guest-eval` selector and composes this family before the Tailscale
# network family and the remaining legacy assertions, preserving the original
# assertion order. The console and project families stay inline until their
# slices extract them.
{ pkgs }:
{ guest }:
let
  inherit (pkgs) lib;
  # Evaluated (not rendered) engine configuration for the task 4.5
  # assertions below: the values come from the guest module evaluation, so
  # the check never reads the generated YAML derivation.
  iiiConfigWorkers = guest.fabro.iii.config.workers or [ ];
  iiiConfigWorker = builtins.head iiiConfigWorkers;
  iiiConfigSerialized = builtins.toJSON guest.fabro.iii.config;
  iiiConfigNameCount =
    builtins.length (
      builtins.filter builtins.isString (builtins.split "iii-worker-manager" iiiConfigSerialized)
    )
    - 1;
in
[
  # iii engine (spec `iii-engine-on-the-fabro-host`, tasks 4.4, 6.2, 6.3;
  # design C3 "Unit field contract" and C5 "Guest assertions"; requirements
  # 4.1–4.19, 7.6–7.8, 7.16–7.18). Each assertion reads the evaluated guest
  # configuration only: no `builtins.readFile` of the rendered config and no
  # image build. Every message starts with `fabro-vm:` and names the missing
  # unit or field so a regression fails evaluation with the element.
  (lib.assertMsg
    (builtins.any (p: (p.pname or p.name or "") == "iii") guest.environment.systemPackages)
    "fabro-vm: environment.systemPackages must contain the iii engine package (pname \"iii\", requirement 4.1)."
  )
  (lib.assertMsg (
    guest.systemd.services ? iii
  ) "fabro-vm: systemd.services.iii must be defined (the supervised engine unit, requirement 4.2).")
  (lib.assertMsg (builtins.elem "multi-user.target" guest.systemd.services.iii.wantedBy) "fabro-vm: iii.service must be wantedBy multi-user.target (enabled across reboots, requirement 4.5).")
  (lib.assertMsg
    (
      (guest.systemd.services.iii.serviceConfig.DynamicUser or false)
      && !(guest.systemd.services.iii.serviceConfig ? User)
      && !(guest.systemd.services.iii.serviceConfig ? Group)
    )
    "fabro-vm: iii.service must run as a DynamicUser with no static User or Group (requirements 4.7–4.8)."
  )
  (lib.assertMsg
    (
      builtins.elem "iii" (guest.systemd.services.iii.serviceConfig.StateDirectory or [ ])
      && (guest.systemd.services.iii.serviceConfig.WorkingDirectory or "") == "/var/lib/iii"
      && builtins.elem "HOME=/var/lib/iii" (guest.systemd.services.iii.serviceConfig.Environment or [ ])
      && builtins.elem "III_TELEMETRY_ENABLED=false" (
        guest.systemd.services.iii.serviceConfig.Environment or [ ]
      )
    )
    "fabro-vm: iii.service must keep state in /var/lib/iii (StateDirectory \"iii\", WorkingDirectory /var/lib/iii, Environment HOME=/var/lib/iii and III_TELEMETRY_ENABLED=false); requirements 4.10–4.11."
  )
  (lib.assertMsg
    (
      (guest.systemd.services.iii.serviceConfig.Restart or "") == "always"
      && (guest.systemd.services.iii.serviceConfig.RestartSec or null) == 2
    )
    "fabro-vm: iii.service must restart on unexpected exit (Restart \"always\" and RestartSec 2, requirement 4.6)."
  )
  (lib.assertMsg
    (
      (guest.systemd.services.iii.unitConfig.StartLimitIntervalSec or null) == 120
      && (guest.systemd.services.iii.unitConfig.StartLimitBurst or null) == 5
    )
    "fabro-vm: iii.service must bound its start limit (StartLimitIntervalSec 120, StartLimitBurst 5) so a permanently broken start reaches failed instead of restarting forever at the RestartSec=2 boundary (requirement 4.14)."
  )
  (lib.assertMsg
    (
      (guest.systemd.services.iii.serviceConfig.NoNewPrivileges or false)
      && (guest.systemd.services.iii.serviceConfig.PrivateTmp or false)
      && (guest.systemd.services.iii.serviceConfig.ProtectSystem or "") == "strict"
      && (guest.systemd.services.iii.serviceConfig.ProtectHome or false)
      &&
        (guest.systemd.services.iii.serviceConfig.RestrictAddressFamilies or [ ]) == [
          "AF_UNIX"
          "AF_INET"
          "AF_INET6"
        ]
      && (guest.systemd.services.iii.serviceConfig.ReadWritePaths or [ ]) == [ "/var/lib/iii" ]
    )
    "fabro-vm: iii.service must carry the C3 hardening (NoNewPrivileges, PrivateTmp, ProtectSystem=strict, ProtectHome, RestrictAddressFamilies AF_UNIX/AF_INET/AF_INET6, ReadWritePaths=/var/lib/iii)."
  )
  # Notify/watchdog supervisor contract (requirements 4.15–4.19, 7.16–7.18).
  # Each field is a separate assertion so a dropped field fails with its own
  # name; the timeouts are derived from the module options (start/stop are
  # twice the readiness/stop options so the supervisor's own timeouts win).
  (lib.assertMsg (
    (guest.systemd.services.iii.serviceConfig.Type or "") == "notify"
  ) "fabro-vm: iii.service Type must be \"notify\" (readiness is explicit; requirement 4.16).")
  (lib.assertMsg ((guest.systemd.services.iii.serviceConfig.NotifyAccess or "") == "main")
    "fabro-vm: iii.service NotifyAccess must be \"main\" so only the supervisor notifies (requirements 4.15–4.16)."
  )
  (lib.assertMsg
    (
      (guest.systemd.services.iii.serviceConfig.WatchdogSec or null)
      == toString guest.fabro.iii.watchdogSec
    )
    "fabro-vm: iii.service WatchdogSec must equal fabro.iii.watchdogSec (${toString guest.fabro.iii.watchdogSec}s; requirements 4.16, 4.18)."
  )
  (lib.assertMsg
    (
      (guest.systemd.services.iii.serviceConfig.TimeoutStartSec or null)
      == toString (guest.fabro.iii.readinessTimeoutSec * 2)
    )
    "fabro-vm: iii.service TimeoutStartSec must be twice fabro.iii.readinessTimeoutSec (${
      toString (guest.fabro.iii.readinessTimeoutSec * 2)
    }s) so the supervisor's readiness timeout is the one that fails the start (requirement 4.14)."
  )
  (lib.assertMsg
    (
      (guest.systemd.services.iii.serviceConfig.TimeoutStopSec or null)
      == toString (guest.fabro.iii.stopTimeoutSec * 2)
    )
    "fabro-vm: iii.service TimeoutStopSec must be twice fabro.iii.stopTimeoutSec (${
      toString (guest.fabro.iii.stopTimeoutSec * 2)
    }s) so the supervisor's SIGTERM→SIGKILL escalation completes (requirement 4.19)."
  )
  (lib.assertMsg (!(guest.systemd.services.iii.serviceConfig ? NotifySocket))
    "fabro-vm: iii.service must not configure a NotifySocket; sd-notify uses systemd's default filesystem notify socket (requirement 7.18)."
  )
  (lib.assertMsg ((guest.fabro.iii.supervisorPackage.pname or "") == "iii-supervisor")
    "fabro-vm: fabro.iii.supervisorPackage must be the local iii-supervisor package (pname \"iii-supervisor\"; requirements 4.15, 7.16)."
  )
  (lib.assertMsg
    (
      (guest.systemd.services.iii.serviceConfig.ProtectProc or "default") != "invisible"
      && (guest.systemd.services.iii.serviceConfig.ProcSubset or "all") != "pid"
    )
    "fabro-vm: iii.service must keep ProtectProc and ProcSubset at their defaults so the readiness gate can read /proc/<child>/fd and /proc/net/tcp{,6} (design C3 implementation notes)."
  )
  (lib.assertMsg
    (
      let
        configFile = builtins.unsafeDiscardStringContext (toString guest.fabro.iii.configFile);
        expectedExecStart = lib.escapeShellArgs [
          (lib.getExe guest.fabro.iii.supervisorPackage)
          "--listen"
          "${guest.fabro.iii.host}:${toString guest.fabro.iii.port}"
          "--ready-timeout"
          (toString guest.fabro.iii.readinessTimeoutSec)
          "--stop-timeout"
          (toString guest.fabro.iii.stopTimeoutSec)
          "--"
          (lib.getExe guest.fabro.iii.package)
          "--config"
          configFile
          "--no-update-check"
        ];
      in
      guest.systemd.services.iii.serviceConfig.ExecStart == expectedExecStart
    )
    "fabro-vm: iii.service ExecStart must run the supervisor with `--listen <host>:<port>`, the readiness and stop timeouts, then the `iii` engine with `--config <fabro.iii.configFile>` and `--no-update-check` (requirements 4.4, 4.9, 4.12, 4.15, 4.17)."
  )
  (lib.assertMsg (lib.hasPrefix "/nix/store/" (builtins.unsafeDiscardStringContext (toString guest.fabro.iii.configFile))) "fabro-vm: fabro.iii.configFile must be a /nix/store path (the unit reads its engine configuration from a read-only store path, requirements 4.9 and 7.8).")
  (lib.assertMsg (!(guest.systemd.services.iii.serviceConfig ? EnvironmentFile))
    "fabro-vm: iii.service must not declare an EnvironmentFile (the unit carries no secret material)."
  )
  # Rendered engine configuration (spec `iii-engine-on-the-fabro-host`, task
  # 4.5; design C3 "Rendered configuration" and C5 "Guest assertions";
  # requirements 5.1, 5.3–5.7, 7.9–7.11). Reads the evaluated
  # `fabro.iii.config` value only — never the rendered YAML — so the check
  # stays pure and needs no Linux builder.
  (lib.assertMsg (builtins.length iiiConfigWorkers == 1)
    "fabro-vm: fabro.iii.config.workers must declare exactly one engine-lifecycle entry (iii-worker-manager, no project worker), got ${toString (builtins.length iiiConfigWorkers)} entries (requirements 5.1, 5.7, 7.9)."
  )
  (lib.assertMsg ((iiiConfigWorker.name or "") == "iii-worker-manager")
    "fabro-vm: fabro.iii.config.workers[0].name must be \"iii-worker-manager\", got \"${
      toString (iiiConfigWorker.name or null)
    }\" (requirements 5.1, 5.7)."
  )
  (lib.assertMsg ((iiiConfigWorker.config.host or "") == "127.0.0.1")
    "fabro-vm: fabro.iii.config.workers[0].config.host must be the loopback address \"127.0.0.1\", got \"${
      toString (iiiConfigWorker.config.host or null)
    }\" (requirements 5.3–5.5, 7.10)."
  )
  (lib.assertMsg ((iiiConfigWorker.config.port or null) == 49134)
    "fabro-vm: fabro.iii.config.workers[0].config.port must be 49134, got ${
      toString (iiiConfigWorker.config.port or null)
    } (requirements 5.3–5.4, 7.10)."
  )
  (lib.assertMsg (builtins.attrNames guest.fabro.iii.config == [ "workers" ])
    "fabro-vm: fabro.iii.config must declare only the `workers` key (no iii-stream, http-functions, sandbox, or module entry), got [ ${lib.concatStringsSep " " (builtins.attrNames guest.fabro.iii.config)} ] (requirements 5.1, 5.6–5.7)."
  )
  (lib.assertMsg (iiiConfigNameCount == 1)
    "fabro-vm: the serialized fabro.iii.config must name iii-worker-manager exactly once (no added project worker), got ${toString iiiConfigNameCount} occurrences (requirements 5.1, 7.9)."
  )
  (lib.assertMsg (
    !(lib.hasInfix "0.0.0.0" iiiConfigSerialized)
  ) "fabro-vm: the serialized fabro.iii.config must not bind 0.0.0.0 (requirement 5.5).")
  (lib.assertMsg (!(lib.hasInfix ".ts.net" iiiConfigSerialized))
    "fabro-vm: the serialized fabro.iii.config must not bind a tailnet (.ts.net) address (requirements 5.4–5.5, 7.11)."
  )
  (lib.assertMsg (!(lib.hasInfix "3112" iiiConfigSerialized))
    "fabro-vm: the serialized fabro.iii.config must not reference a non-engine port (3112) (requirements 5.4, 7.10)."
  )
]
