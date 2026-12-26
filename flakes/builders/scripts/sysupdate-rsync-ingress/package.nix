{ rustPlatform }:
rustPlatform.buildRustPackage {
  pname = "sysupdate-rsync-ingress";
  version = "0.1.0";
  src = ./.;
  cargoLock.lockFile = ./Cargo.lock;

  meta.description = "CLI entry point for sysupdate rsync ingress";
}
