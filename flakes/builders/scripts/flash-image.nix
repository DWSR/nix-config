# flash-image: Rust CLI run on the controlling host. It streams a system image
# over SSH to the live installer, writes it to the target disk, and injects the
# sops-nix age key directly into the target encrypted state partition.
{ lib, rustPlatform }:

rustPlatform.buildRustPackage {
  pname = "flash-image";
  version = "0.1.0";

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../flash-image/Cargo.toml
      ../flash-image/Cargo.lock
      ../flash-image/src
      ../host-image-common/Cargo.toml
      ../host-image-common/src
    ];
  };
  cargoRoot = "flash-image";
  buildAndTestSubdir = "flash-image";
  cargoLock.lockFile = ../flash-image/Cargo.lock;

  doCheck = true;

  meta = {
    description = "Flash a system image through a live installer over SSH and install its sops-nix age key";
    mainProgram = "flash-image";
    platforms = lib.platforms.unix;
  };
}
