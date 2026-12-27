{ pkgs }:
pkgs.rustPlatform.buildRustPackage {
  pname = "secure-boot-textfile";
  version = "0.1.0";
  src = pkgs.lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;
  meta.mainProgram = "secure-boot-textfile";
}
