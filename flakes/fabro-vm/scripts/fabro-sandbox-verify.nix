{
  pkgs,
  name,
  archive,
  digest,
  smoke,
  tools,
  curl ? pkgs.curl,
  gnutar ? pkgs.gnutar,
  nix ? pkgs.nix,
}:
# Thin operator-facing wrapper around the fabro-vm-tools verification subcommand.
pkgs.runCommand "fabro-sandbox-verify"
  {
    nativeBuildInputs = [ pkgs.makeWrapper ];
    meta.mainProgram = "fabro-sandbox-verify";
  }
  ''
    mkdir -p "$out/bin"
    makeWrapper ${tools}/bin/fabro-vm-tools "$out/bin/fabro-sandbox-verify" \
      --add-flags "sandbox-verify ${pkgs.lib.escapeShellArg name} ${pkgs.lib.escapeShellArg (toString archive)} ${pkgs.lib.escapeShellArg (toString digest)} ${pkgs.lib.escapeShellArg (pkgs.lib.getExe smoke)}" \
      --prefix PATH : ${
        pkgs.lib.makeBinPath [
          curl
          gnutar
          nix
        ]
      }
  ''
