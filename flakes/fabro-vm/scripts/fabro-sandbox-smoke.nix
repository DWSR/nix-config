{
  pkgs,
  name,
  tools,
}:
import ./fabro-sandbox-command.nix {
  inherit pkgs tools;
  wrapperName = "fabro-sandbox-smoke";
  subcommand = "sandbox-smoke";
  args = [ name ];
  runtimeInputs = [ pkgs.podman ];
}
