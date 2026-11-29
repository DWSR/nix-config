# Root Fabro VM integration checks: assertion families over the actual
# `nixosConfigurations.fabro-vm` configuration and the personal host's Lima
# mount tags. `flake.nix` keeps the `fabro-vm-guest-eval` selector and
# concatenates the families with the remaining legacy assertions in their
# original order. The `iii` engine, Tailscale network, project, and OpenCode
# web families live in iii.nix, network.nix, projects.nix, and opencode.nix;
# later slices add the sandbox family here.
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
  mkIiiAssertions = import ./iii.nix { inherit pkgs; };
  mkNetworkAssertions = import ./network.nix { inherit pkgs; };
  mkProjectAssertions = import ./projects.nix { inherit pkgs; };
  mkOpencodeAssertions = import ./opencode.nix { inherit pkgs; };
}
