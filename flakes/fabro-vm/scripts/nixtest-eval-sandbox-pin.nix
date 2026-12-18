{
  pkgs,
  areaRoot,
  harnessPath,
}:
pkgs.writeShellScript "nixtest-eval-sandbox-pin" ''
  export PYTHONPATH=${pkgs.lib.escapeShellArg "${harnessPath}"}''${PYTHONPATH:+:$PYTHONPATH}
  export NIXTEST_AREA_ROOT=${pkgs.lib.escapeShellArg (toString areaRoot)}
  export NIXTEST_NIX_INSTANTIATE_BIN=${pkgs.lib.escapeShellArg "${pkgs.nix}/bin/nix-instantiate"}
  exec ${pkgs.python3}/bin/python3 ${./nixtest-eval-sandbox-pin.py} "$@"
''
