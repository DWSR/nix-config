{ rustPlatform, lib, ... }:
rustPlatform.buildRustPackage {
  pname = "sqlite-backup-contract";
  version = "0.1.0";
  src = lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;
  doCheck = false;
  meta.mainProgram = "sqlite-backup-contract";
}
