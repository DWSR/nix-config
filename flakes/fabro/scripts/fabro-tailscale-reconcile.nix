{
  pkgs,
  fabro-workflows ? null,
}:
let
  workflows =
    if fabro-workflows == null then
      pkgs.callPackage ./fabro-workflows/package.nix { }
    else
      fabro-workflows;
in
# Thin wrapper around the fabro-workflows Rust subcommand; the original
# implementation lived in this Nix literal.
pkgs.runCommand "fabro-tailscale-reconcile"
  {
    nativeBuildInputs = [ pkgs.makeWrapper ];
  }
  ''
    mkdir -p "$out/bin"
    makeWrapper ${workflows}/bin/fabro-workflows "$out/bin/fabro-tailscale-reconcile" \
      --add-flags tailscale-reconcile
  ''
