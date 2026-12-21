{
  pkgs,
  name,
  tools,
}:
# Thin systemd-facing wrapper around the fabro-vm-tools Rust subcommand.
pkgs.runCommand "fabro-sandbox-image-load"
  {
    nativeBuildInputs = [ pkgs.makeWrapper ];
    meta.mainProgram = "fabro-sandbox-image-load";
  }
  ''
    mkdir -p "$out/bin"
    makeWrapper ${tools}/bin/fabro-vm-tools "$out/bin/fabro-sandbox-image-load" \
      --add-flags "sandbox-image-load ${pkgs.lib.escapeShellArg name}" \
      --prefix PATH : ${pkgs.podman}/bin
  ''
