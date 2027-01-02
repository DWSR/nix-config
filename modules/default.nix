# Explicit top-level root module import list. Only this tree's root modules are
# imported; area flakes, package constructors, fixtures, and configurations are
# never auto-imported here.
{ ... }:
{
  imports = [
    ./schema.nix
    ./publish.nix
    ./hosts.nix
    ./features/host-base.nix
    ./features/builders.nix
    ./features/fabro.nix
    ./features/desktop.nix
    ./features/agents.nix
    ./features/services.nix
    ./features/fly.nix
    ./features/tooling.nix
  ];

  config.systems = [
    "aarch64-darwin"
    "x86_64-darwin"
    "aarch64-linux"
  ];
}
