{ inputs, ... }:
let
  mcpServers = inputs.area-mcp.overlays.mcp;
  zellij = inputs.area-home-base.overlays.zellij;
  zellijPlugins = inputs.area-home-base.overlays.zellij-plugins;
  editor = inputs.area-nixvim.overlays.editor;
  misc = import ./misc.nix { inherit inputs; };
  opencode = inputs.area-opencode.overlays.opencode;
  diagnostics = inputs.area-opencode.overlays.diagnostics;
  sdd = inputs.area-sdd.overlays.sdd;
  macosDesktop = inputs.area-macos-desktop.overlays.hammerspoon;
  litestream = inputs.area-sqlite-backup.overlays.litestream;
  agentmemory = inputs.area-agentmemory.overlays.agentmemory;
  iii = inputs.area-fabro-vm.overlays.iii;
  omlx = inputs.area-omlx.overlays.omlx;
  fabro = inputs.area-fabro.overlays.fabro;
  litellmDb = inputs.area-litellm.overlays.litellm-db;
  # The guest's proxy moved to nixpkgs-unstable's LiteLLM (1.108) for the
  # Decisions API. The area reuses the same offline Prisma wiring against
  # that package set so the proxy keeps its generated client and no runtime
  # generation.
  litellmDbUnstable = inputs.area-litellm.overlays.litellm-db-unstable;
  tailscale = inputs.area-packages.overlays.tailscale;
in
{
  fixed-packages = inputs.area-packages.overlays.fixed-packages;

  unstable-packages = inputs.area-packages.overlays.unstable-packages;

  custom-packages =
    final: prev:
    (mcpServers final prev)
    // (zellijPlugins final prev)
    // (zellij final prev)
    // (misc final prev)
    // (opencode final prev)
    // (diagnostics final prev)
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
