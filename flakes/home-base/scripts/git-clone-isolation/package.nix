{ pkgs }:
let
  binary = pkgs.rustPlatform.buildRustPackage {
    pname = "git-cache-clone";
    version = "0.1.0";
    src = pkgs.lib.cleanSource ./.;
    cargoLock.lockFile = ./Cargo.lock;
    doCheck = true;
  };
in
pkgs.runCommand "git-cache-clone"
  {
    nativeBuildInputs = [ pkgs.makeWrapper ];
    meta.mainProgram = "git-cache-clone";
  }
  ''
    mkdir -p $out/bin
    makeWrapper ${binary}/bin/git-cache-clone $out/bin/git-cache-clone \
      --prefix PATH : ${
        pkgs.lib.makeBinPath [
          pkgs.git
          pkgs.git-lfs
        ]
      }
  ''
