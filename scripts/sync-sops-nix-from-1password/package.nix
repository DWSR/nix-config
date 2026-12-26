{ pkgs }:
let
  name = "sync-sops-nix-from-1password";
in
pkgs.rustPlatform.buildRustPackage {
  pname = name;
  version = "0.1.0";
  src = pkgs.lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;
  meta.mainProgram = name;
  env.SOPS_SYNC_TEST_SHELL = pkgs.runtimeShell;
  nativeBuildInputs = [
    pkgs.makeWrapper
    pkgs.age
    pkgs.git
    pkgs.openssh
    pkgs.sops
  ];
  postInstall = ''
    wrapProgram $out/bin/${name} --prefix PATH : ${
      pkgs.lib.makeBinPath [
        pkgs._1password-cli
        pkgs.age
        pkgs.git
        pkgs.nix
        pkgs.openssh
        pkgs.sops
      ]
    }
  '';
}
