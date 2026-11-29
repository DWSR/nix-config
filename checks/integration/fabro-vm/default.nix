# Root Fabro VM integration checks: assertion families over the actual
# `nixosConfigurations.fabro-vm` configuration and the personal host's Lima
# mount tags. `mkGuestAssertions` composes every family in the original
# assertion order; `flake.nix` keeps the `fabro-vm-guest-eval` selector, asserts
# the aggregate, and writes the guest facts report. The families live in
# lima.nix, boot.nix, persistence.nix, maintenance.nix, service.nix,
# postgres.nix, litellm.nix, iii.nix, network.nix, projects.nix, opencode.nix,
# and sandbox.nix.
{ pkgs }:
let
  inherit (pkgs) lib;
  litellm = import ./litellm.nix { inherit pkgs; };
  persistence = import ./persistence.nix { inherit pkgs; };
  service = import ./service.nix { inherit pkgs; };
  mkLimaAssertions = import ./lima.nix { inherit pkgs; };
  mkBootAssertions = import ./boot.nix { inherit pkgs; };
  mkMaintenanceAssertions = import ./maintenance.nix { inherit pkgs; };
  mkPostgresAssertions = import ./postgres.nix { inherit pkgs; };
  mkIiiAssertions = import ./iii.nix { inherit pkgs; };
  mkNetworkAssertions = import ./network.nix { inherit pkgs; };
  mkProjectAssertions = import ./projects.nix { inherit pkgs; };
  mkOpencodeAssertions = import ./opencode.nix { inherit pkgs; };
  mkSandboxAssertions = import ./sandbox.nix { inherit pkgs; };
  inherit (litellm) mkLitellmEnvironmentAssertions mkLitellmAssertions;
  inherit (persistence) mkStateShareAssertions mkStateMountAssertions;
  inherit (service) mkServiceAssertions mkSecretsAssertions;
in
{
  inherit
    mkLimaAssertions
    mkBootAssertions
    mkMaintenanceAssertions
    mkPostgresAssertions
    mkIiiAssertions
    mkNetworkAssertions
    mkProjectAssertions
    mkOpencodeAssertions
    mkSandboxAssertions
    mkLitellmEnvironmentAssertions
    mkLitellmAssertions
    mkStateShareAssertions
    mkStateMountAssertions
    mkServiceAssertions
    mkSecretsAssertions
    ;

  # The original check order interleaves family segments (the service segment
  # before the state-share fileSystem entry, the secrets and state-mount
  # segments after it) and two sops-env assertions that have no family file.
  # Compose them exactly, so the first failing assertion is unchanged.
  mkGuestAssertions =
    {
      guest,
      guestPkgs,
      hostMountTags,
      catalog,
    }:
    mkLimaAssertions { inherit guest; }
    ++ [
      (lib.assertMsg (builtins.elem "nix-command" (
        guest.nix.settings.experimental-features or [ ]
      )) "fabro-vm: guest nix must enable the nix-command experimental feature.")
      (lib.assertMsg (builtins.elem "flakes" (
        guest.nix.settings.experimental-features or [ ]
      )) "fabro-vm: guest nix must enable the flakes experimental feature.")
    ]
    ++ mkMaintenanceAssertions { inherit guest; }
    ++ mkServiceAssertions { inherit guest guestPkgs; }
    ++ mkStateShareAssertions { inherit guest hostMountTags; }
    ++ mkSecretsAssertions { inherit guest; }
    ++ mkStateMountAssertions { inherit guest; }
    ++ mkBootAssertions { inherit guest; }
    ++ mkLitellmEnvironmentAssertions { inherit guest; }
    ++ mkPostgresAssertions { inherit guest; }
    ++ mkLitellmAssertions { inherit guest guestPkgs catalog; }
    ++ [
      (lib.assertMsg
        (
          lib.hasInfix ("GITHUB_TOKEN" + "=") guest.sops.templates."fabro-env".content
          && lib.hasInfix guest.sops.placeholder."github-token" guest.sops.templates."fabro-env".content
        )
        "fabro-vm: the fabro env template must export GITHUB_TOKEN from the sops store (the token-strategy GitHub integration)."
      )
      (lib.assertMsg (
        guest.sops.templates."fabro-env".restartUnits == [ "fabro.service" ]
        && guest.sops.templates."litellm-env".restartUnits == [ "litellm.service" ]
      ) "fabro-vm: sops templates must restart their consumers when the rendered values change.")
    ]
    ++ mkIiiAssertions { inherit guest; }
    ++ mkNetworkAssertions { inherit guest; }
    ++ mkProjectAssertions { inherit guest guestPkgs; }
    ++ mkOpencodeAssertions { inherit guest; }
    ++ mkSandboxAssertions { inherit guest; };
}
