{
  config,
  agentInstructions,
  agentSkills,
  kiroSpecOrchestrator,
  lib,
  pkgs,
  ...
}:
let
  piAgentMemorySecretFile = "${config.programs.agentmemory.runtimeDir}/pi-bearer";
  piAgentMemory = "${config.programs.agentmemory.package}/lib/node_modules/@agentmemory/agentmemory/integrations/pi/index.ts";
  piMcpproxyGo = pkgs.callPackage ../pkgs/pi-mcpproxy-go.nix {
    src = ../extensions/pi-mcpproxy-go;
  };
  piSubagents = pkgs.callPackage ../pkgs/pi-subagents.nix { };
  piModeSwitch = pkgs.callPackage ../pkgs/pi-mode-switch.nix { };
  piSimplify = pkgs.callPackage ../pkgs/pi-simplify.nix { };
  piExtensionSettings = pkgs.callPackage ../pkgs/pi-extension-settings.nix { };
  piPowerbar = pkgs.callPackage ../pkgs/pi-powerbar.nix { };
  piRalphWiggum = pkgs.callPackage ../pkgs/pi-ralph-wiggum.nix { };
  piUsageExtension = pkgs.callPackage ../pkgs/pi-usage-extension.nix { };
  piAutoresearch = pkgs.callPackage ../pkgs/pi-autoresearch.nix { };
  rpivTodo = pkgs.callPackage ../pkgs/rpiv-todo.nix { };
  piNord = pkgs.callPackage ../pkgs/pi-nord.nix { };
  ponytail = pkgs.callPackage ../pkgs/ponytail.nix { };
  rpivAskUserQuestion = pkgs.callPackage ../pkgs/rpiv-ask-user-question.nix { };
  piLens = pkgs.callPackage ../pkgs/pi-lens.nix { };
  piLensLspPackages =
    with pkgs;
    [
      typescript-language-server
      typescript
      deno
      pyright
      python3Packages.jedi-language-server
      gopls
      rust-analyzer
      ruby-lsp
      solargraph
      rubocop
      intelephense
      powershell-editor-services
      powershell
      # csharp-ls is unavailable on Darwin; OmniSharp is pi-lens's fallback.
      omnisharp-roslyn
      fsautocomplete
      dotnet-sdk
      lua-language-server
      clang-tools
      zls
      beamPackages.expert
      gleam
      tinymist
      marksman
      clojure-lsp
      cue
      terraform-ls
      bash-language-server
      fish-lsp
      cmake-language-server
      dockerfile-language-server
      yaml-language-server
      vscode-langservers-extracted
      taplo
      prisma-language-server
      vue-language-server
      svelte-language-server
      jdt-language-server
      jdk
      kotlin-language-server
      sourcekit-lsp
      (lib.hiPrio swift)
      dart
      haskell-language-server
      elixir-ls
      ocamlPackages.ocaml-lsp
      nixd
    ]
    ++ lib.optionals pkgs.stdenv.hostPlatform.isLinux [ pkgs.csharp-ls ];
  kiroSkillNames = builtins.filter (name: lib.hasPrefix "kiro-" name) (
    builtins.attrNames (builtins.readDir "${config.programs.cc-sdd.skillsPackage}/skills")
  );
  piKiroAgent =
    pkgs.runCommand "pi-kiro-agents"
      {
        nativeBuildInputs = [ pkgs.gawk ];
      }
      ''
        mkdir -p "$out"
        ${pkgs.gawk}/bin/awk -f ${./render-kiro-agent.awk} ${kiroSpecOrchestrator} > "$out/kiro-spec-orchestrator.md"
      '';
  kiroSkillPaths = map (
    name: "${config.programs.cc-sdd.skillsPackage}/skills/${name}"
  ) kiroSkillNames;
  agentmemoryKeychainPath = "${config.home.homeDirectory}/Library/Keychains/login.keychain-db";
  piAgentMemorySecretActivation =
    builtins.replaceStrings
      [ "@secretFile@" "@secretDir@" "@timeout@" "@bearerReference@" "@keychainPath@" ]
      [
        (lib.escapeShellArg piAgentMemorySecretFile)
        (lib.escapeShellArg config.programs.agentmemory.runtimeDir)
        (lib.escapeShellArg "${pkgs.coreutils}/bin/timeout")
        (lib.escapeShellArg config.programs.agentmemory.bearerReference)
        (lib.escapeShellArg agentmemoryKeychainPath)
      ]
      (builtins.readFile ./pi-agentmemory-secret.sh);
in
{
  xdg.configFile = lib.mkIf config.programs.pi.coding-agent.enable {
    "pi/agent/agents/kiro-spec-orchestrator.md".source = "${piKiroAgent}/kiro-spec-orchestrator.md";
    "pi/agent/modes.yaml".source = ./modes.yaml;
    "pi/agent/extensions/subagent/config.json".text = builtins.toJSON { timeoutMs = 3600000; };
    "pi-lens/config.json".text = builtins.toJSON { widget.visible = false; };
  };

  home.packages = lib.mkIf config.programs.pi.coding-agent.enable piLensLspPackages;

  home.activation.piAgentMemorySecret = lib.mkIf (
    config.programs.pi.coding-agent.enable && config.programs.agentmemory.enable
  ) (lib.hm.dag.entryAfter [ "writeBoundary" ] piAgentMemorySecretActivation);

  programs.pi.coding-agent = {
    enable = true;
    rules = agentInstructions;

    environment = {
      PI_OFFLINE.value = "true";
      PI_SKIP_VERSION_CHECK.value = "true";
      PI_CODING_AGENT_DIR.value = "${config.xdg.configHome}/pi/agent";
      PI_LENS_CONFIG_PATH.value = "${config.xdg.configHome}/pi-lens/config.json";
      PI_CODING_AGENT_SESSION_DIR.value = "${config.xdg.stateHome}/pi/sessions";
      PI_CACHE_RETENTION.value = "long";
      AGENTMEMORY_URL.value = "http://127.0.0.1:${toString config.programs.agentmemory.restPort}";
      AGENTMEMORY_SECRET.file = piAgentMemorySecretFile;
    };

    extensions = [
      piAgentMemory
      "${piMcpproxyGo}/index.ts"
      "${piSubagents}/index.ts"
      "${piModeSwitch}/src/index.ts"
      "${piSimplify}/dist/index.js"
      "${piExtensionSettings}/src/index.ts"
      "${piPowerbar}/src/powerbar/index.ts"
      "${piPowerbar}/src/powerbar-context/index.ts"
      "${piPowerbar}/src/powerbar-git/index.ts"
      "${piPowerbar}/src/powerbar-model/index.ts"
      "${piPowerbar}/src/powerbar-provider/index.ts"
      "${piPowerbar}/src/powerbar-sub/index.ts"
      "${piPowerbar}/src/powerbar-tokens/index.ts"
      "${piPowerbar}/node_modules/@juanibiapina/pi-usage/index.ts"
      "${piRalphWiggum}/index.ts"
      "${piUsageExtension}/index.ts"
      "${piAutoresearch}/extensions/pi-autoresearch/index.ts"
      "${rpivTodo}/index.ts"
      "${rpivAskUserQuestion}/index.ts"
      "${ponytail}/pi-extension/index.js"
      "${piLens}/dist/index.js"
    ];

    skills = kiroSkillPaths ++ [
      "${ponytail}/skills"
      "${piLens}/skills"
      "${piRalphWiggum}/SKILL.md"
      "${piAutoresearch}/skills"
      agentSkills.process-flow-diagram
      agentSkills.architecture-diagram
    ];
    themes = [ "${piNord}/themes" ];
    settings.theme = "nord";
    settings.defaultProvider = "opencode-go";
    settings.defaultModel = "deepseek-v4.1-flash";
    settings.subagents.defaultThinking = "xhigh";
    settings.subagents.defaultExtensions = config.programs.pi.coding-agent.extensions;
  };
}
