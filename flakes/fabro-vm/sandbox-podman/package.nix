{
  lib,
  rustPlatform,
}:
# Area-only package for the private iii Podman sandbox adapter. The worker and
# its fixed guest helper are built from the one locked Cargo workspace, and the
# package is exported as `packages.aarch64-linux.sandbox-podman`; it is not part
# of the official iii worker catalog or any host configuration.
rustPlatform.buildRustPackage {
  pname = "sandbox-podman";
  version = "0.1.0";

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./src
      ./tests
    ];
  };

  cargoLock.lockFile = ./Cargo.lock;

  meta = {
    description = "Private iii sandbox adapter driving rootless Podman";
    mainProgram = "sandbox-podman";
    platforms = [ "aarch64-linux" ];
  };
}
