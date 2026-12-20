{ pkgs }:
pkgs.rustPlatform.buildRustPackage {
  pname = "postgres-contract";
  version = "0.1.0";
  src = pkgs.lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;
  doCheck = true;
}
