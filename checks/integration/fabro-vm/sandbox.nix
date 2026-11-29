# Sandbox image and its guest wiring assertions for the actual Fabro guest
# (nix-built-container-for-default-fabro-environmen spec, task 7.2; design
# "Repository Checks → Implementation Notes"; requirements 6.1, 6.2). Each
# assertion names the missing or misconfigured element, so a regression fails
# evaluation with an actionable message. The function takes the evaluated
# `nixosConfigurations.fabro-vm.config`; `default.nix` composes this family
# last, after the OpenCode web family and before the guest facts report.
{ pkgs }:
{ guest }:
let
  inherit (pkgs) lib;
in
[
  (lib.assertMsg guest.fabro.sandboxImage.enable "fabro-vm: fabro.sandboxImage.enable must be true (the repo-owned sandbox image is the default environment image).")
  (lib.assertMsg (guest.systemd.services ? "fabro-sandbox-image-load")
    "fabro-vm: systemd.services.\"fabro-sandbox-image-load\" must be defined (the sandbox image loader)."
  )
  (lib.assertMsg (
    guest.systemd.services."fabro-sandbox-image-load".serviceConfig.Type == "oneshot"
  ) "fabro-vm: the sandbox image loader must be a oneshot unit.")
  (lib.assertMsg
    (
      let
        execStart = toString guest.systemd.services."fabro-sandbox-image-load".serviceConfig.ExecStart;
        archive = builtins.unsafeDiscardStringContext (toString guest.fabro.sandboxImage.archive);
        digest = builtins.unsafeDiscardStringContext (toString guest.fabro.sandboxImage.digest);
      in
      lib.hasInfix archive execStart && lib.hasInfix digest execStart
    )
    "fabro-vm: the sandbox image loader's ExecStart must embed the archive and digest store paths (so a contents change reloads the image)."
  )
  (lib.assertMsg (builtins.elem "fabro-sandbox-image-load.service" guest.systemd.services.fabro.after) "fabro-vm: fabro.service must start after the sandbox image loader.")
  (lib.assertMsg (builtins.elem "fabro-sandbox-image-load.service" guest.systemd.services.fabro.wants) "fabro-vm: fabro.service must want the sandbox image loader (the image is loaded before Fabro uses it).")
  # The keeper container re-pins the loaded image against the hourly `podman
  # system prune -af --volumes` reaper (autoPrune in maintenance.nix): the image
  # is only referenced transiently while Fabro creates sandbox containers, so
  # without a running reference the reaper deletes it between runs and the next
  # run's docker provider fails pulling `localhost/fabro-sandbox`.
  (lib.assertMsg (guest.systemd.services ? "fabro-sandbox-image-keep")
    "fabro-vm: systemd.services.\"fabro-sandbox-image-keep\" must be defined (the keeper that pins the loaded sandbox image)."
  )
  (lib.assertMsg
    (
      guest.systemd.services."fabro-sandbox-image-keep".serviceConfig.Type == "simple"
      && guest.systemd.services."fabro-sandbox-image-keep".serviceConfig.Restart == "always"
    )
    "fabro-vm: the sandbox image keeper must be a restarting service (a running container pins the image against `podman system prune -a --volumes`)."
  )
  (lib.assertMsg (
    builtins.elem "fabro-sandbox-image-load.service"
      guest.systemd.services."fabro-sandbox-image-keep".after
    &&
      builtins.elem "fabro-sandbox-image-load.service"
        guest.systemd.services."fabro-sandbox-image-keep".requires
  ) "fabro-vm: the sandbox image keeper must start after and require the sandbox image loader.")
  (lib.assertMsg
    (
      let
        execStart = toString guest.systemd.services."fabro-sandbox-image-keep".serviceConfig.ExecStart;
        digest = builtins.unsafeDiscardStringContext (toString guest.fabro.sandboxImage.digest);
      in
      lib.hasInfix digest execStart
    )
    "fabro-vm: the sandbox image keeper's ExecStart must embed the digest store path (so a contents change restarts the keeper on the new digest)."
  )
  (lib.assertMsg (guest.systemd.services ? "fabro-sandbox-env")
    "fabro-vm: systemd.services.\"fabro-sandbox-env\" must be defined (the default-environment reconciler)."
  )
  (lib.assertMsg (
    guest.systemd.services."fabro-sandbox-env".serviceConfig.Type == "oneshot"
  ) "fabro-vm: the default-environment reconciler must be a oneshot unit.")
  (lib.assertMsg
    (
      builtins.elem "fabro.service" guest.systemd.services."fabro-sandbox-env".after
      && builtins.elem "fabro-sandbox-image-load.service" guest.systemd.services."fabro-sandbox-env".after
    )
    "fabro-vm: the default-environment reconciler must start after fabro.service and the sandbox image loader."
  )
  (lib.assertMsg
    (
      builtins.elem "fabro.service" guest.systemd.services."fabro-sandbox-env".requires
      &&
        builtins.elem "fabro-sandbox-image-load.service"
          guest.systemd.services."fabro-sandbox-env".requires
    )
    "fabro-vm: the default-environment reconciler must require fabro.service and the sandbox image loader."
  )
  (lib.assertMsg
    (
      guest.systemd.services."fabro-sandbox-env".serviceConfig.EnvironmentFile
      == guest.sops.templates."fabro-env".path
    )
    "fabro-vm: the default-environment reconciler must consume the sops fabro-env template (FABRO_DEV_TOKEN)."
  )
  (lib.assertMsg
    (
      let
        mounts = guest.virtualisation.containers.containersConf.settings.containers.mounts;
      in
      builtins.elem "type=bind,source=/nix/store,destination=/nix/store,ro" mounts
      && builtins.elem "type=bind,source=/nix/var/nix/daemon-socket,destination=/nix/var/nix/daemon-socket" mounts
      && builtins.elem "type=tmpfs,destination=/tmp" mounts
    )
    "fabro-vm: containers.conf mounts must bind the host /nix/store read-only, the Nix daemon socket, and mount a /tmp tmpfs into every container."
  )
  (lib.assertMsg (lib.hasInfix ''environment.id = "default"'' (builtins.readFile ../../../flakes/fabro-vm/fabro.nix)) "fabro-vm: run.environment.id must be \"default\" (the sandbox image's Fabro environment).")
]
