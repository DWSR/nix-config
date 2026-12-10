# Fixed invalid input: logical id 'foo/bar' contains the path token '/'
# (spec nixtest-root-contracts, task 2.6; Requirements 2.1, 2.2).
{ lib }:
let
  base = import ./_base.nix { inherit lib; };
  inherit (base) mkCatalog mkDeployment;
  result = mkCatalog {
    defaultModel = "foo/bar";
    logicalModels = {
      "foo/bar".deployments = [
        (mkDeployment "p")
      ];
    };
  };
in
builtins.deepSeq result.modelList result.modelList
