# Nixpkgs 26.11 ships Tailscale 1.106.3, so keep the overlay entry as a
# pass-through while preserving the package area's public overlay surface.
_final: prev: {
  inherit (prev) tailscale;
}
