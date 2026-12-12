# Root-owned LiteLLM catalog Nixtest cases (spec nixtest-root-contracts, tasks
# 2.5-2.6; Requirements 1.1-1.4, 2.1, 2.2, 3.1-3.3, 4.1-4.4, 5.1, 5.2).
#
# The module receives the actual production catalog path and the locked
# nixpkgs `lib`, then imports `flakes/litellm/catalog.nix` itself. The small
# provider/deployment tables mirror the retired tests/litellm-routing/catalog.test.js;
# the real catalog is the production projection, not a copied expression. Only
# the positive controls run here: the fixed negative fixtures are evaluated by
# the lazy companion app `nixtest-eval-root-litellm-catalog` outside the
# sandbox because evaluator diagnostics are not assertion values.
{
  catalogLib,
  catalogPath,
  ...
}:
let
  catalogModule = import catalogPath { lib = catalogLib; };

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

  mkCatalog =
    {
      logicalModels,
      defaultModel,
    }:
    catalogModule.mkCatalog {
      inherit providers logicalModels defaultModel;
    };

  projectDeployment = entry: {
    id = entry.model_info.id;
    weight = entry.litellm_params.weight;
    order = entry.litellm_params.order;
  };

  deploymentIds = map (entry: entry.model_info.id) catalogModule.catalog.modelList;
  weights = map (entry: entry.litellm_params.weight) catalogModule.catalog.modelList;

  unit = name: expected: actual: {
    inherit name expected actual;
    type = "unit";
  };
in
{
  suites."root/litellm-catalog".tests = [
    (unit "a deployment without weight or order emits weight 1 and order 1"
      [
        {
          id = "solo@p";
          weight = 1;
          order = 1;
        }
      ]
      (
        map projectDeployment
          (mkCatalog {
            defaultModel = "solo";
            logicalModels = {
              solo.deployments = [ (mkDeployment "p") ];
            };
          }).modelList
      )
    )
    (unit "an explicit order becomes the deployment order" 3
      (builtins.head
        (mkCatalog {
          defaultModel = "solo";
          logicalModels = {
            solo.deployments = [ ((mkDeployment "p") // { order = 3; }) ];
          };
        }).modelList
      ).litellm_params.order
    )
    (unit "the real catalog weights every deployment and keeps deployment ids unique"
      {
        deploymentCount = 19;
        logicalIdCount = 18;
        maxGroupSize = 2;
        uniqueDeploymentIds = true;
        nonIntegerWeights = [ ];
        nonDefaultWeights = [ ];
        hasDefaultWeight = true;
      }
      {
        deploymentCount = builtins.length catalogModule.catalog.modelList;
        logicalIdCount = builtins.length catalogModule.catalog.logicalIds;
        inherit (catalogModule.catalog) maxGroupSize;
        uniqueDeploymentIds =
          builtins.length (catalogLib.unique deploymentIds) == builtins.length deploymentIds;
        nonIntegerWeights = catalogLib.filter (weight: !(builtins.isInt weight)) weights;
        nonDefaultWeights = catalogLib.filter (weight: weight != 1) weights;
        hasDefaultWeight = builtins.elem 1 weights;
      }
    )
    (unit "the OpenAI subscription precedes the OpenCode Go fallback"
      {
        chatgptOrder = 1;
        opencodeGoOrder = 2;
        subscriptionPrecedesFallback = true;
        invalidOrders = [ ];
      }
      (
        let
          inherit (catalogModule) catalog;
          orders = map (entry: entry.litellm_params.order) catalog.modelList;
          orderById = builtins.listToAttrs (
            map (entry: {
              name = entry.model_info.id;
              value = entry.litellm_params.order;
            }) catalog.modelList
          );
        in
        {
          chatgptOrder = orderById."gpt-6-luna@chatgpt";
          opencodeGoOrder = orderById."gpt-6-luna@opencode-go";
          subscriptionPrecedesFallback = orderById."gpt-6-luna@chatgpt" < orderById."gpt-6-luna@opencode-go";
          invalidOrders = catalogLib.filter (order: !(builtins.isInt order) || order < 1) orders;
        }
      )
    )
    (unit "the real catalog forwards client headers for exactly the OpenCode-backed ids"
      {
        forwardClientHeaders = [
          "beam-free"
          "big-pickle"
          "deepseek-v4-pro"
          "deepseek-v4.1-flash"
          "glm-5.3"
          "glm-5.3-flash"
          "glm-5.4"
          "gpt-6-luna"
          "kimi-k3"
          "kimi-k3.1-pro"
          "longcat-2.0"
          "omen-alpha"
        ];
        forwardedIdsAreLogicalIds = true;
      }
      (
        let
          inherit (catalogModule) catalog;
        in
        {
          inherit (catalog) forwardClientHeaders;
          forwardedIdsAreLogicalIds = builtins.all (
            logicalId: builtins.elem logicalId catalog.logicalIds
          ) catalog.forwardClientHeaders;
        }
      )
    )
    (unit "repeated evaluation returns identical catalog projections"
      {
        identicalCatalog = true;
        identicalModelList = true;
      }
      {
        identicalCatalog =
          builtins.toJSON catalogModule.catalog
          == builtins.toJSON (import catalogPath { lib = catalogLib; }).catalog;
        identicalModelList =
          builtins.toJSON catalogModule.catalog.modelList
          == builtins.toJSON (import catalogPath { lib = catalogLib; }).catalog.modelList;
      }
    )
  ];
}
