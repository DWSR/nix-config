# Negative fixture: the generated personal builders file keeps the Darwin
# record but drops the Linux machine record. Applied to the real personal host
# with `extendModules`.
{ lib, ... }:
let
  records = import ./records.nix;
in
{
  nix.settings.builders = lib.mkOverride 40 "@${builtins.toFile "root-linux-builder-darwin-only" "${records.darwinRecord}\n"}";
}
