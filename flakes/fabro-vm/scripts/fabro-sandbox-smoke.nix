{
  pkgs,
  name,
  tools,
}:
# Thin image-smoke wrapper around the fabro-vm-tools Rust subcommand.
pkgs.runCommand "fabro-sandbox-smoke"
  {
    nativeBuildInputs = [ pkgs.makeWrapper ];
    meta.mainProgram = "fabro-sandbox-smoke";
  }
  ''
    mkdir -p "$out/bin"
    makeWrapper ${tools}/bin/fabro-vm-tools "$out/bin/fabro-sandbox-smoke" \
      --add-flags "sandbox-smoke ${pkgs.lib.escapeShellArg name}" \
      --prefix PATH : ${pkgs.podman}/bin
  ''
