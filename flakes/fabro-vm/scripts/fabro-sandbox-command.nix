{
  pkgs,
  tools,
  wrapperName,
  subcommand,
  args ? [ ],
  runtimeInputs ? [ ],
}:
pkgs.runCommand wrapperName
  {
    nativeBuildInputs = [ pkgs.makeWrapper ];
    meta.mainProgram = wrapperName;
  }
  ''
    mkdir -p "$out/bin"
    makeWrapper ${tools}/bin/fabro-vm-tools "$out/bin/${wrapperName}" \
      --add-flags "${subcommand} ${pkgs.lib.concatStringsSep " " (map pkgs.lib.escapeShellArg args)}" \
      --prefix PATH : ${pkgs.lib.makeBinPath runtimeInputs}
  ''
