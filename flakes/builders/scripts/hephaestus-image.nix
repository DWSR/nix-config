# hephaestus-image: Rust CLI that builds, signs and emits a flashable
# hephaestus disk image. Host mode orchestrates a disposable nix-linux-builder
# guest; the same source builds the aarch64-linux guest binary used inside the
# VM. Secrets are staged in a private temp directory and never enter /nix/store.
{ lib, rustPlatform }:

rustPlatform.buildRustPackage {
  pname = "hephaestus-image";
  version = "0.1.0";

  src = lib.cleanSource ../hephaestus-image;
  cargoLock.lockFile = ../hephaestus-image/Cargo.lock;

  doCheck = true;

  meta = {
    description = "Build, LUKS-encrypt and Secure-Boot-sign hephaestus disk images";
    mainProgram = "hephaestus-image";
    platforms = lib.platforms.unix;
  };
}
