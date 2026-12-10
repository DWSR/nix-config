# Fixed invalid input: deployments 'bar@p' and 'bar@q' disagree on
# 'requestDefaults' (spec nixtest-root-contracts, task 2.5; Requirements 2.1,
# 2.2).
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
            requestDefaults = {
              reasoning_effort = "high";
            };
          }
        )
        (
          (mkDeployment "q")
          // {
            requestDefaults = {
              reasoning_effort = "low";
            };
          }
        )
      ];
    };
  };
in
builtins.deepSeq result.modelList result.modelList
