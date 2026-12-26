# Opt-in fixture for the Hephaestus host-wiring eval check (task 4.3).
#
# Extends the real hephaestus configuration with the feature enabled and a
# fixture-only device so the declared mount can be asserted without touching a
# real block device. There is no auto-format or provisioning path.
{ lib, ... }:
{
  sysupdateRsyncIngress = {
    enable = true;
    volumeDevice = lib.mkForce "/dev/disk/by-label/sysupdate-ingress";
  };
}
