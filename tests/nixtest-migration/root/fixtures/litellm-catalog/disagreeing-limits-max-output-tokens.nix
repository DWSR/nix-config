# Fixed invalid input: deployments 'bar@p' and 'bar@q' disagree on
# 'limits.maxOutputTokens' (spec nixtest-root-contracts, task 2.5; Requirements
# 2.1, 2.2).
{ lib }:
let
  base = import ./_base.nix { inherit lib; };
  inherit (base) mkCatalog mkDeployment;
  result = mkCatalog {
    defaultModel = "bar";
    logicalModels = {
      bar.deployments = [
        (
          (mkDeployment "p")
          // {
            limits = {
              contextTokens = 1000;
              maxOutputTokens = 100;
            };
          }
        )
        (
          (mkDeployment "q")
          // {
            limits = {
              contextTokens = 1000;
              maxOutputTokens = 200;
            };
          }
        )
      ];
    };
  };
in
builtins.deepSeq result.modelList result.modelList
