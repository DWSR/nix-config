{ pkgs }:
let
  inherit (pkgs) lib;
  binary = pkgs.rustPlatform.buildRustPackage {
    pname = "linux-builder-live-validate";
    version = "0.1.0";
    src = lib.cleanSource ./linux-builder-live-validate;
    cargoLock.lockFile = ./linux-builder-live-validate/Cargo.lock;
    nativeBuildInputs = [
      pkgs.coreutils
      pkgs.jq
    ];
    doCheck = true;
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
