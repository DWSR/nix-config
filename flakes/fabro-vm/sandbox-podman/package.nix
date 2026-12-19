{ lib, rustPlatform }:

rustPlatform.buildRustPackage {
  pname = "sandbox-podman";
  version = "0.1.0";
  src = lib.fileset.toSource {
    root = ./.;
    # `target/` is a local Cargo directory and is not part of the package: with
    # `cleanSource` it would be copied into the source hash and shipped to the
    # builder.
    fileset = lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./src
      ./tests
    ];
  };
  cargoLock.lockFile = ./Cargo.lock;

  meta = {
    description = "Podman sandbox adapter for iii and its guest helper";
    mainProgram = "sandbox-podman";
    platforms = [ "aarch64-linux" ];
  };
}
