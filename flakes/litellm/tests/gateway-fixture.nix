# Local NixOS gateway fixture: evaluates the moved gateway module against a
# neutral sops template stub and asserts the rendered proxy contract without a
# root host, credential value, or database.
{
  lib,
  config,
  catalog,
}:
let
  fail = message: throw "litellm-gateway-fixture: ${message}";

  settings = config.services.litellm.settings;
  unit = config.systemd.services.litellm;
  inherit (unit) serviceConfig;
  router = settings.router_settings;
  environment = config.services.litellm.environment;
  stateDir = config.services.litellm.stateDir;
  execStart = toString (serviceConfig.ExecStart or "");
  environmentFile = serviceConfig.EnvironmentFile or [ ];
  tokenUnit = config.systemd.services.litellm-chatgpt-token or { };
  refreshUnit = config.systemd.services.litellm-chatgpt-token-refresh or { };
  refreshTimer = config.systemd.timers.litellm-chatgpt-token-refresh or { };
  refreshPath = config.systemd.paths.litellm-chatgpt-token-refresh or { };

  checks = {
    enabled = config.services.litellm.enable;
    listen = config.services.litellm.host == "127.0.0.1" && config.services.litellm.port == 4000;

    modelList = settings.model_list == catalog.modelList;
    modelOrder = builtins.all (
      model: builtins.isInt (model.litellm_params.order or null) && model.litellm_params.order >= 1
    ) settings.model_list;
    forwarding =
      settings.litellm_settings.model_group_settings.forward_client_headers_to_llm_api
      == catalog.forwardClientHeaders;
    callbacks =
      settings.litellm_settings.callbacks == [ "litellm_affinity_bridge.proxy_handler_instance" ];

    routerPolicy =
      router.routing_strategy == "simple-shuffle"
      && router.optional_pre_call_checks == [ "session_affinity" ]
      && router.deployment_affinity_ttl_seconds == 21600
      && router.num_retries == 0
      && router.enable_weighted_failover == true
      && router.allowed_fails == 0
      && router.cooldown_time == 60
      && router.max_fallbacks == catalog.maxGroupSize - 1;
    routerNoCrossModelFallbacks =
      !(router ? fallbacks) && !(router ? context_window_fallbacks) && !(router ? model_group_alias);

    packageName = (config.services.litellm.package.pname or "") == "litellm";
    execStartConfig =
      lib.hasInfix "--config" execStart
      && lib.hasInfix "/config.yaml" execStart
      && lib.hasInfix "--host \"127.0.0.1\" --port 4000" execStart;
    healthGate = serviceConfig.ExecStartPost or "" != "";

    environment =
      environment.PYTHONPATH or "" != ""
      && environment.PYTHONDONTWRITEBYTECODE == "1"
      && (environment.HOME or null) == stateDir;
    environmentFile =
      builtins.length environmentFile == 2
      && lib.hasInfix "litellm-env" (builtins.head environmentFile)
      && builtins.elem "-${stateDir}/openai.env" environmentFile;

    tokenOrdering =
      builtins.elem "litellm.service" (tokenUnit.before or [ ])
      && builtins.elem "litellm-chatgpt-token.service" (unit.wants or [ ])
      && builtins.elem "litellm-chatgpt-token.service" (unit.after or [ ]);
    refreshTimer =
      (refreshUnit.serviceConfig.Type or "") == "oneshot"
      && builtins.elem "timers.target" (refreshTimer.wantedBy or [ ])
      && (refreshTimer.timerConfig.OnCalendar or "") == "hourly"
      && builtins.elem "paths.target" (refreshPath.wantedBy or [ ])
      && lib.hasInfix "auth.json" (refreshPath.pathConfig.PathChanged or "");

    loginHelperInstalled = builtins.any (
      package: (package.name or "") == "litellm-chatgpt-login"
    ) config.environment.systemPackages;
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
