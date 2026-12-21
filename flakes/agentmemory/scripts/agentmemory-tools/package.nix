{
  rustPlatform,
  lib,
  bash,
}:
rustPlatform.buildRustPackage {
  pname = "agentmemory-tools";
  version = "0.1.0";
  src = lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;
  doCheck = true;
  nativeBuildInputs = [ bash ];
  meta = {
    description = "AgentMemory status, session reaping, restart, and importer wrappers";
    platforms = lib.platforms.unix;
  };
}
