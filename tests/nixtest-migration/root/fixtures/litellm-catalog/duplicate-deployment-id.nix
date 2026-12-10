# Fixed invalid input: logical model 'baz' repeats its 'baz@p' deployment id
# (spec nixtest-root-contracts, task 2.6; Requirements 2.1, 2.2).
{ lib }:
let
  base = import ./_base.nix { inherit lib; };
  inherit (base) mkCatalog mkDeployment;
  result = mkCatalog {
    defaultModel = "baz";
    logicalModels = {
      baz.deployments = [
        (mkDeployment "p")
        (mkDeployment "p")
      ];
    };
  };
in
builtins.deepSeq result.modelList result.modelList
