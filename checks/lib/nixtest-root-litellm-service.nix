# Lazy companion app for the root LiteLLM service negative diagnostic fixtures
# (spec nixtest-root-contracts, task 2.7; Requirements 1.1-1.4, 2.1, 4.1-4.4,
# 5.1-5.3). The app runs outside the sandboxed check so it can evaluate the
# real `flakes/litellm/home-manager.nix` module through the locked Home Manager
# fixture with normal store access. It never starts a service, activates a
# host, reads a secret value, or updates a lock.
{
  pkgs,
  lib ? pkgs.lib,
}:
pkgs.writeShellScript "nixtest-eval-root-litellm-service" ''
  export PYTHONPATH=${../../flakes/nixtest-support/lib}''${PYTHONPATH:+:$PYTHONPATH}
  exec ${pkgs.python3}/bin/python3 ${./nixtest-root-litellm-service.py} \
    --nix ${lib.escapeShellArg "${pkgs.nix}/bin/nix"} "$@"
''
