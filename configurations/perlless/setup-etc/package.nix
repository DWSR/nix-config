{ pkgs }:
pkgs.rustPlatform.buildRustPackage {
  pname = "setup-etc";
  version = "0.1.0";
  src = pkgs.lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;
  meta.mainProgram = "setup-etc";
}
