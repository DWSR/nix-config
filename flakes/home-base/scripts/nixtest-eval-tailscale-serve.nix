{
  pkgs,
  nixpkgs,
  home-manager,
  system,
  areaRoot,
  harnessPath,
}:
pkgs.writeShellScript "nixtest-eval-tailscale-serve" ''
  export PYTHONPATH=${pkgs.lib.escapeShellArg "${harnessPath}"}''${PYTHONPATH:+:$PYTHONPATH}
  export NIXTEST_AREA_ROOT=${pkgs.lib.escapeShellArg (toString areaRoot)}
  export NIXTEST_NIXPKGS_PATH=${pkgs.lib.escapeShellArg "${nixpkgs}"}
  export NIXTEST_HOME_MANAGER_PATH=${pkgs.lib.escapeShellArg "${home-manager}"}
  export NIXTEST_SYSTEM=${pkgs.lib.escapeShellArg system}
  export NIXTEST_NIX_BIN=${pkgs.lib.escapeShellArg "${pkgs.nix}/bin/nix"}
  exec ${pkgs.python3}/bin/python3 ${./nixtest-eval-tailscale-serve.py} "$@"
''
