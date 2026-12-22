{
  pkgs,
  openssh ? pkgs.openssh,
  ssh ? openssh,
  nix ? pkgs.nix,
  coreutils ? pkgs.coreutils,
}:
let
  inherit (pkgs) lib;
  binary = pkgs.rustPlatform.buildRustPackage {
    pname = "linux-builder-live-validate";
    version = "0.1.0";
    src = lib.cleanSource ./linux-builder-live-validate;
    cargoLock.lockFile = ./linux-builder-live-validate/Cargo.lock;
    nativeBuildInputs = [ coreutils ];
    doCheck = true;
  };
in
pkgs.runCommand "mac-builder-readiness"
  {
    nativeBuildInputs = [ pkgs.makeWrapper ];
  }
  ''
    mkdir -p $out/bin
    makeWrapper ${binary}/bin/mac-builder-readiness $out/bin/mac-builder-readiness \
      --prefix PATH : ${
        lib.makeBinPath [
          ssh
          nix
          coreutils
        ]
      }
  ''
