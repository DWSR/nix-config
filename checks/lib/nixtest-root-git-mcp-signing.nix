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
pkgs.writeShellScript "nixtest-eval-root-git-mcp-signing" ''
  export PYTHONPATH=${../../flakes/nixtest-support/lib}''${PYTHONPATH:+:$PYTHONPATH}
  exec ${pkgs.python3}/bin/python3 ${./nixtest-root-git-mcp-signing.py} \
    --nix ${lib.escapeShellArg "${pkgs.nix}/bin/nix"} "$@"
''
