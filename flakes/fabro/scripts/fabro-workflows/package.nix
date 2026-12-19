{ pkgs }:
pkgs.rustPlatform.buildRustPackage {
  pname = "fabro-workflows";
  version = "0.1.0";
  src = pkgs.lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;
  nativeBuildInputs = [
    pkgs.bash
    pkgs.git
  ];
  doCheck = true;
  meta = {
    description = "Rust helper commands for the repository Fabro workflows";
    mainProgram = "fabro-workflows";
    platforms = pkgs.lib.platforms.unix;
  };
}
