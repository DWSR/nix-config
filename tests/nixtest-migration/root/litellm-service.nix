# Root-owned LiteLLM service render Nixtest cases (spec
# nixtest-root-contracts, task 2.7; Requirements 1.1-1.4, 2.1, 3.1-3.3, 4.1-4.4,
# 5.1-5.3).
#
# The subjects are the real `flakes/litellm/home-manager.nix` module evaluated
# through the wrapper-supplied `mkHome` fixture (locked home-manager/nixpkgs
# inputs, the fixed-packages overlay, and a stand-in home.mcp.keychainSecrets
# option) plus the actual `nixosConfigurations.fabro-vm` guest service. The
# cases compare the declared launchd agent, wrapper text, rendered settings,
# activation script, and guest model list. Credential values stay out of the
# plist, wrapper, and settings; only Keychain/env references appear. The three
# negative evaluator cases run through the lazy app
# `nixtest-eval-root-litellm-service`.
{
  lib,
  root,
  guest,
  mkHome,
  ...
}:
let
  inherit (lib)
    hasInfix
    hasSuffix
    ;

  search = pattern: text: builtins.length (builtins.split pattern text) > 1;

  litellmUser = "litellm-test";
  litellmHome = "/Users/${litellmUser}";
  litellmStateDir = "${litellmHome}/.local/state/litellm";
  litellmConfigPath = "${litellmHome}/.config/litellm/config.yaml";
  litellmLogDir = "${litellmHome}/Library/Logs/litellm";

  count =
    needle: text:
    let
      pieces = builtins.filter builtins.isString (builtins.split (lib.escapeRegex needle) text);
    in
    builtins.length pieces - 1;

  agentOf = config: config.launchd.agents.litellm or null;
  activationOf = config: config.home.activation.litellmState or null;
  wrapperOf =
    config:
    if config.programs.litellm._wrapper != null then
      builtins.readFile (config.programs.litellm._wrapper + "/bin/litellm-launchd-wrapper")
    else
      null;
  settingsOf =
    config:
    if config.programs.litellm._settingsFile != null then
      builtins.readFile config.programs.litellm._settingsFile
    else
      null;

  minimalSettings = {
    model_list = [
      {
        model_name = "chatgpt/gpt-5.4";
        model_info.mode = "responses";
        litellm_params.model = "chatgpt/gpt-5.4";
      }
    ];
  };

  defaultHome = mkHome {
    extraModules = [
      {
        programs.litellm.enable = true;
        programs.litellm.settings = minimalSettings;
      }
    ];
  };

  providerHome = mkHome {
    keychainSecrets = {
      "litellm-master-key" = "fixture-placeholder";
      "opencode-api-key" = "fixture-placeholder";
    };
    extraModules = [
      {
        programs.litellm.enable = true;
        programs.litellm.settings.model_list = [
          {
            model_name = "opencode-go/glm-5.3-flash";
            litellm_params.model = "openai/glm-5.3-flash";
          }
        ];
        programs.litellm.providerKeys.OPENCODE_API_KEY = "opencode-api-key";
      }
    ];
  };

  noAuthHome = mkHome {
    extraModules = [
      {
        programs.litellm.enable = true;
        programs.litellm.masterKeyReference = null;
        programs.litellm.settings.model_list = [
          {
            model_name = "m";
            litellm_params.model = "openai/m";
          }
        ];
      }
    ];
  };

  customHome = mkHome {
    extraModules = [
      {
        programs.litellm.enable = true;
        programs.litellm.host = "127.0.0.1";
        programs.litellm.port = 4777;
        programs.litellm.extraArgs = [ "--detailed_debug" ];
        programs.litellm.settings.model_list = [
          {
            model_name = "m";
            litellm_params.model = "openai/m";
          }
        ];
      }
    ];
  };

  settingsHome = mkHome {
    extraModules = [
      {
        programs.litellm.enable = true;
        programs.litellm.settings = {
          model_list = [
            {
              model_name = "chatgpt/gpt-5.4";
              model_info.mode = "responses";
              litellm_params.model = "chatgpt/gpt-5.4";
            }
            {
              model_name = "opencode-go/glm-5.3-flash";
              litellm_params.model = "openai/glm-5.3-flash";
              litellm_params.api_base = "https://opencode.ai/zen/go/v1";
              litellm_params.api_key = "os.environ/OPENCODE_API_KEY";
            }
          ];
        };
      }
    ];
  };

  disabledHome = mkHome { extraModules = [ ]; };

  defaultAgent = agentOf defaultHome;
  defaultEnvironment = defaultAgent.config.EnvironmentVariables;
  defaultPath = lib.splitString ":" defaultEnvironment.PATH;
  defaultWrapper = wrapperOf defaultHome;

  providerWrapper = wrapperOf providerHome;

  noAuthWrapper = wrapperOf noAuthHome;

  customWrapper = wrapperOf customHome;

  settingsText = settingsOf settingsHome;

  defaultActivation = activationOf defaultHome;
  activationText = defaultActivation.data;
  activationFirstLine = builtins.head (lib.splitString "\n" activationText);

  guestModelList = guest.services.litellm.settings.model_list;
  deploymentStatus = builtins.listToAttrs (
    map (deployment: {
      name = deployment.model_info.id;
      value = {
        modelName = deployment.model_name;
        allowsReasoningEffort = builtins.elem "reasoning_effort" (
          deployment.litellm_params.allowed_openai_params or [ ]
        );
        defaultEffort = deployment.litellm_params.reasoning_effort or null;
        mode = deployment.model_info.mode or null;
        apiBase = deployment.litellm_params.api_base or null;
        apiKey = deployment.litellm_params.api_key or null;
        headers = deployment.litellm_params.extra_headers or null;
      };
    }) guestModelList
  );
  guestModelNames = map (deployment: deployment.model_name) guestModelList;
  guestDeploymentIds = builtins.attrNames deploymentStatus;
  guestForwarding =
    guest.services.litellm.settings.litellm_settings.model_group_settings.forward_client_headers_to_llm_api;
  guestSettingsText = builtins.toJSON guest.services.litellm.settings;
  deployment = id: deploymentStatus.${id};
in
{
  suites."root/litellm-service".tests = [
    {
      name = "helper evaluates repository expressions without host side effects";
      type = "unit";
      expected = {
        hasDarwinConfigurations = true;
        hasPersonalHost = true;
      };
      actual = {
        hasDarwinConfigurations = root ? darwinConfigurations;
        hasPersonalHost = root.darwinConfigurations ? "Brandons-MacBook-Pro";
      };
    }
    {
      name = "default configuration registers the launchd agent on litellm defaults";
      type = "unit";
      expected = {
        hasAgent = true;
        agentEnable = true;
        label = "dev.dwsr.litellm";
        programArgumentMatchesWrapper = true;
        programArgumentTail = [ ];
        runAtLoad = true;
        keepAlive = true;
        environment = {
          LITELLM_NON_ROOT = "true";
          LITELLM_UI_PATH = "${litellmStateDir}/ui";
          CUSTOM_TIKTOKEN_CACHE_DIR = "${litellmStateDir}/tiktoken-cache";
          LITELLM_DONT_SHOW_FEEDBACK_BOX = "true";
          DO_NOT_TRACK = "1";
        };
        hasMasterKeyEnvironment = false;
        pathComponentCount = 6;
        pathHeadMatchesHomeManagerPath = true;
        pathTail = [
          "/usr/local/bin"
          "/usr/bin"
          "/bin"
          "/usr/sbin"
          "/sbin"
        ];
        standardOutPath = "${litellmLogDir}/litellm.log";
        standardErrorPath = "${litellmLogDir}/litellm.error.log";
      };
      actual = {
        hasAgent = defaultHome.launchd.agents ? litellm;
        agentEnable = defaultAgent.enable;
        label = defaultAgent.config.Label;
        programArgumentMatchesWrapper = hasSuffix "/bin/litellm-launchd-wrapper" (
          builtins.head defaultAgent.config.ProgramArguments
        );
        programArgumentTail = builtins.tail defaultAgent.config.ProgramArguments;
        runAtLoad = defaultAgent.config.RunAtLoad;
        keepAlive = defaultAgent.config.KeepAlive;
        environment = {
          LITELLM_NON_ROOT = defaultEnvironment.LITELLM_NON_ROOT or null;
          LITELLM_UI_PATH = defaultEnvironment.LITELLM_UI_PATH or null;
          CUSTOM_TIKTOKEN_CACHE_DIR = defaultEnvironment.CUSTOM_TIKTOKEN_CACHE_DIR or null;
          LITELLM_DONT_SHOW_FEEDBACK_BOX = defaultEnvironment.LITELLM_DONT_SHOW_FEEDBACK_BOX or null;
          DO_NOT_TRACK = defaultEnvironment.DO_NOT_TRACK or null;
        };
        hasMasterKeyEnvironment = defaultEnvironment ? LITELLM_MASTER_KEY;
        pathComponentCount = builtins.length defaultPath;
        pathHeadMatchesHomeManagerPath =
          hasInfix "home-manager-path" (builtins.head defaultPath)
          && hasSuffix "/bin" (builtins.head defaultPath);
        pathTail = lib.drop 1 defaultPath;
        standardOutPath = defaultAgent.config.StandardOutPath;
        standardErrorPath = defaultAgent.config.StandardErrorPath;
      };
    }
    {
      name = "wrapper resolves the master key and invokes litellm with the managed config";
      type = "unit";
      expected = {
        resolvesMasterKey = true;
        exportsMasterKey = true;
        emptyReadGuard = true;
        abortsBeforeStart = true;
        execLine = true;
        hasProviderKeyReference = false;
        hasSecretLiteral = false;
      };
      actual = {
        resolvesMasterKey = hasInfix "-s mcpproxy -a litellm-master-key" defaultWrapper;
        exportsMasterKey = hasInfix "export LITELLM_MASTER_KEY" defaultWrapper;
        emptyReadGuard = hasInfix "[ -z \"\${LITELLM_MASTER_KEY:-}\" ]" defaultWrapper;
        abortsBeforeStart = hasInfix "exit 1" defaultWrapper;
        execLine =
          hasInfix "exec " defaultWrapper
          && hasInfix "/bin/litellm --config ${litellmConfigPath} --host 127.0.0.1 --port 4000" defaultWrapper;
        hasProviderKeyReference = hasInfix "OPENCODE_API_KEY" defaultWrapper;
        hasSecretLiteral = hasInfix "fixture-placeholder" defaultWrapper;
      };
    }
    {
      name = "wrapper exports providerKeys from the keychain with warn-not-fail semantics";
      type = "unit";
      expected = {
        findsProviderKey = true;
        exportsProviderKey = true;
        warning = true;
        warningCount = 1;
        fatalExitCount = 1;
        hasSecretLiteral = false;
      };
      actual = {
        findsProviderKey = hasInfix "OPENCODE_API_KEY=\"$(/usr/bin/security find-generic-password -s mcpproxy -a opencode-api-key" providerWrapper;
        exportsProviderKey = hasInfix "export OPENCODE_API_KEY" providerWrapper;
        warning = hasInfix "WARNING: opencode-api-key unavailable" providerWrapper;
        warningCount = count "WARNING:" providerWrapper;
        fatalExitCount = count "exit 1" providerWrapper;
        hasSecretLiteral = hasInfix "fixture-placeholder" providerWrapper;
      };
    }
    {
      name = "masterKeyReference = null runs the proxy without auth plumbing";
      type = "unit";
      expected = {
        hasMasterKeyPlumbing = false;
      };
      actual = {
        hasMasterKeyPlumbing = hasInfix "LITELLM_MASTER_KEY" noAuthWrapper;
      };
    }
    {
      name = "custom host, port, and extraArgs reach the wrapper exec line";
      type = "unit";
      expected = {
        customExecLine = true;
      };
      actual = {
        customExecLine = hasInfix "--host 127.0.0.1 --port 4777 --detailed_debug" customWrapper;
      };
    }
    {
      name = "settings render as YAML at the managed config path";
      type = "unit";
      expected = {
        hasConfigFile = true;
        configFileSourceMatchesSettings = true;
        hasModelList = true;
        chatgptModel = true;
        responsesMode = true;
        opencodeModel = true;
        environmentReference = true;
        hasSecretLiteral = false;
      };
      actual = {
        hasConfigFile = settingsHome.xdg.configFile ? "litellm/config.yaml";
        configFileSourceMatchesSettings =
          settingsHome.xdg.configFile."litellm/config.yaml".source
          == settingsHome.programs.litellm._settingsFile;
        hasModelList = hasInfix "model_list:" settingsText;
        chatgptModel = hasInfix "model_name: chatgpt/gpt-5.4" settingsText;
        responsesMode = hasInfix "mode: responses" settingsText;
        opencodeModel = hasInfix "model_name: opencode-go/glm-5.3-flash" settingsText;
        environmentReference = hasInfix "api_key: os.environ/OPENCODE_API_KEY" settingsText;
        hasSecretLiteral = hasInfix "sk-" settingsText;
      };
    }
    {
      name = "activation creates state dirs, seeds tiktoken, and installs the config";
      type = "unit";
      expected = {
        present = true;
        after = [ "writeBoundary" ];
        firstLineCreatesStateDirs = true;
        createsLogDir = true;
        createsUiDir = true;
        createsTiktokenCacheDir = true;
        seedsTiktoken = true;
        installsManagedConfig = true;
        hasSecretLiteral = false;
      };
      actual = {
        present = defaultActivation != null;
        inherit (defaultActivation) after;
        firstLineCreatesStateDirs = hasInfix "run mkdir -p " activationFirstLine;
        createsLogDir = hasInfix "Library/Logs/litellm" activationText;
        createsUiDir = hasInfix ".local/state/litellm/ui" activationText;
        createsTiktokenCacheDir = hasInfix ".local/state/litellm/tiktoken-cache" activationText;
        seedsTiktoken = search "install -Dm0644 -T .* .*\\.local/state/litellm/tiktoken-cache/[0-9a-f]{40}" activationText;
        installsManagedConfig = search "install -Dm600 -T .*litellm-config\\.yaml.*\\.config/litellm/config\\.yaml" activationText;
        hasSecretLiteral = hasInfix "fixture-placeholder" activationText;
      };
    }
    {
      name = "disabled configuration registers no launchd agent";
      type = "unit";
      expected = {
        hasAgent = false;
        agent = null;
        activationPresent = false;
        hasConfigFile = false;
        wrapperText = null;
        settingsText = null;
      };
      actual = {
        hasAgent = disabledHome.launchd.agents ? litellm;
        agent = agentOf disabledHome;
        activationPresent = activationOf disabledHome != null;
        hasConfigFile = disabledHome.xdg.configFile ? "litellm/config.yaml";
        wrapperText = wrapperOf disabledHome;
        settingsText = settingsOf disabledHome;
      };
    }
    {
      name = "fabro-vm serves the catalog ids with dynamic session forwarding";
      type = "unit";
      expected = {
        modelNames = [
          "beam-free"
          "big-pickle"
          "deepseek-v4-pro"
          "deepseek-v4.1-flash"
          "glm-5.3"
          "glm-5.3-flash"
          "glm-5.4"
          "gpt-6-astra"
          "gpt-6-luna"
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
        deploymentIds = [
          "beam-free@opencode-go"
          "big-pickle@opencode-zen"
          "deepseek-v4-pro@opencode-go"
          "deepseek-v4.1-flash@opencode-go"
          "glm-5.3-flash@opencode-go"
          "glm-5.3@opencode-go"
          "glm-5.4@opencode-go"
          "gpt-6-astra@chatgpt"
          "gpt-6-luna-decisions@decisions-openai"
          "gpt-6-luna-none@chatgpt"
          "gpt-6-luna@chatgpt"
          "gpt-6-luna@opencode-go"
          "gpt-6.1-sol@chatgpt"
          "gpt-6.2-astra@chatgpt"
          "gpt-6.2-sol@chatgpt"
          "kimi-k3.1-pro@opencode-go"
          "kimi-k3@opencode-go"
          "longcat-2.0@opencode-go"
          "omen-alpha@opencode-go"
        ];
        allAllowReasoningEffort = true;
        chatgptLuna = {
          defaultEffort = "xhigh";
          mode = "responses";
          apiBase = null;
          apiKey = null;
          allowsReasoningEffort = true;
        };
        goLuna = {
          defaultEffort = "xhigh";
          mode = "responses";
          apiBase = "https://opencode.ai/zen/go/v1";
          apiKey = "os.environ/OPENCODE_API_KEY";
          allowsReasoningEffort = true;
        };
        decisionsLuna = {
          mode = "evaluation";
          apiKey = "os.environ/OPENAI_API_KEY";
          allowsReasoningEffort = false;
        };
        chatgptLunaNone = {
          defaultEffort = "none";
          mode = "responses";
        };
        chatgptAstra = {
          defaultEffort = "xhigh";
        };
        chatgptSol = {
          defaultEffort = "xhigh";
        };
        goDeepseek = {
          defaultEffort = null;
          mode = "chat";
        };
        goGlm = {
          mode = "chat";
        };
        goBeam = {
          mode = "chat";
          apiBase = "https://opencode.ai/zen/go/v1";
          apiKey = "os.environ/OPENCODE_API_KEY";
          headers = null;
        };
        goOmen = {
          mode = "chat";
          apiBase = "https://opencode.ai/zen/go/v1";
          apiKey = "os.environ/OPENCODE_API_KEY";
          headers = null;
        };
        goLongcat = {
          mode = "chat";
          apiBase = "https://opencode.ai/zen/go/v1";
          apiKey = "os.environ/OPENCODE_API_KEY";
          headers = null;
        };
        zenBigPickle = {
          mode = "chat";
        };
        forwarding = [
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
        retiredIdsAbsent = true;
        hasAllowedOpenAIParams = true;
        hasReasoningEffort = true;
      };
      actual = {
        modelNames = builtins.sort builtins.lessThan guestModelNames;
        deploymentIds = builtins.sort builtins.lessThan guestDeploymentIds;
        allAllowReasoningEffort = builtins.all (item: item.allowsReasoningEffort) (
          builtins.attrValues (
            builtins.removeAttrs deploymentStatus [ "gpt-6-luna-decisions@decisions-openai" ]
          )
        );
        chatgptLuna = {
          inherit (deployment "gpt-6-luna@chatgpt")
            defaultEffort
            mode
            apiBase
            apiKey
            allowsReasoningEffort
            ;
        };
        goLuna = {
          inherit (deployment "gpt-6-luna@opencode-go")
            defaultEffort
            mode
            apiBase
            apiKey
            allowsReasoningEffort
            ;
        };
        decisionsLuna = {
          inherit (deployment "gpt-6-luna-decisions@decisions-openai")
            mode
            apiKey
            allowsReasoningEffort
            ;
        };
        chatgptLunaNone = {
          inherit (deployment "gpt-6-luna-none@chatgpt")
            defaultEffort
            mode
            ;
        };
        chatgptAstra = {
          inherit (deployment "gpt-6-astra@chatgpt") defaultEffort;
        };
        chatgptSol = {
          inherit (deployment "gpt-6.1-sol@chatgpt") defaultEffort;
        };
        goDeepseek = {
          inherit (deployment "deepseek-v4.1-flash@opencode-go")
            defaultEffort
            mode
            ;
        };
        goGlm = {
          inherit (deployment "glm-5.3-flash@opencode-go") mode;
        };
        goBeam = {
          inherit (deployment "beam-free@opencode-go")
            mode
            apiBase
            apiKey
            headers
            ;
        };
        goOmen = {
          inherit (deployment "omen-alpha@opencode-go")
            mode
            apiBase
            apiKey
            headers
            ;
        };
        goLongcat = {
          inherit (deployment "longcat-2.0@opencode-go")
            mode
            apiBase
            apiKey
            headers
            ;
        };
        zenBigPickle = {
          inherit (deployment "big-pickle@opencode-zen") mode;
        };
        forwarding = guestForwarding;
        retiredIdsAbsent =
          !(hasInfix "opencode-go/deepseek-v4.1-flash-free" guestSettingsText)
          && !(hasInfix "opencode-go/glm-5.3-flash-free" guestSettingsText)
          && !(hasInfix "iceman-contributor-free" guestSettingsText)
          && !(builtins.elem "go-gpt-6-luna" guestModelNames);
        hasAllowedOpenAIParams = hasInfix "allowed_openai_params" guestSettingsText;
        hasReasoningEffort = hasInfix "reasoning_effort" guestSettingsText;
      };
    }
  ];
}
