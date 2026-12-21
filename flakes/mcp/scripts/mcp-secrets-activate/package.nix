{ pkgs }:
pkgs.rustPlatform.buildRustPackage {
  pname = "mcp-secrets-activate";
  version = "0.1.0";
  src = pkgs.lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;
  postInstall = ''
    wrapProgram $out/bin/mcp-secrets-activate \
      --prefix PATH : ${
        pkgs.lib.makeBinPath [
          pkgs.coreutils
          pkgs.gh
        ]
      }
  '';
  nativeBuildInputs = [ pkgs.makeWrapper ];
}
