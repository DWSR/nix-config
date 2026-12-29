# build-image: Rust CLI that builds, signs and emits host and installer disk
# images. Host mode runs the aarch64-linux guest binary inside the configured
# nix-darwin VZ Linux builder. Secrets are streamed into a root-only guest
# tmpfs, outside the Nix store.
{ lib, rustPlatform }:

rustPlatform.buildRustPackage {
  pname = "build-image";
  version = "0.1.0";

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../build-image/Cargo.toml
      ../build-image/Cargo.lock
      ../build-image/src
      ../host-image-common/Cargo.toml
      ../host-image-common/src
    ];
  };
  cargoRoot = "build-image";
  buildAndTestSubdir = "build-image";
  cargoLock.lockFile = ../build-image/Cargo.lock;

  doCheck = true;

  meta = {
    description = "Build and Secure-Boot-sign host and installer disk images";
    mainProgram = "build-image";
    platforms = lib.platforms.unix;
  };
}
