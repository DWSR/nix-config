# Disabled-after-selected fixture for the Hephaestus host-wiring eval check
# (task 4.3). Layered on the selected fixture, it proves the feature
# configuration, mount, listener, and source override disappear without an
# explicit cleanup step that could touch accepted data.
{ lib, ... }:
{
  sysupdateRsyncIngress.enable = lib.mkForce false;
}
