{
  pkgs,
  root,
}:
let
  reconcile = pkgs.callPackage ../scripts/fabro-tailscale-reconcile.nix { };
in
{
  fabro-tailscale-reconcile =
    pkgs.runCommand "fabro-tailscale-reconcile"
      {
        nativeBuildInputs = [ pkgs.nodejs ];
        RECONCILE_EXECUTABLE = "${reconcile}/bin/fabro-tailscale-reconcile";
      }
      ''
        set -eu
        export HOME=$(mktemp -d)
        node --test ${root}/tests/fabro-tailscale/
        touch $out
      '';
}
