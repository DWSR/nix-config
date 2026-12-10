# Fixed invalid input: logical id 'chatgptfoo' contains the provider token
# 'chatgpt' (spec nixtest-root-contracts, task 2.6; Requirements 2.1, 2.2).
{ lib }:
let
  base = import ./_base.nix { inherit lib; };
  inherit (base) mkCatalog mkDeployment;
  result = mkCatalog {
    defaultModel = "chatgptfoo";
    logicalModels = {
      chatgptfoo.deployments = [
        (mkDeployment "chatgpt")
      ];
    };
  };
in
builtins.deepSeq result.modelList result.modelList
