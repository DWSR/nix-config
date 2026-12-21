{ pkgs }:
let
  binary = pkgs.rustPlatform.buildRustPackage {
    pname = "sqlite-backup-verify";
    version = "0.1.0";
    src = pkgs.lib.cleanSource ./sqlite-backup-verify;
    cargoLock.lockFile = ./sqlite-backup-verify/Cargo.lock;
    doCheck = true;
  };
in
pkgs.runCommand "sqlite-backup-verify-rclone-config"
  {
    nativeBuildInputs = [ pkgs.makeWrapper ];
  }
  ''
    mkdir -p $out/bin
    makeWrapper ${binary}/bin/sqlite-backup-verify-rclone-config $out/bin/sqlite-backup-verify-rclone-config \
      --prefix PATH : ${pkgs.lib.makeBinPath [ pkgs.rclone ]}
  ''
