{
  pkgs,
  nixpkgs,
  areaRoot,
  harnessPath,
}:
pkgs.writeShellScript "nixtest-eval-hammerspoon-keybindings" ''
  export PYTHONPATH=${pkgs.lib.escapeShellArg "${harnessPath}"}''${PYTHONPATH:+:$PYTHONPATH}
  export NIXTEST_AREA_ROOT=${pkgs.lib.escapeShellArg (toString areaRoot)}
  export NIXTEST_NIXPKGS_PATH=${pkgs.lib.escapeShellArg "${nixpkgs}"}
  export NIXTEST_NIX_BIN=${pkgs.lib.escapeShellArg "${pkgs.nix}/bin/nix"}
  exec ${pkgs.python3}/bin/python3 ${./nixtest-eval-hammerspoon-keybindings.py} "$@"
''
