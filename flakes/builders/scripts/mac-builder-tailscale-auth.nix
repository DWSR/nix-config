{ pkgs }:
let
  inherit (pkgs) lib;
  binary = (import ./builder-rust-package.nix pkgs) {
    nativeBuildInputs = [ pkgs.coreutils ];
  };
in
pkgs.runCommand "mac-builder-tailscale-auth"
  {
    nativeBuildInputs = [ pkgs.makeWrapper ];
  }
  ''
    mkdir -p $out/bin
    makeWrapper ${binary}/bin/mac-builder-tailscale-auth $out/bin/mac-builder-tailscale-auth \
      --prefix PATH : ${
        lib.makeBinPath [
          pkgs.coreutils
          pkgs.jq
        ]
      }
  ''
