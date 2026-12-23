{
  rustPlatform,
  lib,
  bash,
  coreutils,
}:
rustPlatform.buildRustPackage {
  pname = "agentmemory-tools";
  version = "0.1.0";
  src = lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;
  doCheck = true;
  nativeBuildInputs = [
    bash
    coreutils
  ];
  meta = {
    description = "AgentMemory launcher, status, session reaping, restart, and importer tools";
    platforms = lib.platforms.unix;
  };
}
