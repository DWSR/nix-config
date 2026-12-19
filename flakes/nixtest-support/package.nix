{ pkgs }:
pkgs.rustPlatform.buildRustPackage {
  pname = "nixtest-companion";
  version = "0.1.0";
  src = pkgs.lib.cleanSource ./scripts/nixtest-companion;
  cargoLock.lockFile = ./scripts/nixtest-companion/Cargo.lock;
  nativeBuildInputs = [ pkgs.bash ];
  doCheck = true;
  meta = {
    description = "Shared Nixtest evaluator companion apps and observation collector";
    mainProgram = "nixtest-companion";
    platforms = pkgs.lib.platforms.unix;
  };
}
