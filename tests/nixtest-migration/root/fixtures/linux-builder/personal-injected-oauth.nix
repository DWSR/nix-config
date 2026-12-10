# Negative fixture: generated machine data contains an injected Tailscale
# OAuth value.
{ lib, ... }:
let
  records = import ./records.nix;
in
{
  nix.settings.builders = lib.mkOverride 40 "@${builtins.toFile "root-linux-builder-poisoned-oauth" ''
    ${records.linuxRecord}
    ${records.poisonedOauthSecret}
  ''}";
}
