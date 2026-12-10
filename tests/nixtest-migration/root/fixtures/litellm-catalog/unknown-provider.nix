# Fixed invalid input: deployment 'foo@nope' names provider 'nope' that is
# absent from the fixed provider table (spec nixtest-root-contracts, task 2.6;
# Requirements 2.1, 2.2).
{ lib }:
let
  base = import ./_base.nix { inherit lib; };
  inherit (base) mkCatalog mkDeployment;
  result = mkCatalog {
    defaultModel = "foo";
    logicalModels = {
      foo.deployments = [
        ((mkDeployment "p") // { provider = "nope"; })
      ];
    };
  };
in
builtins.deepSeq result.modelList result.modelList
