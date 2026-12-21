{ pkgs }:
let
  binary = pkgs.rustPlatform.buildRustPackage {
    pname = "mcp-verify-secrets";
    version = "0.1.0";
    src = pkgs.lib.cleanSource ./.;
    cargoLock.lockFile = ./Cargo.lock;
    MCP_VERIFY_SOPS_BIN = "${pkgs.sops}/bin/sops";
  };
in
pkgs.runCommand "mcp-verify-secrets"
  {
    nativeBuildInputs = [ pkgs.makeWrapper ];
  }
  ''
    grep -aF '${pkgs.sops}/bin/sops' ${binary}/bin/mcp-verify-secrets >/dev/null
    mkdir -p $out/bin
    makeWrapper ${binary}/bin/mcp-verify-secrets $out/bin/mcp-verify-secrets \
      --prefix PATH : ${
        pkgs.lib.makeBinPath [
          pkgs.coreutils
          pkgs.gh
          pkgs.git
        ]
      }
  ''
