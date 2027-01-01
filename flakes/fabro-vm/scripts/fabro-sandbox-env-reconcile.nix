{
  pkgs,
  name,
  tools,
}:
import ./fabro-sandbox-command.nix {
  inherit pkgs tools;
  wrapperName = "fabro-sandbox-env-reconcile";
  subcommand = "sandbox-env-reconcile";
  args = [ name ];
  runtimeInputs = [ pkgs.curl ];
}
