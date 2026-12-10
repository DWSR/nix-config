# Fixed invalid input: default model 'nope' is absent from the logical table
# that contains 'foo' (spec nixtest-root-contracts, task 2.6; Requirements 2.1,
# 2.2).
{ lib }:
let
  base = import ./_base.nix { inherit lib; };
  inherit (base) mkCatalog mkDeployment;
  result = mkCatalog {
    defaultModel = "nope";
    logicalModels = {
      foo.deployments = [
        (mkDeployment "p")
      ];
    };
  };
in
builtins.deepSeq result.modelList result.modelList
