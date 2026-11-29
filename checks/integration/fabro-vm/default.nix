# Root Fabro VM integration checks: assertion families over the actual
# `nixosConfigurations.fabro-vm` configuration and the personal host's Lima
# mount tags. `flake.nix` keeps the `fabro-vm-guest-eval` selector and
# concatenates the families with the remaining legacy assertions in their
# original order. Later slices add the `iii`, project, and sandbox families
# here.
{ pkgs }:
let
  litellm = import ./litellm.nix { inherit pkgs; };
  persistence = import ./persistence.nix { inherit pkgs; };
  service = import ./service.nix { inherit pkgs; };
in
{
  mkLimaAssertions = import ./lima.nix { inherit pkgs; };
  mkBootAssertions = import ./boot.nix { inherit pkgs; };
  inherit (litellm) mkLitellmEnvironmentAssertions mkLitellmAssertions;
  inherit (persistence) mkStateShareAssertions mkStateMountAssertions;
  inherit (service) mkServiceAssertions mkSecretsAssertions;
  mkMaintenanceAssertions = import ./maintenance.nix { inherit pkgs; };
  mkPostgresAssertions = import ./postgres.nix { inherit pkgs; };
}
