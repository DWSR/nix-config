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
import ./fabro-sandbox-command.nix {
  inherit pkgs tools;
  wrapperName = "fabro-sandbox-verify";
  subcommand = "sandbox-verify";
  args = [
    name
    (toString archive)
    (toString digest)
    (pkgs.lib.getExe smoke)
  ];
  runtimeInputs = [
    curl
    gnutar
    nix
  ];
}
