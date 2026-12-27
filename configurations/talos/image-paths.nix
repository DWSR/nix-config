# Reuse the Hephaestus image pipeline with Talos's own NixOS configuration.
{
  repo ? toString ./../..,
  buildTimestamp,
  sourceCommit,
}:

import ../hephaestus/image-paths.nix {
  inherit repo buildTimestamp sourceCommit;
  host = "Talos";
}
