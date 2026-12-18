# Focused root LiteLLM catalog contract check (spec
# nixtest-root-contracts, tasks 2.5-2.6; Requirements 1.1-1.4, 2.1, 2.2, 3.1-3.3,
# 4.1-4.4, 5.1, 5.2).
#
# The check imports the actual `flakes/litellm/catalog.nix` evaluator with the
# locked nixpkgs `lib` and runs the positive control cases through the root
# Nixtest case module. The small fixture tables mirror the retired legacy
# `tests/litellm-routing/catalog.test.js` shape; the real catalog remains the
# production projection. Negative fixtures are evaluated by the lazy
# companion app `nixtest-eval-root-litellm-catalog`, which is deliberately not
# part of this derivation.
{
  pkgs,
  nixtest,
  lib ? pkgs.lib,
}:
{
  catalogPath,
  catalogLib,
}:
let
  adapter = import ../../flakes/nixtest-support/lib/nixtest.nix { inherit pkgs nixtest lib; };
  selector = "root/litellm-catalog";
  manifest = adapter.mkManifest {
    inherit selector;
    modules = [ ../../tests/nixtest-migration/root/litellm-catalog.nix ];
    args = {
      inherit
        catalogPath
        catalogLib
        ;
    };
  };
  manifestFile = pkgs.writeText "nixtest-root-litellm-catalog-manifest.json" manifest.json;
  runner = adapter.mkRunner { inherit selector; };
in
pkgs.runCommand "nixtest-root-litellm-catalog" { } ''
  ${runner} ${manifestFile}
  touch $out
''
