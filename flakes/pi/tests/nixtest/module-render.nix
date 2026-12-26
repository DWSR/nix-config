{
  pkgs,
  darwinPkgs,
  homeManager,
  system,
  piModule,
  piPackages,
  agentInstructions,
  agentSkills,
  ...
}:
let
  inherit (pkgs) lib;

  discard = builtins.unsafeDiscardStringContext;

  fakeAgentMemory = pkgs.runCommand "pi-fixture-agentmemory" { } ''
    mkdir -p "$out/lib/node_modules/@agentmemory/agentmemory/integrations/pi"
    printf 'export const fixture = true;\n' > "$out/lib/node_modules/@agentmemory/agentmemory/integrations/pi/index.ts"
  '';

  fakeSkills = builtins.unsafeDiscardStringContext (toString ../../tests/fixtures/cc-sdd-skills);

  interfaceModule =
    { lib, ... }:
    {
      options.programs.agentmemory = {
        enable = lib.mkOption {
          type = lib.types.bool;
          default = false;
        };
        package = lib.mkOption {
          type = lib.types.package;
          default = fakeAgentMemory;
        };
        runtimeDir = lib.mkOption {
          type = lib.types.str;
          default = "/tmp/pi-fixture/agentmemory";
        };
        restPort = lib.mkOption {
          type = lib.types.port;
          default = 3111;
        };
        bearerReference = lib.mkOption {
          type = lib.types.str;
          default = "fixture-bearer";
        };
      };
      options.programs.cc-sdd.skillsPackage = lib.mkOption {
        type = lib.types.str;
        default = fakeSkills;
      };
    };

  mkFixture =
    fixturePkgs: enable: agentmemoryEnable:
    homeManager.lib.homeManagerConfiguration {
      pkgs = fixturePkgs;
      modules = [
        piModule
        interfaceModule
        {
          home.username = "pi-fixture";
          home.homeDirectory = "/Users/pi-fixture";
          home.stateVersion = "26.05";
          programs.agentmemory.enable = agentmemoryEnable;
          programs.cc-sdd.skillsPackage = fakeSkills;
          programs.pi.coding-agent.enable = lib.mkForce enable;
        }
      ];
    };

  summarize =
    config:
    let
      cfg = config.programs.pi.coding-agent;
      agentFile = config.xdg.configFile."pi/agent/agents/kiro-spec-orchestrator.md" or null;
      modesFile = config.xdg.configFile."pi/agent/modes.yaml" or null;
      activation = config.home.activation.piAgentMemorySecret or null;
      environmentValue =
        value:
        if value == null then
          null
        else if value ? value then
          { literal = discard value.value; }
        else
          { file = discard (toString value.file); };
    in
    {
      inherit (cfg) enable;
      packageName = cfg.finalPackage.name or null;
      wrapperScript = cfg.finalScript;
      rules =
        if cfg.rules == null then
          null
        else
          {
            path = discard (toString cfg.rules);
            content = discard (builtins.readFile cfg.rules);
          };
      environment =
        if cfg.environment == null then null else lib.mapAttrs (_: environmentValue) cfg.environment;
      extensions = map (extension: discard (toString extension)) cfg.extensions;
      skills = map (skill: discard (toString skill)) cfg.skills;
      themes = map (theme: discard (toString theme)) cfg.themes;
      settings = {
        defaultProvider = cfg.settings.defaultProvider or null;
        defaultModel = cfg.settings.defaultModel or null;
        theme = cfg.settings.theme or null;
        subagents = cfg.settings.subagents or { };
      };
      agentSource = if agentFile == null then null else discard (toString agentFile.source);
      modesSource = if modesFile == null then null else discard (toString modesFile.source);
      modesContent = if modesFile == null then null else discard (builtins.readFile modesFile.source);
      subagentConfig =
        let
          subagentConfigFile = config.xdg.configFile."pi/agent/extensions/subagent/config.json" or null;
        in
        if subagentConfigFile == null then null else builtins.fromJSON subagentConfigFile.text;
      piLensConfig =
        let
          piLensConfigFile = config.xdg.configFile."pi-lens/config.json" or null;
        in
        if piLensConfigFile == null then null else builtins.fromJSON piLensConfigFile.text;
      activation =
        if activation == null then
          null
        else
          {
            inherit (activation) after;
            data = discard activation.data;
          };
      packageNames = map (package: package.name or "") config.home.packages;
      hasCsharpLs = builtins.any (package: (package.pname or "") == "csharp-ls") config.home.packages;
    };

  enabled = mkFixture pkgs true true;
  disabled = mkFixture pkgs false true;
  agentmemoryDisabled = mkFixture pkgs true false;
  darwinEnabled = mkFixture darwinPkgs true true;

  enabledSummary = summarize enabled.config;
  disabledSummary = summarize disabled.config;
  agentmemoryDisabledSummary = summarize agentmemoryDisabled.config;
  darwinSummary = summarize darwinEnabled.config;

  kiroAgentSource = enabled.config.xdg.configFile."pi/agent/agents/kiro-spec-orchestrator.md".source;
  kiroAgentContent = builtins.readFile kiroAgentSource;
  instructions = builtins.readFile agentInstructions;

  hasPattern = pattern: value: builtins.match (".*" + pattern + ".*") value != null;
  matches = pattern: value: builtins.match pattern value != null;

  extension = builtins.elemAt enabledSummary.extensions;
  extensionAssertions = {
    "the AgentMemory integration extension is first" =
      matches ".*/lib/node_modules/@agentmemory/agentmemory/integrations/pi/index\\.ts" (extension 0);
    "pi-mcpproxy-go is the second extension" = matches ".*pi-mcpproxy-go-[^/]*/index\\.ts" (
      extension 1
    );
    "pi-subagents is the third extension" = matches ".*pi-subagents-[^/]*/index\\.ts" (extension 2);
    "pi-mode-switch is the fourth extension" = matches ".*pi-mode-switch-[^/]*/src/index\\.ts" (
      extension 3
    );
    "pi-simplify is the fifth extension" = matches ".*pi-simplify-[^/]*/dist/index\\.js" (extension 4);
    "pi-extension-settings is the sixth extension" =
      matches ".*pi-extension-settings-[^/]*/src/index\\.ts" (extension 5);
    "pi-powerbar is the seventh extension" = matches ".*pi-powerbar-[^/]*/src/powerbar/index\\.ts" (
      extension 6
    );
    "pi-powerbar-context is the eighth extension" =
      matches ".*pi-powerbar-[^/]*/src/powerbar-context/index\\.ts" (extension 7);
    "pi-powerbar-git is the ninth extension" =
      matches ".*pi-powerbar-[^/]*/src/powerbar-git/index\\.ts" (extension 8);
    "pi-powerbar-model is the tenth extension" =
      matches ".*pi-powerbar-[^/]*/src/powerbar-model/index\\.ts" (extension 9);
    "pi-powerbar-provider is the eleventh extension" =
      matches ".*pi-powerbar-[^/]*/src/powerbar-provider/index\\.ts" (extension 10);
    "pi-powerbar-sub is the twelfth extension" =
      matches ".*pi-powerbar-[^/]*/src/powerbar-sub/index\\.ts" (extension 11);
    "pi-powerbar-tokens is the thirteenth extension" =
      matches ".*pi-powerbar-[^/]*/src/powerbar-tokens/index\\.ts" (extension 12);
    "pi-usage is the fourteenth extension" =
      matches ".*pi-powerbar-[^/]*/node_modules/@juanibiapina/pi-usage/index\\.ts" (extension 13);
    "pi-ralph-wiggum is the fifteenth extension" = matches ".*pi-ralph-wiggum-[^/]*/index\\.ts" (
      extension 14
    );
    "pi-usage-extension is the sixteenth extension" = matches ".*pi-usage-extension-[^/]*/index\\.ts" (
      extension 15
    );
    "pi-autoresearch is the seventeenth extension" =
      matches ".*pi-autoresearch-[^/]*/extensions/pi-autoresearch/index\\.ts" (extension 16);
    "rpiv-todo is the eighteenth extension" = matches ".*rpiv-todo-[^/]*/index\\.ts" (extension 17);
    "rpiv-ask-user-question is the nineteenth extension" =
      matches ".*rpiv-ask-user-question-[^/]*/index\\.ts" (extension 18);
    "ponytail is the twentieth extension" = matches ".*ponytail-[^/]*/pi-extension/index\\.js" (
      extension 19
    );
    "pi-lens is the twenty-first extension" = matches ".*pi-lens-[^/]*/dist/index\\.js" (extension 20);
  };

  skillNames = map (skill: builtins.baseNameOf skill) enabledSummary.skills;
  remainingSkills = lib.drop 2 enabledSummary.skills;
  retiredAgentFields = [
    "mode:"
    "permission:"
    "variant:"
    "temperature:"
  ];
  retiredAgentLines = builtins.filter (
    line: lib.any (prefix: lib.hasPrefix prefix line) retiredAgentFields
  ) (lib.splitString "\n" kiroAgentContent);

  activationPatterns = [
    "secret_file=/tmp/pi-fixture/agentmemory/pi-bearer"
    "secret_dir=/tmp/pi-fixture/agentmemory"
    "find-generic-password"
    "-s mcpproxy"
    "-a fixture-bearer"
    "-w /Users/pi-fixture/Library/Keychains/login\\.keychain-db"
    "umask 077"
    "chmod 600"
    "rm -f"
  ];

  activationAssertions =
    builtins.listToAttrs (
      map (pattern: {
        name = "the activation data contains ${pattern}";
        value = hasPattern pattern enabledSummary.activation.data;
      }) activationPatterns
    )
    // {
      "the activation template has no unresolved substitutions" =
        lib.all (token: !(lib.hasInfix token enabledSummary.activation.data))
          [
            "@secretFile@"
            "@secretDir@"
            "@timeout@"
            "@bearerReference@"
            "@keychainPath@"
          ];
    };
in
{
  suites."pi/module-render".tests = [
    {
      name = "enabled rendering uses the active coding-agent API with AgentMemory and SDD interfaces";
      type = "assertions";
      assertions = {
        "the fixture is enabled" = enabledSummary.enable == true;
        "the wrapped pi package is installed" = lib.elem "pi" enabledSummary.packageNames;
        "the wrapper conditionally enables nono from PI_NONO" =
          hasPattern "PI_NONO" enabledSummary.wrapperScript;
        "the wrapper template has no unresolved substitutions" =
          lib.all (token: !(lib.hasInfix token enabledSummary.wrapperScript))
            [
              "@envPrelude@"
              "@jq@"
              "@nonoExecutable@"
              "@nonoProfile@"
              "@piExecutable@"
              "@resourceArgs@"
              "@settingsPath@"
            ];
        "the wrapper runs Pi under the custom pi-oauth nono profile" =
          hasPattern "run --profile .*pi-oauth\\.json --allow-cwd --" enabledSummary.wrapperScript;
        "csharp-ls follows the aarch64-linux host package set" =
          enabledSummary.hasCsharpLs == (system == "aarch64-linux");
        "the Darwin-target package set omits csharp-ls" = darwinSummary.hasCsharpLs == false;

        "the rules path points at the agents-area Pi instructions" =
          matches ".*/instructions/pi\\.md" enabledSummary.rules.path;
        "the instructions cover AgentMemory" = hasPattern "AgentMemory" instructions;
        "the instructions cover retrieve_tools" = hasPattern "retrieve_tools" instructions;
        "the instructions cover memory recall discovery" =
          hasPattern "memory_(recall|smart_search)" instructions;
        "the instructions cover memory save and lesson save" =
          hasPattern "memory_(save|lesson_save)" instructions;
        "the instructions cover mcpproxy" = hasPattern "mcpproxy" instructions;

        "the environment renders the exact literal and file entries" =
          enabledSummary.environment == {
            PI_OFFLINE = {
              literal = "true";
            };
            PI_SKIP_VERSION_CHECK = {
              literal = "true";
            };
            PI_CODING_AGENT_DIR = {
              literal = "/Users/pi-fixture/.config/pi/agent";
            };
            PI_LENS_CONFIG_PATH = {
              literal = "/Users/pi-fixture/.config/pi-lens/config.json";
            };
            PI_CODING_AGENT_SESSION_DIR = {
              literal = "/Users/pi-fixture/.local/state/pi/sessions";
            };
            PI_CACHE_RETENTION = {
              literal = "long";
            };
            AGENTMEMORY_URL = {
              literal = "http://127.0.0.1:3111";
            };
            AGENTMEMORY_SECRET = {
              file = "/tmp/pi-fixture/agentmemory/pi-bearer";
            };
          };

        "exactly twenty-one extensions are wired in order" =
          builtins.length enabledSummary.extensions == 21;
      }
      // extensionAssertions
      // {
        "the kiro fixture skills sort first" =
          lib.sort (a: b: a < b) (lib.take 2 skillNames) == [
            "kiro-alpha"
            "kiro-beta"
          ];
        "the ponytail skill tree is added after the kiro skills" = lib.any (
          skill: lib.hasInfix "ponytail-" skill
        ) remainingSkills;
        "the pi-lens skill tree is added after the kiro skills" =
          lib.elem (discard "${piPackages.pi-lens}/skills") remainingSkills;
        "the pi-autoresearch skill tree is wired" =
          lib.elem (discard "${piPackages.pi-autoresearch}/skills") remainingSkills;
        "the pi-ralph-wiggum skill is wired" =
          lib.elem (discard "${piPackages.pi-ralph-wiggum}/SKILL.md") remainingSkills;
        "the process-flow-diagram skill tree is wired" =
          lib.elem (discard (toString agentSkills.process-flow-diagram)) enabledSummary.skills;
        "the architecture-diagram skill tree is wired" =
          lib.elem (discard (toString agentSkills.architecture-diagram)) enabledSummary.skills;
        "not-kiro is not installed as a skill" =
          !(lib.any (skill: lib.hasSuffix "/not-kiro" skill) enabledSummary.skills);

        "the pi-nord theme tree is installed" = matches ".*pi-nord-[^/]*/themes" (
          builtins.head enabledSummary.themes
        );

        "settings select the nord theme" = enabledSummary.settings.theme == "nord";
        "the mode-switch configuration is installed" =
          enabledSummary.modesSource == discard (toString ../../modules/modes.yaml);
        "the default mode uses Pi's configured default model" =
          lib.hasInfix "defaultMode: build" enabledSummary.modesContent
          && lib.hasInfix "model: ${enabledSummary.settings.defaultProvider}/${enabledSummary.settings.defaultModel}" enabledSummary.modesContent;
        "plan mode uses gpt-6.2-sol" =
          lib.hasInfix "model: openai-codex/gpt-6.2-sol" enabledSummary.modesContent;
        "plan and build modes are configured without code mode" =
          lib.hasInfix "  plan:" enabledSummary.modesContent
          && lib.hasInfix "  build:" enabledSummary.modesContent
          && !(lib.hasInfix "  code:" enabledSummary.modesContent);
        "settings default the subagent thinking to xhigh" =
          enabledSummary.settings.subagents.defaultThinking == "xhigh";
        "settings default extensions equal the extension list" =
          enabledSummary.settings.subagents.defaultExtensions == enabledSummary.extensions;
        "the pi-subagents timeout config is 60 minutes" =
          enabledSummary.subagentConfig == { timeoutMs = 3600000; };
        "the pi-lens widget is hidden by default but stays toggleable" =
          enabledSummary.piLensConfig == { widget.visible = false; };

        "the agent source points at the rendered orchestrator agent" =
          enabledSummary.agentSource == discard (toString kiroAgentSource);
        "the agent source basename is kiro-spec-orchestrator.md" =
          lib.hasSuffix "/kiro-spec-orchestrator.md" enabledSummary.agentSource;
        "the rendered agent keeps the replace-mode frontmatter" = lib.hasPrefix ''
          ---
          name: kiro-spec-orchestrator
          model: inherit
          systemPromptMode: replace
          inheritProjectContext: true
          inheritSkills: true
        '' kiroAgentContent;
        "the rendered agent keeps the orchestrator description" =
          hasPattern "description: .*kiro-spec-orchestrator" kiroAgentContent;
        "the rendered agent drops retired mode, permission, variant, and temperature fields" =
          retiredAgentLines == [ ];
      }
      // activationAssertions;
    }
    {
      name = "agentmemory-disabled rendering keeps Pi configuration but drops the bearer activation";
      type = "unit";
      expected = {
        enable = true;
        activation = null;
        agentmemoryUrl = "http://127.0.0.1:3111";
        integrationExtension = true;
      };
      actual = {
        inherit (agentmemoryDisabledSummary) enable activation;
        agentmemoryUrl = agentmemoryDisabledSummary.environment.AGENTMEMORY_URL.literal;
        integrationExtension = matches ".*/integrations/pi/index\\.ts" (
          builtins.elemAt agentmemoryDisabledSummary.extensions 0
        );
      };
    }
    {
      name = "disabled rendering contributes no installed Pi files, packages, or activation";
      type = "unit";
      expected = {
        enable = false;
        agentSource = null;
        modesSource = null;
        subagentConfig = null;
        piLensConfig = null;
        activation = null;
        packages = [ ];
      };
      actual = {
        inherit (disabledSummary)
          enable
          agentSource
          modesSource
          subagentConfig
          piLensConfig
          activation
          ;
        packages = builtins.filter (
          name: matches "(pi|pi-.*|rpiv-.*|ponytail-.*|@.*)" name
        ) disabledSummary.packageNames;
      };
    }
  ];
}
