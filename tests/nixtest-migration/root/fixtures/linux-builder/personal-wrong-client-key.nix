# Negative fixture: the Linux machine record points its client key outside the
# dedicated runtime SOPS path. The Darwin record stays byte-for-byte unchanged.
{ lib, ... }:
let
  records = import ./records.nix;
in
{
  nix.settings.builders = lib.mkOverride 40 "@${builtins.toFile "root-linux-builder-wrong-client-key" ''
    ${records.darwinRecord}
    ${records.linuxEndpoint} ${records.linuxSystem} /tmp/linux-builder-client-key 4 1 - - ${records.fixtureHostKeyBase64}
  ''}";
}
