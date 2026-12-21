{
  pkgs,
  name,
  tools,
}:
# Thin systemd-facing wrapper around the fabro-vm-tools Rust subcommand.
pkgs.runCommand "fabro-sandbox-image-keep"
  {
    nativeBuildInputs = [ pkgs.makeWrapper ];
    meta.mainProgram = "fabro-sandbox-image-keep";
  }
  ''
    mkdir -p "$out/bin"
    makeWrapper ${tools}/bin/fabro-vm-tools "$out/bin/fabro-sandbox-image-keep" \
      --add-flags "sandbox-image-keep ${pkgs.lib.escapeShellArg name}" \
      --prefix PATH : ${pkgs.podman}/bin
  ''
