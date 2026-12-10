# Fixed invalid input: deployment 'foo@p' is missing 'mode' (spec
# nixtest-root-contracts, task 2.5; Requirements 2.1, 2.2).
{ lib }:
let
  base = import ./_base.nix { inherit lib; };
  inherit (base) mkCatalog mkDeployment;
  result = mkCatalog {
    defaultModel = "foo";
    logicalModels = {
      foo.deployments = [
        (builtins.removeAttrs (mkDeployment "p") [ "mode" ])
      ];
    };
  };
in
builtins.deepSeq result.modelList result.modelList
