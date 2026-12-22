{ pkgs }:
let
  inherit (pkgs) lib;
  binary = pkgs.rustPlatform.buildRustPackage {
    pname = "linux-builder-live-validate";
    version = "0.1.0";
    src = lib.cleanSource ./linux-builder-live-validate;
    cargoLock.lockFile = ./linux-builder-live-validate/Cargo.lock;
    nativeBuildInputs = [ pkgs.coreutils ];
    doCheck = true;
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
