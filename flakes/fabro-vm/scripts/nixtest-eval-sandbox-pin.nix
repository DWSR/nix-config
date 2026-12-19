{
  pkgs,
  areaRoot,
  companionPackage,
}:
pkgs.writeShellScript "nixtest-eval-sandbox-pin" ''
  export NIXTEST_AREA_ROOT=${pkgs.lib.escapeShellArg (toString areaRoot)}
  export NIXTEST_NIX_INSTANTIATE_BIN=${pkgs.lib.escapeShellArg "${pkgs.nix}/bin/nix-instantiate"}
  exec ${companionPackage}/bin/nixtest-companion eval-sandbox-pin "$@"
''
