{
  pkgs,
  name,
  tools,
}:
import ./fabro-sandbox-command.nix {
  inherit pkgs tools;
  wrapperName = "fabro-sandbox-image-load";
  subcommand = "sandbox-image-load";
  args = [ name ];
  runtimeInputs = [ pkgs.podman ];
}
