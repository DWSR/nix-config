# Local catalog fixture: validates the real catalog projection and the pure
# `mkCatalog` constructor with small neutral tables. No root flake, host,
# credential, or derivation is involved.
{
  lib,
  mkCatalog,
  catalog,
}:
let
  fail = message: throw "litellm-catalog-fixture: ${message}";

  providers = {
    p = {
      modelPrefix = "p/";
      apiBase = null;
      apiKeyEnvVar = null;
      allowedOpenAIParams = [ "reasoning_effort" ];
      requiresClientSessionHeader = false;
    };
    q = {
      modelPrefix = "q/";
      apiBase = "https://q.example/v1";
      apiKeyEnvVar = "Q_API_KEY";
      allowedOpenAIParams = [ "reasoning_effort" ];
      requiresClientSessionHeader = true;
    };
  };

  deployment =
    provider: extra:
    {
      inherit provider;
      upstreamModel = "upstream-model";
      mode = "chat";
      requestDefaults = { };
      limits = {
        contextTokens = 1000;
        maxOutputTokens = 100;
      };
    }
    // extra;

  mk = logicalModels: defaultModel: mkCatalog { inherit providers logicalModels defaultModel; };

  rejects = expression: !(builtins.tryEval (builtins.deepSeq expression true)).success;

  valid = mk { foo.deployments = [ (deployment "p" { }) ]; } "foo";

  checks = {
    defaultModel = catalog.tables.defaultModel == "deepseek-v4.1-flash";

    logicalIds =
      catalog.logicalIds == [
        "beam-free"
        "big-pickle"
        "deepseek-v4-pro"
        "deepseek-v4.1-flash"
        "glm-5.3"
        "glm-5.3-flash"
        "glm-5.4"
        "gpt-6-astra"
        "gpt-6-luna"
        "gpt-6-luna-decisions"
        "gpt-6-luna-none"
        "gpt-6.1-sol"
        "gpt-6.2-astra"
        "gpt-6.2-sol"
        "kimi-k3"
        "kimi-k3.1-pro"
        "longcat-2.0"
        "omen-alpha"
      ];

    clientLogicalIds =
      catalog.clientLogicalIds == builtins.filter (id: id != "gpt-6-luna-decisions") catalog.logicalIds;

    modelListSize = builtins.length catalog.modelList == 19;
    maxGroupSize = catalog.maxGroupSize == 2;

    forwardClientHeaders =
      catalog.forwardClientHeaders == [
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

    decisionsOnlyIsGatewayOnly =
      (catalog.openCode.models ? "gpt-6-luna-decisions") == false
      && (catalog.fabro.models ? "gpt-6-luna-decisions") == false;

    clientDefaults =
      catalog.openCode.defaultModel == catalog.tables.defaultModel
      && catalog.fabro.defaultModel == catalog.tables.defaultModel;

    smallDefault = catalog.fabro.models."deepseek-v4.1-flash".small_default or false;

    validFixture = valid.logicalIds == [ "foo" ] && builtins.length valid.modelList == 1;

    rejectUnknownProvider = rejects (mk { foo.deployments = [ (deployment "nope" { }) ]; } "foo");
    rejectMissingField = rejects (
      mk { foo.deployments = [ (deployment "p" { limits = { }; }) ]; } "foo"
    );
    rejectDisagreement = rejects (
      mk {
        foo.deployments = [
          (deployment "p" { })
          (deployment "q" { mode = "responses"; })
        ];
      } "foo"
    );
    rejectDuplicateDeployment = rejects (
      mk {
        foo.deployments = [
          (deployment "p" { })
          (deployment "p" { })
        ];
      } "foo"
    );
    rejectNoDeployments = rejects (mk { foo = { }; } "foo");
    rejectProviderToken = rejects (mk { pfoo.deployments = [ (deployment "p" { }) ]; } "pfoo");
  };

  failed = lib.filter (name: checks.${name} != true) (lib.attrNames checks);
in
if failed != [ ] then
  fail "failed checks: ${lib.concatStringsSep ", " failed}"
else
  {
    inherit checks;
    report = checks;
  }
