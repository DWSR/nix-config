# Lazy companion app for the documented Linux builder sync expression (spec
# nixtest-root-contracts, task 2.1; Requirements 2.1-2.4, 3.1, 4.3, 5.1-5.4).
# The app runs outside the sandboxed check so it can evaluate the runbook's
# exact `nix shell --impure --expr` expression with normal store access. It
# only forces `.meta.mainProgram`; it never builds, activates a host, or reads
# a secret value.
{
  pkgs,
  lib ? pkgs.lib,
}:
pkgs.writeShellScript "nixtest-eval-root-linux-builder-readme" ''
  exec ${pkgs.python3}/bin/python3 ${./nixtest-root-readme.py} \
    --nix ${lib.escapeShellArg "${pkgs.nix}/bin/nix"} "$@"
''
