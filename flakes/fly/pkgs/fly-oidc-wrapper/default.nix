{
  lib,
  rustPlatform,
}:
rustPlatform.buildRustPackage {
  pname = "fly-oidc-wrapper";
  version = "0.1.0";
  src = lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;
  doCheck = true;
  meta = {
    description = "Inject a Fly.io OIDC token from the local UDS before execing a command";
    mainProgram = "fly-oidc-wrapper";
  };
}
