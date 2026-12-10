# Negative fixture: the real mac-builder host advertises an execution platform
# it must not serve. The host's own cache-policy assertion must reject it with
# the documented message.
{ lib, ... }:
{
  nix.settings."extra-platforms" = lib.mkForce [ "x86_64-darwin" ];
}
