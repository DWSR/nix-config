# Store and container-store maintenance assertions for the actual Fabro guest:
# the generated nix-gc/nix-optimise timers and the podman prune oneshot+timer,
# including the engine enablement and flags those generated units depend on.
# `flake.nix` keeps the `fabro-vm-guest-eval` selector and concatenates this
# family with the remaining legacy assertions in its original order.
{ pkgs }:
{ guest }:
let
  inherit (pkgs) lib;
in
[
  # Store maintenance (nixpkgs' nix-gc / nix-optimise modules): daily reaping
  # with the repo's shared --delete-older-than 7d retention, plus the optimiser.
  (lib.assertMsg
    (
      guest.nix.gc.automatic
      && guest.nix.gc.dates == [ "daily" ]
      && guest.nix.gc.options == "--delete-older-than 7d"
      && guest.nix.optimise.automatic
      && guest.nix.optimise.dates == [ "daily" ]
    )
    "fabro-vm: nix.gc must run daily with --delete-older-than 7d and nix.optimise must be enabled daily."
  )
  (lib.assertMsg (
    guest.systemd.timers ? nix-gc
    && guest.systemd.timers ? nix-optimise
    && builtins.elem "daily" guest.systemd.timers.nix-gc.timerConfig.OnCalendar
    && builtins.elem "daily" guest.systemd.timers.nix-optimise.timerConfig.OnCalendar
    && guest.systemd.timers.nix-gc.timerConfig.Persistent
    && guest.systemd.timers.nix-optimise.timerConfig.Persistent
  ) "fabro-vm: the generated nix-gc and nix-optimise timers must fire daily and persist missed runs.")
  (lib.assertMsg
    (
      guest.systemd.services ? nix-gc
      && guest.systemd.services.nix-gc.serviceConfig.Type == "oneshot"
      && lib.hasInfix "--delete-older-than 7d" guest.systemd.services.nix-gc.script
      && lib.hasInfix "--optimise" guest.systemd.services.nix-optimise.serviceConfig.ExecStart
    )
    "fabro-vm: nix-gc must collect with --delete-older-than 7d and nix-optimise must run nix-store --optimise."
  )
  (lib.assertMsg guest.virtualisation.podman.enable "fabro-vm: virtualisation.podman must be enabled (the container engine behind the docker sandbox provider).")
  (lib.assertMsg guest.virtualisation.podman.dockerSocket.enable "fabro-vm: virtualisation.podman.dockerSocket must be enabled (fabro reaches the API via /run/docker.sock).")
  # The store reaper (virtualisation.podman.autoPrune): fabro runs leak
  # containers/images/volumes into the rootful store, so the generated
  # podman-prune oneshot+timer must stay enabled and hourly; a dropped `-a`
  # silently degrades it to dangling-only, and a dropped `--volumes` leaves
  # per-run volumes to accumulate.
  (lib.assertMsg
    (
      guest.virtualisation.podman.autoPrune.enable
      && guest.virtualisation.podman.autoPrune.dates == "hourly"
      &&
        guest.virtualisation.podman.autoPrune.flags == [
          "-a"
          "--volumes"
        ]
    )
    "fabro-vm: virtualisation.podman.autoPrune must be enabled hourly with the -a --volumes flags (leftover sandbox containers/images/volumes fill the guest disk)."
  )
  (lib.assertMsg
    (
      guest.systemd.services ? podman-prune
      && guest.systemd.services.podman-prune.serviceConfig.Type == "oneshot"
      && lib.hasInfix "\"system\" \"prune\" \"-f\" \"-a\" \"--volumes\"" guest.systemd.services.podman-prune.serviceConfig.ExecStart
    )
    "fabro-vm: the generated podman-prune service must be a oneshot running `podman system prune -f -a --volumes`."
  )
  (lib.assertMsg
    (
      guest.systemd.timers ? podman-prune
      && guest.systemd.timers.podman-prune.timerConfig.OnCalendar == [ "hourly" ]
      && guest.systemd.timers.podman-prune.timerConfig.Persistent
      && builtins.elem "timers.target" guest.systemd.timers.podman-prune.wantedBy
    )
    "fabro-vm: the generated podman-prune timer must fire hourly (persistent, enabled via timers.target)."
  )
]
