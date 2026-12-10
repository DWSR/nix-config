# Fixed invalid input: deployment 'solo@p' sets order 0 (spec
# nixtest-root-contracts, task 2.5; Requirements 2.1, 2.2).
{ lib }:
let
  base = import ./_base.nix { inherit lib; };
  inherit (base) mkCatalog mkDeployment;
  result = mkCatalog {
    defaultModel = "solo";
    logicalModels = {
      solo.deployments = [
        ((mkDeployment "p") // { order = 0; })
      ];
    };
  };
in
builtins.deepSeq result.modelList result.modelList
