# Negative fixture: the existing Darwin machine record is altered (its system
# changes), while the Linux record keeps the valid pinned value.
{ lib, ... }:
let
  records = import ./records.nix;
in
{
  nix.settings.builders = lib.mkOverride 40 "@${builtins.toFile "root-linux-builder-altered-darwin" ''
    ${records.darwinEndpoint} aarch64-linux ${records.darwinClientKeyPath} 8 1 - - ${records.darwinHostKeyBase64}
    ${records.linuxRecord}
  ''}";
}
