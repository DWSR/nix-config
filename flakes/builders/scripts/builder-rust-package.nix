pkgs: overrides:
let
  inherit (pkgs) lib;
in
pkgs.rustPlatform.buildRustPackage (
  {
    pname = "linux-builder-live-validate";
    version = "0.1.0";
    src = lib.cleanSource ./linux-builder-live-validate;
    cargoLock.lockFile = ./linux-builder-live-validate/Cargo.lock;
    doCheck = true;
  }
  // overrides
)
