{
  pkgs,
  name,
  tools,
}:
# Thin systemd-facing wrapper around the fabro-vm-tools reconciliation subcommand.
pkgs.runCommand "fabro-sandbox-env-reconcile"
  {
    nativeBuildInputs = [ pkgs.makeWrapper ];
    meta.mainProgram = "fabro-sandbox-env-reconcile";
  }
  ''
    mkdir -p "$out/bin"
    makeWrapper ${tools}/bin/fabro-vm-tools "$out/bin/fabro-sandbox-env-reconcile" \
      --add-flags "sandbox-env-reconcile ${pkgs.lib.escapeShellArg name}" \
      --prefix PATH : ${pkgs.curl}/bin
  ''
