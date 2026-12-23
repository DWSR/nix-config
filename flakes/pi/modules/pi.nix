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
  piPlan = pkgs.callPackage ../pkgs/pi-plan.nix { };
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
        ${pkgs.gawk}/bin/awk '
          NR == 1 {
            print
            print "name: kiro-spec-orchestrator"
            print "model: inherit"
            print "systemPromptMode: replace"
            print "inheritProjectContext: true"
            print "inheritSkills: true"
            next
          }
          /^mode:|^model:|^variant:|^temperature:/ { next }
          /^permission:/ { skip = 1; next }
          skip && /^---$/ { skip = 0; print; next }
          skip { next }
          { print }
        ' ${kiroSpecOrchestrator} > "$out/kiro-spec-orchestrator.md"
      '';
  kiroSkillPaths = map (
    name: "${config.programs.cc-sdd.skillsPackage}/skills/${name}"
  ) kiroSkillNames;
  agentmemoryKeychainPath = "${config.home.homeDirectory}/Library/Keychains/login.keychain-db";
in
{
  xdg.configFile = lib.mkIf config.programs.pi.coding-agent.enable {
    "pi/agent/agents/kiro-spec-orchestrator.md".source = "${piKiroAgent}/kiro-spec-orchestrator.md";
    "pi/agent/extensions/subagent/config.json".text = builtins.toJSON { timeoutMs = 3600000; };
  };

  home.packages = lib.mkIf config.programs.pi.coding-agent.enable piLensLspPackages;

  home.activation.piAgentMemorySecret =
    lib.mkIf (config.programs.pi.coding-agent.enable && config.programs.agentmemory.enable)
      (
        lib.hm.dag.entryAfter [ "writeBoundary" ] ''
          secret_file=${lib.escapeShellArg piAgentMemorySecretFile}
          secret_dir=${lib.escapeShellArg config.programs.agentmemory.runtimeDir}
          mkdir -p "$secret_dir"
          secret=$(${pkgs.coreutils}/bin/timeout --kill-after=2s 5s /usr/bin/security find-generic-password \
            -s mcpproxy \
            -a ${lib.escapeShellArg config.programs.agentmemory.bearerReference} \
            -w ${lib.escapeShellArg agentmemoryKeychainPath} 2>/dev/null) || secret=""
          if [ -n "$secret" ]; then
            umask 077
            printf '%s\n' "$secret" > "$secret_file"
            chmod 600 "$secret_file"
          else
            rm -f "$secret_file"
          fi
          unset secret
        ''
      );

  programs.pi.coding-agent = {
    enable = true;
    rules = agentInstructions;

    environment = {
      PI_OFFLINE.value = "true";
      PI_SKIP_VERSION_CHECK.value = "true";
      PI_CODING_AGENT_DIR.value = "${config.xdg.configHome}/pi/agent";
      PI_CODING_AGENT_SESSION_DIR.value = "${config.xdg.stateHome}/pi/sessions";
      PI_CACHE_RETENTION.value = "long";
      AGENTMEMORY_URL.value = "http://127.0.0.1:${toString config.programs.agentmemory.restPort}";
      AGENTMEMORY_SECRET.file = piAgentMemorySecretFile;
    };

    extensions = [
      piAgentMemory
      "${piMcpproxyGo}/index.ts"
      "${piSubagents}/index.ts"
      "${piPlan}/extensions/plan/index.ts"
      "${rpivTodo}/index.ts"
      "${rpivAskUserQuestion}/index.ts"
      "${ponytail}/pi-extension/index.js"
      "${piLens}/dist/index.js"
    ];

    skills = kiroSkillPaths ++ [
      "${ponytail}/skills"
      "${piLens}/skills"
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
