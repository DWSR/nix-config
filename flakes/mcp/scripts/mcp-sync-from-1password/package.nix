{ pkgs }:
pkgs.rustPlatform.buildRustPackage {
  pname = "mcp-sync-from-1password";
  version = "0.1.0";
  src = pkgs.lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;
  MCP_SYNC_SOPS_BIN = "${pkgs.sops}/bin/sops";
  nativeBuildInputs = [ pkgs.makeWrapper ];
  postInstall = ''
    wrapProgram $out/bin/mcp-sync-from-1password \
      --prefix PATH : ${
        pkgs.lib.makeBinPath [
          pkgs.coreutils
          pkgs.git
          pkgs._1password-cli
          pkgs.nix
          pkgs.sops
        ]
      }
  '';
}
