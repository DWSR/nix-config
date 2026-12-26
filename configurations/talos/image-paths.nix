# Reuse the Hephaestus image pipeline with Talos's own NixOS configuration.
{
  repo ? toString ./../..,
  buildTimestamp,
}:

import ../hephaestus/image-paths.nix {
  inherit repo buildTimestamp;
  host = "Talos";
}
