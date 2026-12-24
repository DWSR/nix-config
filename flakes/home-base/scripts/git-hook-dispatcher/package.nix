{ pkgs }:
pkgs.rustPlatform.buildRustPackage {
  pname = "git-hook-dispatcher";
  version = "0.1.0";
  src = pkgs.lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;
  nativeBuildInputs = [
    pkgs.git
    pkgs.makeWrapper
  ];
  postInstall = ''
    wrapProgram $out/bin/git-hook-dispatcher --prefix PATH : ${pkgs.lib.makeBinPath [ pkgs.git ]}
  '';
}
