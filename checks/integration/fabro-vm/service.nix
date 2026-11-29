# Fabro service and sops-secret assertions for the actual Fabro guest. The
# functions take the evaluated `nixosConfigurations.fabro-vm.config` (and the
# flake-level package set for the overlay check); `flake.nix` keeps the
# `fabro-vm-guest-eval` selector and concatenates these segments with the
# remaining legacy assertions in their original order. The service segment is
# asserted before the state-share fileSystems entry; the secrets segment after
# it (see persistence.nix).
{ pkgs }:
let
  inherit (pkgs) lib;
in
{
  mkServiceAssertions =
    { guest, guestPkgs }:
    [
      (lib.assertMsg (builtins.any (p: (p.pname or p.name or "") == "fabro")
        guest.environment.systemPackages
      ) "fabro-vm: environment.systemPackages must contain the fabro package.")
      (lib.assertMsg (builtins.any (p: (p.pname or p.name or "") == "litellm")
        guest.environment.systemPackages
      ) "fabro-vm: environment.systemPackages must contain the litellm package.")
      (lib.assertMsg (
        (guestPkgs.fabro.pname or "") == "fabro"
      ) "fabro-vm: pkgs.fabro must resolve through the repo's fabro overlay.")
      (lib.assertMsg guest.services.litellm.enable "fabro-vm: services.litellm must be enabled (the loopback LLM gateway).")
      (lib.assertMsg (guest.systemd.services ? fabro) "fabro-vm: systemd.services.fabro must be defined.")
      (lib.assertMsg (builtins.elem "litellm.service" guest.systemd.services.fabro.requires) "fabro-vm: systemd.services.fabro must require litellm.service.")
      (lib.assertMsg (builtins.elem "podman.socket" guest.systemd.services.fabro.requires) "fabro-vm: systemd.services.fabro must require podman.socket.")
      (lib.assertMsg (builtins.elem "litellm.service" guest.systemd.services.fabro.after) "fabro-vm: systemd.services.fabro must start after litellm.service.")
      (lib.assertMsg (builtins.elem "podman.socket" guest.systemd.services.fabro.after) "fabro-vm: systemd.services.fabro must start after podman.socket.")
      (lib.assertMsg (builtins.elem "podman" guest.systemd.services.fabro.serviceConfig.SupplementaryGroups) "fabro-vm: the fabro service must hold the podman group (Docker-compatible socket access).")
      # Host hooks (`[[run.hooks]]` with `sandbox = false`) are
      # spawned by the server as `sh -c` against the unit PATH;
      # without a shell package every hook dies at spawn with
      # ENOENT and silently no-ops (non-blocking).
      (lib.assertMsg (builtins.any (p: (p.pname or p.name or "") == "bash-interactive")
        guest.systemd.services.fabro.path
      ) "fabro-vm: the fabro service PATH must contain bashInteractive (the `sh` host hooks spawn).")
    ];

  mkSecretsAssertions =
    { guest }:
    [
      (lib.assertMsg (
        guest.sops.age.keyFile == "/var/lib/sops-nix/key.txt"
      ) "fabro-vm: sops.age.keyFile must point at the guest's age key.")
      (lib.assertMsg
        (
          builtins.hasAttr "fabro-session-secret" guest.sops.secrets
          && builtins.hasAttr "fabro-dev-token" guest.sops.secrets
          && builtins.hasAttr "litellm-master-key" guest.sops.secrets
          && builtins.hasAttr "github-token" guest.sops.secrets
        )
        "fabro-vm: sops.secrets must declare the fabro auth pair, the litellm master key, and the host GitHub PAT."
      )
      (lib.assertMsg (builtins.all (k: guest.sops.secrets ? "${k}") (
        builtins.attrNames guest.fabro.onePasswordSecrets
      )) "fabro-vm: every fabro.onePasswordSecrets manifest key must be declared in sops.secrets.")
      (lib.assertMsg (
        guest.systemd.services.fabro.serviceConfig.EnvironmentFile == guest.sops.templates."fabro-env".path
      ) "fabro-vm: the fabro service must consume the sops-rendered env file.")
      (lib.assertMsg (
        !(guest.systemd.services.fabro.serviceConfig.DynamicUser or false)
        && (guest.systemd.services.fabro.serviceConfig.User or "") == "brandonmcnama"
      ) "fabro-vm: the fabro service must run as the Lima cidata user (the state share's VZ identity).")
    ];
}
