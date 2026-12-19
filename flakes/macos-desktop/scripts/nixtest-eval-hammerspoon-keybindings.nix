{
  pkgs,
  nixpkgs,
  areaRoot,
  companionPackage,
}:
pkgs.writeShellScript "nixtest-eval-hammerspoon-keybindings" ''
  export NIXTEST_AREA_ROOT=${pkgs.lib.escapeShellArg (toString areaRoot)}
  export NIXTEST_NIXPKGS_PATH=${pkgs.lib.escapeShellArg "${nixpkgs}"}
  export NIXTEST_NIX_BIN=${pkgs.lib.escapeShellArg "${pkgs.nix}/bin/nix"}
  exec ${companionPackage}/bin/nixtest-companion eval-hammerspoon-keybindings "$@"
''
