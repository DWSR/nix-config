{
  pkgs,
  nixtest,
  lib ? pkgs.lib,
}:
{
  personal,
  disabled,
}:
let
  adapter = import ../../flakes/nixtest-support/lib/nixtest.nix { inherit pkgs nixtest lib; };
  selector = "root/pi";
  manifest = adapter.mkManifest {
    inherit selector;
    modules = [ ../../tests/nixtest-migration/root/pi.nix ];
    args = { inherit personal disabled; };
  };
  manifestFile = pkgs.writeText "nixtest-root-pi-manifest.json" manifest.json;
  runner = adapter.mkRunner { inherit selector; };
in
pkgs.runCommand "nixtest-root-pi" { } ''
  ${runner} ${manifestFile}
  touch $out
''
