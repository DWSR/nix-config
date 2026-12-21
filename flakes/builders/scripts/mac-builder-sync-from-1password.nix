{ pkgs }:
let
  binary = pkgs.rustPlatform.buildRustPackage {
    pname = "mac-builder-sync-from-1password";
    version = "0.1.0";
    src = pkgs.lib.cleanSource ./linux-builder-sync-from-1password;
    cargoLock.lockFile = ./linux-builder-sync-from-1password/Cargo.lock;
    nativeBuildInputs = [ pkgs.git ];
  };
in
pkgs.runCommand "mac-builder-sync-from-1password" { nativeBuildInputs = [ pkgs.makeWrapper ]; } ''
  mkdir -p $out/bin
  makeWrapper ${binary}/bin/mac-builder-sync-from-1password $out/bin/mac-builder-sync-from-1password \
    --prefix PATH : ${
      pkgs.lib.makeBinPath [
        pkgs._1password-cli
        pkgs.coreutils
        pkgs.git
        pkgs.openssh
        pkgs.sops
      ]
    }
''
