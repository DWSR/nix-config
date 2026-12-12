# Shared fixed inputs for the root LiteLLM catalog diagnostic fixtures (spec
# nixtest-root-contracts, task 2.5; Requirements 1.1-1.4, 2.1-2.4). The small
# providers match the retired tests/litellm-routing/catalog.test.js and the real
# catalog evaluator is imported from the production source, not copied.
{ lib }:
let
  catalog = import ../../../../../flakes/litellm/catalog.nix { inherit lib; };

  provider = modelPrefix: {
    inherit modelPrefix;
    apiBase = null;
    apiKeyEnvVar = null;
    allowedOpenAIParams = [ "reasoning_effort" ];
    requiresClientSessionHeader = false;
  };

  providers = {
    p = provider "p/";
    q = provider "q/";
    chatgpt = provider "chatgpt/";
  };

  mkDeployment = providerName: {
    provider = providerName;
    upstreamModel = "upstream-model";
    mode = "chat";
    requestDefaults = {
      reasoning_effort = "high";
    };
    limits = {
      contextTokens = 1000;
      maxOutputTokens = 100;
    };
  };
in
{
  inherit catalog providers mkDeployment;

  mkCatalog =
    {
      logicalModels,
      defaultModel,
    }:
    catalog.mkCatalog {
      inherit providers logicalModels defaultModel;
    };
}
