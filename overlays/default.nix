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
  iiiEngine = import ./agentmemory.nix { };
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
  agentmemoryFlake = final: _prev: {
    agentmemory =
      inputs.agentmemory.packages.${final.stdenv.hostPlatform.system}.agentmemory.overrideAttrs
        (old: {
          patches = (old.patches or [ ]) ++ [
            ./agentmemory-patches/opencode-capture.patch
            ./agentmemory-patches/opencode-cache-stability.patch
            ./agentmemory-patches/bm25-index-cap.patch
            ./agentmemory-patches/disable-otel.patch
          ];
          postPatch = (old.postPatch or "") + ''
            cp ${./agentmemory-deps/package.json} package.json
            cp ${./agentmemory-deps/package-lock.json} package-lock.json
          '';
          npmDeps = final.importNpmLock { npmRoot = ./agentmemory-deps; };
          npmConfigHook = final.importNpmLock.npmConfigHook;
          nativeBuildInputs =
            builtins.filter (input: (input.name or "") != "npm-config-hook") (old.nativeBuildInputs or [ ])
            ++ [ final.importNpmLock.npmConfigHook ];
          passthru = (old.passthru or { }) // {
            sourceRevision = "0d9306db408b1243a5b27dfa0d0c3c2790d9f6a6";
            iiiVersion = "0.11.5";
            iiiRevision = "iii/v0.11.5";
          };
        });
  };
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
    // (iiiEngine final prev)
    // (iii final prev)
    // (omlx final prev)
    // (fabro final prev)
    // (litellmDb final prev)
    // (litellmDbUnstable final prev)
    // (tailscale final prev)
    // (agentmemoryFlake final prev);

  inherit omlx fabro tailscale;
}
