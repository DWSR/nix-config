# Focused root AgentMemory matrix and package-selection contract check (spec
# nixtest-root-contracts, task 2.11; Requirements 1.1-1.4, 2.1, 2.2, 2.4,
# 3.1-3.3, 4.1, 4.2, 4.4, 5.1-5.4).
#
# The check evaluates the actual personal Home Manager configuration, the same
# host extended with `programs.agentmemory.enable = false`, the actual root
# package selection (`agentMemoryPackage = pkgs.agentmemory`, `pkgs.iii-engine`),
# and the declarative root flake/overlay sources. It never builds or reads
# package contents, never starts the daemon, importer, or activation, and never
# reads a secret value. Package contents, activation, importer, and OpenCode
# runtime failures stay in the legacy `agentmemory-opencode-matrix` suite.
{
  pkgs,
  nixtest,
  lib ? pkgs.lib,
}:
{
  personal,
  disabled,
  agentMemoryPackage,
  overlayPackage,
  upstreamVersion,
  iiiEnginePackage,
  src,
}:
let
  adapter = import ../lib/nixtest.nix { inherit pkgs nixtest lib; };
  selector = "root/agentmemory-matrix";
  manifest = adapter.mkManifest {
    inherit selector;
    modules = [ ../../tests/nixtest-migration/root/agentmemory-matrix.nix ];
    args = {
      inherit
        lib
        personal
        disabled
        agentMemoryPackage
        overlayPackage
        upstreamVersion
        iiiEnginePackage
        src
        ;
    };
  };
  manifestFile = pkgs.writeText "nixtest-root-agentmemory-matrix-manifest.json" manifest.json;
  runner = adapter.mkRunner { inherit selector; };
in
pkgs.runCommand "nixtest-root-agentmemory-matrix" { } ''
  ${runner} ${manifestFile}
  touch $out
''
