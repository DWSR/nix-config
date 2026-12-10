# Independent valid control: a solo deployment without weight or order must
# project weight 1 and order 1 through the production catalog evaluator (spec
# nixtest-root-contracts, task 2.5; Requirements 2.1, 2.2, 5.2).
{ lib }:
let
  base = import ./_base.nix { inherit lib; };
  inherit (base) mkCatalog mkDeployment;
  result = mkCatalog {
    defaultModel = "solo";
    logicalModels = {
      solo.deployments = [
        (mkDeployment "p")
      ];
    };
  };
in
builtins.deepSeq result.modelList result.modelList
