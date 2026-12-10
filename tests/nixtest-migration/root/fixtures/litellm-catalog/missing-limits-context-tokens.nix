# Fixed invalid input: deployment 'foo@p' is missing 'limits.contextTokens'
# (spec nixtest-root-contracts, task 2.5; Requirements 2.1, 2.2).
{ lib }:
let
  base = import ./_base.nix { inherit lib; };
  inherit (base) mkCatalog mkDeployment;
  result = mkCatalog {
    defaultModel = "foo";
    logicalModels = {
      foo.deployments = [
        (
          (mkDeployment "p")
          // {
            limits = {
              maxOutputTokens = 100;
            };
          }
        )
      ];
    };
  };
in
builtins.deepSeq result.modelList result.modelList
