{ lib, rustPlatform }:

rustPlatform.buildRustPackage {
  pname = "sandbox-podman";
  version = "0.1.0";
  src = lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;

  meta = {
    description = "Podman sandbox adapter for iii and its guest helper";
    mainProgram = "sandbox-podman";
    platforms = [ "aarch64-linux" ];
  };
}
