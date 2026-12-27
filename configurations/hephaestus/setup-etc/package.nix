{ pkgs }:
pkgs.rustPlatform.buildRustPackage {
  pname = "hephaestus-setup-etc";
  version = "0.1.0";
  src = pkgs.lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;
  meta.mainProgram = "hephaestus-setup-etc";
}
