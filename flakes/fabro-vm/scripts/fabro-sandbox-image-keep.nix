{
  pkgs,
  name,
  tools,
}:
import ./fabro-sandbox-command.nix {
  inherit pkgs tools;
  wrapperName = "fabro-sandbox-image-keep";
  subcommand = "sandbox-image-keep";
  args = [ name ];
  runtimeInputs = [ pkgs.podman ];
}
