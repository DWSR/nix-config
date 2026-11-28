{ inputs, ... }:
let
  mcpServers = inputs.area-mcp.overlays.mcp;
  transitionalDeps = import ./transitional-deps.nix;
  zellijPlugins = inputs.area-home-base.overlays.zellij-plugins;
  editor = inputs.area-nixvim.overlays.editor;
  misc = import ./misc.nix { inherit inputs; };
  sdd = inputs.area-sdd.overlays.sdd;
  macosDesktop = inputs.area-macos-desktop.overlays.hammerspoon;
  litestream = inputs.area-sqlite-backup.overlays.litestream;
  agentmemory = inputs.area-agentmemory.overlays.agentmemory;
  iii = import ./iii.nix { };
  omlx = inputs.area-omlx.overlays.omlx;
  fabro = import ./fabro.nix;
  litellmDb = import ./litellm-db.nix;
  # The guest's proxy moved to nixpkgs-unstable's LiteLLM (1.108) for the
  # Decisions API. Rebuild the same offline Prisma wiring against that
  # package set so the proxy keeps its generated client and no runtime
  # generation.
  litellmDbUnstable =
    final: _prev:
    let
      unstable = final.unstable.extend (import ./litellm-db.nix);
    in
    {
      litellm-db-unstable = unstable.litellm-db;
      litellm-prisma-cli-unstable = unstable.litellm-prisma-cli;
      litellm-prisma-engines-unstable = unstable.litellm-prisma-engines;
      litellm-prisma-client-unstable = unstable.litellm-prisma-client;
    };
  tailscale = inputs.area-packages.overlays.tailscale;
in
{
  fixed-packages = inputs.area-packages.overlays.fixed-packages;

  unstable-packages = inputs.area-packages.overlays.unstable-packages;

  custom-packages =
    final: prev:
    (mcpServers final prev)
    // (transitionalDeps final prev)
    // (zellijPlugins final prev)
    // (misc final prev)
    // (sdd final prev)
    // (macosDesktop final prev)
    // (editor final prev)
    // (litestream final prev)
    // (iii final prev)
    // (omlx final prev)
    // (fabro final prev)
    // (litellmDb final prev)
    // (litellmDbUnstable final prev)
    // (tailscale final prev)
    // (agentmemory final prev);

  inherit omlx fabro tailscale;
}
