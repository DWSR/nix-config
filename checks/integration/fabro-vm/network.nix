# Tailscale registration, Serve exposure, and reconcile assertions for the
# actual Fabro guest: the sops-backed ephemeral tag:fabro registration, the
# boot oneshot that re-applies the five Serve handlers, and the two-minute
# reconcile timer. The function takes the evaluated
# `nixosConfigurations.fabro-vm.config`; `default.nix` composes this family
# after the `iii` engine family and before the project, OpenCode, and sandbox
# families, preserving the original assertion order, and `flake.nix` keeps the
# `fabro-vm-guest-eval` selector.
{ pkgs }:
{ guest }:
let
  inherit (pkgs) lib;
  serveExecStart = guest.systemd.services.tailscale-serve.serviceConfig.ExecStart or [ ];
  serveText = builtins.concatStringsSep " " serveExecStart;
  serveEnginePortCount =
    builtins.length (builtins.filter builtins.isString (builtins.split "49134" serveText)) - 1;
  serveConsolePortCount =
    builtins.length (builtins.filter builtins.isString (builtins.split "3113" serveText)) - 1;
  reconcileUnit = guest.systemd.services.tailscale-reconcile or { };
  reconcileTimer = guest.systemd.timers.tailscale-reconcile or { };
  reconcileExec = toString ((reconcileUnit.serviceConfig or { }).ExecStart or "");
  reconcileTimerConfig = reconcileTimer.timerConfig or { };
in
[
  (lib.assertMsg guest.services.tailscale.enable "fabro-vm: services.tailscale must be enabled (tailnet node + service host).")
  (lib.assertMsg (
    builtins.hasAttr "tailscale-oauth-secret" guest.sops.secrets
    && guest.services.tailscale.authKeyFile == guest.sops.secrets."tailscale-oauth-secret".path
  ) "fabro-vm: the tailscale auth key must come from the sops store (tailscale-oauth-secret).")
  (lib.assertMsg ((guest.services.tailscale.authKeyParameters.ephemeral or false) == true)
    "fabro-vm: tailscale must register the guest as an ephemeral node (a disconnected guest must not leave a stale tailnet record)."
  )
  (lib.assertMsg (
    guest.services.tailscale.extraUpFlags == [ "--advertise-tags=tag:fabro" ]
  ) "fabro-vm: tailscale must register the guest as tag:fabro (the OAuth client's granted tag).")
  (lib.assertMsg (
    builtins.elem "tailscaled-autoconnect.service" guest.systemd.services.tailscale-serve.after
    && builtins.elem "tailscaled-autoconnect.service" guest.systemd.services.tailscale-serve.requires
  ) "fabro-vm: tailscale-serve must run after tailscaled registration completes.")
  (lib.assertMsg
    (
      (guest.systemd.services.tailscale-serve.serviceConfig.Type or "") == "oneshot"
      && builtins.elem "multi-user.target" guest.systemd.services.tailscale-serve.wantedBy
    )
    "fabro-vm: tailscale-serve must stay a boot-enabled oneshot so the five handlers re-apply and converge on every boot (requirement 6.3)."
  )
  (lib.assertMsg (builtins.length serveExecStart == 5)
    "fabro-vm: tailscale-serve ExecStart must carry five serve entries (svc:fabro, svc:litellm, svc:opencode, svc:iii, then svc:iii-console), got ${toString (builtins.length serveExecStart)} (requirements 6.1, 6.4, 7.13)."
  )
  (lib.assertMsg (lib.hasInfix "--service=svc:fabro --https=443 http://127.0.0.1:32276" serveText) "fabro-vm: tailscale-serve must keep the svc:fabro handler verbatim (--service=svc:fabro --https=443 http://127.0.0.1:32276; requirement 6.4).")
  (lib.assertMsg (lib.hasInfix "--service=svc:litellm --https=443 http://127.0.0.1:4000" serveText) "fabro-vm: tailscale-serve must keep the svc:litellm handler verbatim (--service=svc:litellm --https=443 http://127.0.0.1:4000; requirement 6.4).")
  (lib.assertMsg (lib.hasInfix "--service=svc:opencode --https=443 http://127.0.0.1:4096" serveText) "fabro-vm: tailscale-serve must keep the svc:opencode handler verbatim (--service=svc:opencode --https=443 http://127.0.0.1:4096; requirement 6.4).")
  (lib.assertMsg (lib.hasInfix "--service=svc:iii --https=443 http://127.0.0.1:49134" serveText) "fabro-vm: tailscale-serve must advertise the svc:iii handler at --https=443 http://127.0.0.1:49134 (requirements 6.1, 6.2, 6.8, 7.12).")
  (lib.assertMsg (lib.hasInfix "--service=svc:iii-console --https=443 http://127.0.0.1:3113" serveText) "fabro-vm: tailscale-serve must advertise the svc:iii-console handler at --https=443 http://127.0.0.1:3113.")
  (lib.assertMsg (lib.hasInfix "--service=svc:iii-console" (lib.last serveExecStart)) "fabro-vm: the svc:iii-console serve entry must be the last tailscale-serve ExecStart entry, after svc:fabro, svc:litellm, svc:opencode, and svc:iii.")
  (lib.assertMsg (serveEnginePortCount == 1)
    "fabro-vm: tailscale-serve ExecStart must reference port 49134 exactly once (the svc:iii handler), got ${toString serveEnginePortCount} (requirements 6.1, 6.8, 7.12)."
  )
  (lib.assertMsg (serveConsolePortCount == 1)
    "fabro-vm: tailscale-serve ExecStart must reference port 3113 exactly once (the svc:iii-console handler), got ${toString serveConsolePortCount}."
  )
  (lib.assertMsg
    (guest.systemd.services ? tailscale-reconcile && guest.systemd.timers ? tailscale-reconcile)
    "fabro-vm: tailscale-reconcile must define both the oneshot service and its timer (the ephemeral node can be reaped while the guest stays up)."
  )
  (lib.assertMsg
    (
      (reconcileUnit.serviceConfig.Type or "") == "oneshot"
      && builtins.elem "tailscaled.service" (reconcileUnit.after or [ ])
      && builtins.elem "tailscaled.service" (reconcileUnit.wants or [ ])
    )
    "fabro-vm: tailscale-reconcile.service must be a oneshot that starts after and wants tailscaled.service."
  )
  (lib.assertMsg (lib.hasInfix "fabro-tailscale-reconcile" reconcileExec) "fabro-vm: tailscale-reconcile.service must run the fabro-tailscale-reconcile script.")
  (lib.assertMsg (
    lib.hasInfix "--auth-key-file ${guest.sops.secrets."tailscale-oauth-secret".path}" reconcileExec
    && lib.hasInfix "--tag tag:fabro" reconcileExec
  ) "fabro-vm: tailscale-reconcile.service must re-register with the sops OAuth key and tag:fabro.")
  (lib.assertMsg (
    (reconcileTimerConfig.Unit or "") == "tailscale-reconcile.service"
    && (reconcileTimerConfig.OnBootSec or "") == "2min"
    && (reconcileTimerConfig.OnUnitInactiveSec or "") == "2min"
    && (reconcileTimerConfig.AccuracySec or "") == "30s"
    && builtins.elem "timers.target" (reconcileTimer.wantedBy or [ ])
  ) "fabro-vm: tailscale-reconcile.timer must run at boot and every two minutes from timers.target.")
]
