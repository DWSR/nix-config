{ pkgs }:
let
  binary = pkgs.rustPlatform.buildRustPackage {
    pname = "linux-builder-live-validate";
    version = "0.1.0";
    src = pkgs.lib.cleanSource ./.;
    cargoLock.lockFile = ./Cargo.lock;
    nativeBuildInputs = [ pkgs.coreutils ];
    doCheck = true;
  };
in
pkgs.runCommand "linux-builder-live-validate"
  {
    nativeBuildInputs = [ pkgs.makeWrapper ];
  }
  ''
    mkdir -p $out/bin
    makeWrapper ${binary}/bin/linux-builder-live-validate $out/bin/linux-builder-live-validate \
      --prefix PATH : ${
        pkgs.lib.makeBinPath [
          pkgs.coreutils
          pkgs.gawk
          pkgs.gnugrep
          pkgs.gnused
          pkgs.jq
          pkgs.nix
          pkgs.openssh
        ]
      }
  ''
