# Lazy companion app for the root Git MCP signing diagnostic fixtures (spec
# nixtest-root-contracts, task 2.8; Requirements 1.1-1.4, 2.1-2.4, 4.3, 5.1-5.4).
# The app runs outside the sandboxed check so it can evaluate the actual
# personal Darwin host extended with the fixed signing declarations through
# normal store access. It never builds or activates a host, reads a secret
# value, or updates a lock.
{
  pkgs,
  lib ? pkgs.lib,
}:
let
  companion = pkgs.callPackage ../../flakes/nixtest-support/package.nix { };
in
pkgs.writeShellScript "nixtest-eval-root-git-mcp-signing" ''
  exec ${companion}/bin/nixtest-companion root-git-mcp-signing \
    --nix ${lib.escapeShellArg "${pkgs.nix}/bin/nix"} "$@"
''
