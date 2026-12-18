# Lazy companion app for the root LiteLLM catalog diagnostic fixtures (spec
# nixtest-root-contracts, tasks 2.5-2.6; Requirements 1.1-1.4, 2.1-2.4, 4.3, 5.1,
# 5.2). The app runs outside the sandboxed check so it can evaluate the fixed
# fixtures against the production catalog evaluator with normal store access.
# It never builds, activates a host, reads a secret value, or updates a lock.
{
  pkgs,
  nixpkgs ? pkgs.path,
  lib ? pkgs.lib,
}:
pkgs.writeShellScript "nixtest-eval-root-litellm-catalog" ''
  export PYTHONPATH=${../../flakes/nixtest-support/lib}''${PYTHONPATH:+:$PYTHONPATH}
  exec ${pkgs.python3}/bin/python3 ${./nixtest-root-litellm-catalog.py} \
    --nix ${lib.escapeShellArg "${pkgs.nix}/bin/nix"} \
    --nixpkgs ${lib.escapeShellArg "${nixpkgs}"} "$@"
''
