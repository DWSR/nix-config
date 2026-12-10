# The single source of the fabro-vm gateway's served models. Pure data plus a
# pure constructor: no host paths, derivations, or secret values — provider
# credentials appear only as environment-variable names. `mkCatalog` is
# exported so routing checks can validate fixture tables; the gateway and
# client projections are derived from the validated catalog.
{ lib }:
let
  # Upstream providers. `modelPrefix` and `apiBase` shape a deployment's
  # `litellm_params.model`/`api_base`; `apiKeyEnvVar` names the runtime env
  # var (never a value); `requiresClientSessionHeader` decides whether the
  # gateway forwards the client's session headers for the logical model.
  providers = {
    chatgpt = {
      modelPrefix = "chatgpt/";
      apiBase = null;
      apiKeyEnvVar = null;
      allowedOpenAIParams = [ "reasoning_effort" ];
      requiresClientSessionHeader = false;
    };
    opencode-go = {
      modelPrefix = "openai/";
      apiBase = "https://opencode.ai/zen/go/v1";
      apiKeyEnvVar = "OPENCODE_API_KEY";
      allowedOpenAIParams = [ "reasoning_effort" ];
      requiresClientSessionHeader = true;
    };
    opencode-zen = {
      modelPrefix = "openai/";
      apiBase = "https://opencode.ai/zen/v1";
      apiKeyEnvVar = "OPENCODE_API_KEY";
      allowedOpenAIParams = [ "reasoning_effort" ];
      requiresClientSessionHeader = true;
    };
    # The judge hub's OpenAI Decisions provider. LiteLLM serves the
    # OpenAI-format /v1/decisions route through this deployment; the
    # credential is the ChatGPT subscription token materialized by
    # litellm.nix (never a stored API key).
    decisions-openai = {
      modelPrefix = "openai/";
      apiBase = null;
      apiKeyEnvVar = "OPENAI_API_KEY";
      allowedOpenAIParams = [ ];
      requiresClientSessionHeader = false;
    };
  };

  # One entry per client-callable id. Each deployment carries its own wire
  # mode, request defaults, effective limits, order, and weight; group
  # agreement is enforced by the validation unit. `reasoningEffortLevels` and
  # `smallDefault` are Fabro-surface extras.
  logicalModels = {
    # The OpenAI subscription answers while healthy; OpenCode Go is the
    # ordered fallback when the subscription deployment fails or cools down.
    gpt-6-luna = {
      displayName = "GPT-6 Luna (xhigh)";
      reasoningEffortLevels = [ "xhigh" ];
      deployments = [
        {
          provider = "chatgpt";
          upstreamModel = "gpt-6-luna";
          mode = "responses";
          requestDefaults = {
            reasoning_effort = "xhigh";
          };
          limits = {
            contextTokens = 1050000;
            maxOutputTokens = 128000;
          };
          order = 1;
          weight = 1;
        }
        {
          provider = "opencode-go";
          upstreamModel = "gpt-6-luna";
          mode = "responses";
          requestDefaults = {
            reasoning_effort = "xhigh";
          };
          limits = {
            contextTokens = 1050000;
            maxOutputTokens = 128000;
          };
          order = 2;
          weight = 1;
        }
      ];
    };

    gpt-6-luna-decisions = {
      displayName = "GPT-6 Luna (Decisions)";
      # Gateway-only: the judge hub selects it through judge-openai, but it
      # must not appear as a chat model in the Fabro or OpenCode projections.
      decisionsOnly = true;
      deployments = [
        {
          provider = "decisions-openai";
          upstreamModel = "gpt-6-luna";
          mode = "evaluation";
          requestDefaults = { };
          limits = {
            # judge-openai reports the Decisions model's 922k-token input
            # window.
            contextTokens = 922000;
            maxOutputTokens = 128000;
          };
          weight = 1;
        }
      ];
    };

    gpt-6-luna-none = {
      displayName = "GPT-6 Luna (no thinking)";
      deployments = [
        {
          provider = "chatgpt";
          upstreamModel = "gpt-6-luna";
          mode = "responses";
          requestDefaults = {
            reasoning_effort = "none";
          };
          limits = {
            contextTokens = 1050000;
            maxOutputTokens = 128000;
          };
          weight = 1;
        }
      ];
    };

    gpt-6-astra = {
      displayName = "GPT-6 Astra (xhigh)";
      reasoningEffortLevels = [ "xhigh" ];
      deployments = [
        {
          provider = "chatgpt";
          upstreamModel = "gpt-6-astra";
          mode = "responses";
          requestDefaults = {
            reasoning_effort = "xhigh";
          };
          limits = {
            contextTokens = 1050000;
            maxOutputTokens = 128000;
          };
          weight = 1;
        }
      ];
    };

    "gpt-6.1-sol" = {
      displayName = "GPT-6.1 Sol (xhigh)";
      reasoningEffortLevels = [ "xhigh" ];
      deployments = [
        {
          provider = "chatgpt";
          upstreamModel = "gpt-6.1-sol";
          mode = "responses";
          requestDefaults = {
            reasoning_effort = "xhigh";
          };
          limits = {
            contextTokens = 1050000;
            maxOutputTokens = 128000;
          };
          weight = 1;
        }
      ];
    };

    # The newest Sol/Astra generations are ChatGPT-only: OpenCode Go's model
    # list stops at `gpt-6-luna`, and a Go request for a 6.2 id is rejected
    # with "isn't included in OpenCode Go". They get no ordered sibling, so a
    # failed subscription call is the only outage signal the client sees.
    "gpt-6.2-sol" = {
      displayName = "GPT-6.2 Sol (xhigh)";
      reasoningEffortLevels = [ "xhigh" ];
      deployments = [
        {
          provider = "chatgpt";
          upstreamModel = "gpt-6.2-sol";
          mode = "responses";
          requestDefaults = {
            reasoning_effort = "xhigh";
          };
          limits = {
            contextTokens = 1050000;
            maxOutputTokens = 128000;
          };
          weight = 1;
        }
      ];
    };

    "gpt-6.2-astra" = {
      displayName = "GPT-6.2 Astra (xhigh)";
      reasoningEffortLevels = [ "xhigh" ];
      deployments = [
        {
          provider = "chatgpt";
          upstreamModel = "gpt-6.2-astra";
          mode = "responses";
          requestDefaults = {
            reasoning_effort = "xhigh";
          };
          limits = {
            contextTokens = 1050000;
            maxOutputTokens = 128000;
          };
          weight = 1;
        }
      ];
    };

    "deepseek-v4.1-flash" = {
      displayName = "DeepSeek V4.1 Flash";
      smallDefault = true;
      deployments = [
        {
          provider = "opencode-go";
          upstreamModel = "deepseek-v4.1-flash";
          mode = "chat";
          requestDefaults = { };
          limits = {
            contextTokens = 1000000;
            maxOutputTokens = 384000;
          };
          weight = 1;
        }
      ];
    };

    "deepseek-v4-pro" = {
      displayName = "DeepSeek V4 Pro";
      reasoningEffortLevels = [
        "high"
        "max"
      ];
      deployments = [
        {
          provider = "opencode-go";
          upstreamModel = "deepseek-v4-pro";
          mode = "chat";
          requestDefaults = { };
          limits = {
            contextTokens = 1000000;
            maxOutputTokens = 384000;
          };
          weight = 1;
        }
      ];
    };

    "glm-5.3" = {
      displayName = "GLM-5.3";
      reasoningEffortLevels = [
        "low"
        "high"
        "max"
      ];
      deployments = [
        {
          provider = "opencode-go";
          upstreamModel = "glm-5.3";
          mode = "chat";
          requestDefaults = { };
          limits = {
            contextTokens = 1000000;
            maxOutputTokens = 131072;
          };
          weight = 1;
        }
      ];
    };

    "glm-5.3-flash" = {
      displayName = "GLM-5.3 Flash";
      reasoningEffortLevels = [
        "low"
        "high"
        "max"
      ];
      deployments = [
        {
          provider = "opencode-go";
          upstreamModel = "glm-5.3-flash";
          mode = "chat";
          requestDefaults = { };
          limits = {
            contextTokens = 1000000;
            maxOutputTokens = 131072;
          };
          weight = 1;
        }
      ];
    };

    "glm-5.4" = {
      displayName = "GLM-5.4";
      reasoningEffortLevels = [
        "low"
        "high"
        "max"
      ];
      deployments = [
        {
          provider = "opencode-go";
          upstreamModel = "glm-5.4";
          mode = "chat";
          requestDefaults = { };
          limits = {
            contextTokens = 1000000;
            maxOutputTokens = 131072;
          };
          weight = 1;
        }
      ];
    };

    "kimi-k3" = {
      displayName = "Kimi K3";
      reasoningEffortLevels = [ "max" ];
      deployments = [
        {
          provider = "opencode-go";
          upstreamModel = "kimi-k3";
          mode = "chat";
          requestDefaults = { };
          limits = {
            contextTokens = 1048576;
            maxOutputTokens = 1048576;
          };
          weight = 1;
        }
      ];
    };

    "kimi-k3.1-pro" = {
      displayName = "Kimi K3.1 Pro";
      reasoningEffortLevels = [
        "low"
        "high"
        "max"
      ];
      deployments = [
        {
          provider = "opencode-go";
          upstreamModel = "kimi-k3.1-pro";
          mode = "chat";
          requestDefaults = { };
          limits = {
            contextTokens = 1048576;
            maxOutputTokens = 1048576;
          };
          weight = 1;
        }
      ];
    };

    beam-free = {
      displayName = "Beam Free";
      deployments = [
        {
          provider = "opencode-go";
          upstreamModel = "beam-free";
          mode = "chat";
          requestDefaults = { };
          limits = {
            contextTokens = 1048576;
            maxOutputTokens = 131072;
          };
          weight = 1;
        }
      ];
    };

    omen-alpha = {
      displayName = "Omen Alpha";
      deployments = [
        {
          provider = "opencode-go";
          upstreamModel = "omen-alpha";
          mode = "chat";
          requestDefaults = { };
          limits = {
            contextTokens = 500000;
            maxOutputTokens = 128000;
          };
          weight = 1;
        }
      ];
    };

    "longcat-2.0" = {
      displayName = "LongCat 2.0";
      deployments = [
        {
          provider = "opencode-go";
          upstreamModel = "longcat-2.0";
          mode = "chat";
          requestDefaults = { };
          limits = {
            contextTokens = 1000000;
            maxOutputTokens = 131072;
          };
          weight = 1;
        }
      ];
    };

    big-pickle = {
      displayName = "Big Pickle";
      deployments = [
        {
          provider = "opencode-zen";
          upstreamModel = "big-pickle";
          mode = "chat";
          requestDefaults = { };
          limits = {
            contextTokens = 200000;
            maxOutputTokens = 32000;
          };
          weight = 1;
        }
      ];
    };
  };

  defaultModel = "deepseek-v4.1-flash";

  # Validate and normalize one table pair, failing evaluation before any
  # projection is constructed. Exported so routing checks can feed it fixture
  # tables that are deliberately incomplete or contradictory.
  mkCatalog =
    {
      providers,
      logicalModels,
      defaultModel,
    }:
    let
      fail = message: throw "litellm-catalog: ${message}";

      providerNames = lib.attrNames providers;

      requiredDeploymentFields = [
        "provider"
        "upstreamModel"
        "mode"
        "limits.contextTokens"
        "limits.maxOutputTokens"
      ];

      agreementFields = [
        "mode"
        "requestDefaults"
        "limits.contextTokens"
        "limits.maxOutputTokens"
      ];

      hasPath =
        value: segments:
        segments == [ ]
        || (
          builtins.isAttrs value
          && builtins.hasAttr (builtins.head segments) value
          && hasPath value.${builtins.head segments} (builtins.tail segments)
        );

      hasField = deployment: field: hasPath deployment (lib.splitString "." field);

      deploymentId = logicalId: deployment: "${logicalId}@${deployment.provider or "unknown"}";

      forceAll = checks: lib.foldl' (acc: check: builtins.seq check acc) null checks;

      assertRequiredFields =
        logicalId: deployment:
        let
          missing = lib.findFirst (field: !(hasField deployment field)) null requiredDeploymentFields;
        in
        if missing == null then
          deployment
        else
          fail "logical model '${logicalId}' deployment '${deploymentId logicalId deployment}' is missing field '${missing}'";

      assertKnownProvider =
        logicalId: deployment:
        if builtins.elem deployment.provider providerNames then
          deployment
        else
          fail "logical model '${logicalId}' deployment '${deploymentId logicalId deployment}' names unknown provider '${deployment.provider}'";

      assertOrder =
        logicalId: deployment:
        let
          order = deployment.order or 1;
        in
        if builtins.isInt order && order >= 1 then
          deployment
        else
          fail "logical model '${logicalId}' deployment '${deploymentId logicalId deployment}' must set an integer order of at least 1";

      findDuplicateId =
        ids:
        (lib.foldl'
          (
            state: id:
            if state.found != null then
              state
            else if builtins.elem id state.seen then
              state // { found = id; }
            else
              state // { seen = state.seen ++ [ id ]; }
          )
          {
            seen = [ ];
            found = null;
          }
          ids
        ).found;

      assertNoDuplicateIds =
        logicalId: ids:
        let
          duplicate = findDuplicateId ids;
        in
        if duplicate == null then
          true
        else
          fail "logical model '${logicalId}' has duplicate deployment id '${duplicate}'";

      forbiddenIdToken =
        logicalId:
        if lib.hasInfix "/" logicalId then
          "/"
        else
          lib.findFirst (token: lib.hasInfix token logicalId) null providerNames;

      normalizeDeployment =
        deployment:
        deployment
        // {
          requestDefaults = deployment.requestDefaults or { };
          order = deployment.order or 1;
          weight = deployment.weight or 1;
        };

      agreementValue =
        deployment: field:
        if field == "mode" then
          deployment.mode
        else if field == "requestDefaults" then
          deployment.requestDefaults
        else if field == "limits.contextTokens" then
          deployment.limits.contextTokens
        else
          deployment.limits.maxOutputTokens;

      checkAgreement =
        logicalId: first: firstId: deployment: id:
        let
          disagreement = lib.findFirst (
            field: agreementValue first field != agreementValue deployment field
          ) null agreementFields;
        in
        if disagreement == null then
          true
        else
          fail "logical model '${logicalId}' deployments '${firstId}' and '${id}' disagree on '${disagreement}'";

      validateLogicalModel =
        logicalId: model:
        let
          deployments = model.deployments or [ ];
          ids = map (deploymentId logicalId) deployments;
          normalized = map normalizeDeployment deployments;
          checks =
            map (assertRequiredFields logicalId) deployments
            ++ map (assertKnownProvider logicalId) deployments
            ++ map (assertOrder logicalId) deployments
            ++ [ (assertNoDuplicateIds logicalId ids) ]
            ++ builtins.genList (
              index:
              checkAgreement logicalId (builtins.head normalized) (builtins.head ids) (builtins.elemAt normalized
                (index + 1)
              ) (builtins.elemAt ids (index + 1))
            ) (builtins.length normalized - 1);
        in
        if deployments == [ ] then
          fail "logical model '${logicalId}' has no deployments"
        else if forbiddenIdToken logicalId != null then
          fail "logical model '${logicalId}' must not contain provider or path token '${forbiddenIdToken logicalId}'"
        else
          builtins.seq (forceAll checks) (
            model
            // {
              displayName = model.displayName or logicalId;
              deployments = normalized;
            }
          );

      normalizedLogicalModels = lib.mapAttrs (
        logicalId: model: validateLogicalModel logicalId model
      ) logicalModels;

      # Decisions-only gateway entries are reachable through their dedicated
      # API route (judge-openai) and are not chat models for Fabro/OpenCode.
      clientFacingLogicalModels = lib.filterAttrs (
        _: model: !(model.decisionsOnly or false)
      ) normalizedLogicalModels;

      clientLogicalIds = lib.attrNames clientFacingLogicalModels;

      validateAll =
        tables: builtins.all (logicalId: builtins.isAttrs tables.${logicalId}) (lib.attrNames tables);

      logicalIds = lib.attrNames normalizedLogicalModels;

      mkGatewayRecord =
        logicalId: deployment:
        let
          provider = providers.${deployment.provider};
        in
        {
          model_name = logicalId;
          model_info = {
            id = deploymentId logicalId deployment;
            inherit (deployment) mode;
            max_input_tokens = deployment.limits.contextTokens;
            max_output_tokens = deployment.limits.maxOutputTokens;
          };
          litellm_params = {
            model = "${provider.modelPrefix}${deployment.upstreamModel}";
          }
          // lib.optionalAttrs (provider.apiBase != null) {
            api_base = provider.apiBase;
          }
          // lib.optionalAttrs (provider.apiKeyEnvVar != null) {
            api_key = "os.environ/${provider.apiKeyEnvVar}";
          }
          // deployment.requestDefaults
          // {
            allowed_openai_params = provider.allowedOpenAIParams;
            inherit (deployment) order weight;
          };
        };

      modelList = builtins.concatMap (
        logicalId: map (mkGatewayRecord logicalId) normalizedLogicalModels.${logicalId}.deployments
      ) logicalIds;

      requiresClientSessionHeader =
        logicalId:
        lib.any (
          deployment: providers.${deployment.provider}.requiresClientSessionHeader
        ) normalizedLogicalModels.${logicalId}.deployments;

      forwardClientHeaders = builtins.filter requiresClientSessionHeader logicalIds;

      maxGroupSize = lib.foldl' (
        acc: logicalId:
        let
          size = builtins.length normalizedLogicalModels.${logicalId}.deployments;
        in
        if size > acc then size else acc
      ) 0 logicalIds;

      mkOpenCodeRecord = _logicalId: model: {
        name = model.displayName;
      };

      openCode = {
        inherit defaultModel;
        models = lib.mapAttrs mkOpenCodeRecord clientFacingLogicalModels;
      };

      mkFabroRecord =
        logicalId: model:
        let
          deployment = builtins.head model.deployments;
          effortLevels = model.reasoningEffortLevels or [ ];
        in
        {
          display_name = model.displayName;
          api_model = logicalId;
          limits = {
            context_tokens = deployment.limits.contextTokens;
            max_output_tokens = deployment.limits.maxOutputTokens;
          };
          capabilities = {
            text = true;
            tools = true;
            reasoning = true;
            caching = true;
            cache_routing = true;
          }
          // lib.optionalAttrs (effortLevels != [ ]) {
            reasoning_effort = builtins.listToAttrs (
              map (level: {
                name = level;
                value = true;
              }) effortLevels
            );
          };
        }
        // lib.optionalAttrs (model.smallDefault or false) {
          small_default = true;
        };

      fabro = {
        inherit defaultModel;
        models = lib.mapAttrs mkFabroRecord clientFacingLogicalModels;
      };
    in
    builtins.seq (validateAll normalizedLogicalModels) (
      if !(builtins.hasAttr defaultModel normalizedLogicalModels) then
        fail "default model '${defaultModel}' is not a logical model"
      else
        {
          inherit
            modelList
            forwardClientHeaders
            logicalIds
            clientLogicalIds
            maxGroupSize
            openCode
            fabro
            ;
          tables = {
            inherit providers;
            logicalModels = normalizedLogicalModels;
            inherit defaultModel;
          };
        }
    );
in
{
  inherit mkCatalog;
  catalog = mkCatalog { inherit providers logicalModels defaultModel; };
}
