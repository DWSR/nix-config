{ pkgs }:
pkgs.rustPlatform.buildRustPackage {
  pname = "fabro-sync-from-1password";
  version = "0.1.0";
  src = pkgs.lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;
  nativeBuildInputs = [ pkgs.makeWrapper ];
  postInstall = ''
    wrapProgram $out/bin/fabro-sync-from-1password \
      --prefix PATH : ${
        pkgs.lib.makeBinPath [
          pkgs.coreutils
          pkgs.git
          pkgs._1password-cli
          pkgs.nix
          pkgs.sops
          pkgs.openssh
        ]
      }
  '';
}
