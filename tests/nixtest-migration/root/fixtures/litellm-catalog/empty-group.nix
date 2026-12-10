# Fixed invalid input: logical model 'foo' has an empty deployments list
# (spec nixtest-root-contracts, task 2.6; Requirements 2.1, 2.2).
{ lib }:
let
  base = import ./_base.nix { inherit lib; };
  inherit (base) mkCatalog;
  result = mkCatalog {
    defaultModel = "foo";
    logicalModels = {
      foo.deployments = [ ];
    };
  };
in
builtins.deepSeq result.modelList result.modelList
