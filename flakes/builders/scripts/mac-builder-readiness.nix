{
  pkgs,
  openssh ? pkgs.openssh,
  ssh ? openssh,
  nix ? pkgs.nix,
  coreutils ? pkgs.coreutils,
}:
let
  inherit (pkgs) lib;
  binary = (import ./builder-rust-package.nix pkgs) {
    nativeBuildInputs = [ coreutils ];
  };
in
pkgs.runCommand "mac-builder-readiness"
  {
    nativeBuildInputs = [ pkgs.makeWrapper ];
  }
  ''
    mkdir -p $out/bin
    makeWrapper ${binary}/bin/mac-builder-readiness $out/bin/mac-builder-readiness \
      --prefix PATH : ${
        lib.makeBinPath [
          ssh
          nix
          coreutils
        ]
      }
  ''
