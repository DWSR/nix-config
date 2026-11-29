# Pinned-input check for the sandbox image (nix-built-container-for-default-
# fabro-environmen spec, task 7.1; design "Repository Checks → Implementation
# Notes"; requirements 2.2, 2.3, 6.1, 6.2).
#
# The sandbox image is only reproducible if its build inputs are pinned. The
# `nix-snapshotter` flake input is the image builder, so this check fails
# evaluation unless the node the input resolves to carries both a locked
# `rev` and a locked `narHash`. A missing root edge, a dangling edge, or an
# unpinned (path / git-without-lock) node aborts with a named message rather
# than letting an unpinned image build.
#
# `lockFile` is supplied by the caller: root passes its own `flake.lock`; the
# area pin fixture resolves the negative fixture locks through the same pure
# graph function (`../lib/sandbox-pins.nix`).
{ pkgs, lockFile }:
let
  inherit (pkgs) lib;
  pins = import ../lib/sandbox-pins.nix { inherit lockFile; };
in
assert lib.assertMsg (pins.error == null) pins.error;
pkgs.runCommand "fabro-sandbox-pinned"
  {
    inherit (pins) rev narHash;
    passthru = {
      node = pins.nodeName;
    };
  }
  ''
    printf 'nix-snapshotter pinned from %s: node=%s rev=%s narHash=%s\n' '${pins.edgeLabel}' '${pins.nodeName}' "$rev" "$narHash" > "$out"
  ''
