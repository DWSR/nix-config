{
  rustPlatform,
  lib,
  bash,
}:
rustPlatform.buildRustPackage {
  pname = "fabro-vm-tools";
  version = "0.1.0";
  src = lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;
  nativeBuildInputs = [ bash ];
  doCheck = true;
  meta.mainProgram = "fabro-vm-tools";
}
