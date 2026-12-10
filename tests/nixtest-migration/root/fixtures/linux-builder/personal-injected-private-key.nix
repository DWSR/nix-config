# Negative fixture: generated machine data contains an injected private key.
{ lib, ... }:
let
  records = import ./records.nix;
in
{
  nix.settings.builders = lib.mkOverride 40 "@${builtins.toFile "root-linux-builder-poisoned-private-key" ''
    ${records.linuxRecord}
    ${records.poisonedPrivateKey}
  ''}";
}
