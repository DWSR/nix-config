# Lazy companion app for the personal Linux builder host-key pin diagnostics
# (spec nixtest-root-contracts, task 2.3; Requirements 1.1-1.4, 2.1-2.4,
# 4.1-4.4, 5.1, 5.2, 5.4). The app runs outside the sandboxed check so it can
# evaluate the actual personal configuration with normal store access. It only
# forces the rendered builders file text; it never builds, activates a host,
# reads a secret value, or updates a lock.
{
  pkgs,
  lib ? pkgs.lib,
}:
pkgs.writeShellScript "nixtest-eval-root-linux-builder-pin" ''
  exec ${pkgs.python3}/bin/python3 ${./nixtest-root-pin.py} \
    --nix ${lib.escapeShellArg "${pkgs.nix}/bin/nix"} "$@"
''
