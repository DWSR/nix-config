{ pkgs }:
let
  mainRuntimePath = pkgs.lib.makeBinPath [
    pkgs.coreutils
    pkgs.gawk
    pkgs.gnugrep
    pkgs.gnused
    pkgs.jq
    pkgs.nix
    pkgs.openssh
  ];
  limaRuntimePath = pkgs.lib.makeBinPath [
    pkgs.gnutar
    pkgs.gzip
    pkgs.openssh
  ];
  fabroRuntimePath = pkgs.lib.makeBinPath [ pkgs.coreutils ];
  binary = pkgs.rustPlatform.buildRustPackage {
    pname = "linux-builder-live-validate";
    version = "0.1.0";
    src = pkgs.lib.cleanSource ./.;
    cargoLock.lockFile = ./Cargo.lock;
    nativeBuildInputs = [
      pkgs.coreutils
      pkgs.jq
    ];
    doCheck = true;
  };
in
pkgs.symlinkJoin {
  name = "linux-builder-live-validate";
  paths = [ binary ];
  nativeBuildInputs = [ pkgs.makeWrapper ];
  postBuild = ''
    wrapProgram $out/bin/linux-builder-live-validate --prefix PATH : ${mainRuntimePath}
    wrapProgram $out/bin/lima-deploy --prefix PATH : ${limaRuntimePath}
    wrapProgram $out/bin/fabro-darwin-machines --prefix PATH : ${fabroRuntimePath}
  '';
}
