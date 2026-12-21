# installer-image: Rust CLI that builds and Secure-Boot-signs the live NixOS
# installer/flasher disk image. Host mode orchestrates a disposable
# nix-linux-builder guest; the same source builds the aarch64-linux guest
# binary used inside the VM. Signing keys are staged in a private temp
# directory and never enter /nix/store.
{ lib, rustPlatform }:

rustPlatform.buildRustPackage {
  pname = "installer-image";
  version = "0.1.0";

  src = lib.cleanSource ../installer-image;
  cargoLock.lockFile = ../installer-image/Cargo.lock;

  doCheck = true;

  meta = {
    description = "Build and Secure-Boot-sign the live NixOS installer/flasher disk image";
    mainProgram = "installer-image";
    platforms = lib.platforms.unix;
  };
}
