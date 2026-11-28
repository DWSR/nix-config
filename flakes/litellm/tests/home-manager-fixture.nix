# Local Home Manager render fixture: evaluates the moved HM module against a
# minimal neutral fixture (fake keychain option, fixture settings) and asserts
# the launchd agent, wrapper/config wiring, and activation contract. No root
# flake or switched host is involved.
{
  lib,
  config,
  sourceText,
}:
let
  fail = message: throw "litellm-home-manager-fixture: ${message}";

  cfg = config.programs.litellm;
  agent = config.launchd.agents.litellm or null;
  activation = config.home.activation.litellmState or null;
  settingsFile = cfg._settingsFile;
  wrapper = cfg._wrapper;
  environment = agent.config.EnvironmentVariables or { };
  pathComponents = builtins.length (lib.splitString ":" (environment.PATH or ""));

  checks = {
    enabled = cfg.enable;
    agentPresent = agent != null;
    label = (agent.config.Label or "") == "dev.dwsr.litellm";
    programArguments =
      map toString (agent.config.ProgramArguments or [ ]) == [ "${wrapper}/bin/litellm-launchd-wrapper" ];
    runAtLoad = agent.config.RunAtLoad or false;
    keepAlive = agent.config.KeepAlive or false;

    environment =
      (environment.LITELLM_NON_ROOT or "") == "true"
      && lib.hasInfix "/.local/state/litellm/ui" (environment.LITELLM_UI_PATH or "")
      && lib.hasInfix "/.local/state/litellm/tiktoken-cache" (environment.CUSTOM_TIKTOKEN_CACHE_DIR or "")
      && !(environment ? LITELLM_MASTER_KEY)
      && pathComponents == 6;
    logPaths =
      lib.hasSuffix "/Library/Logs/litellm/litellm.log" (agent.config.StandardOutPath or "")
      && lib.hasSuffix "/Library/Logs/litellm/litellm.error.log" (agent.config.StandardErrorPath or "");

    settingsRendered = settingsFile != null;
    wrapperRendered = wrapper != null;
    configFile = config.xdg.configFile."litellm/config.yaml".source or null == settingsFile;

    activationPresent = activation != null;
    activationAfter = (activation.after or [ ]) == [ "writeBoundary" ];
    activationCreatesState =
      lib.hasInfix "mkdir -p" activation.data
      && lib.hasInfix "tiktoken-cache" activation.data
      && lib.hasInfix "litellm-config.yaml" activation.data;

    packages =
      builtins.any (package: (package.pname or "") == "litellm") config.home.packages
      && builtins.elem "litellm-chatgpt-login" (map (package: package.name or "") config.home.packages);

    wrapperResolvesKeychain = lib.hasInfix "find-generic-password -s mcpproxy -a" sourceText;
    sourceHasNoSecretLiteral = !(lib.hasInfix "sk-" sourceText);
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
