{ pkgs }:
let
  inherit (pkgs) lib;
  binary = (import ./builder-rust-package.nix pkgs) {
    nativeBuildInputs = [
      pkgs.coreutils
      pkgs.jq
    ];
  };
in
pkgs.runCommand "mac-builder-deploy"
  {
    nativeBuildInputs = [ pkgs.makeWrapper ];
  }
  ''
    mkdir -p $out/bin
    makeWrapper ${binary}/bin/mac-builder-deploy $out/bin/mac-builder-deploy \
      --prefix PATH : ${
        lib.makeBinPath [
          pkgs._1password-cli
          pkgs.curl
          pkgs.gnutar
          pkgs.gzip
          pkgs.jq
          pkgs.openssh
        ]
      }
  ''
