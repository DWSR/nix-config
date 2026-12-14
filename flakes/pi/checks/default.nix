{
  pkgs,
  darwinPkgs,
  home-manager,
  system,
  piModule,
  piPackages,
  agentInstructions,
}:
let
  inherit (pkgs) lib;

  discard = builtins.unsafeDiscardStringContext;

  fakeAgentMemory = pkgs.runCommand "pi-fixture-agentmemory" { } ''
    mkdir -p "$out/lib/node_modules/@agentmemory/agentmemory/integrations/pi"
    printf 'export const fixture = true;\n' > "$out/lib/node_modules/@agentmemory/agentmemory/integrations/pi/index.ts"
  '';

  fakeSkills = builtins.unsafeDiscardStringContext (toString ../tests/fixtures/cc-sdd-skills);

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
    home-manager.lib.homeManagerConfiguration {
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
        theme = cfg.settings.theme or null;
        subagents = cfg.settings.subagents or { };
      };
      agentSource = if agentFile == null then null else discard (toString agentFile.source);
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

  summarizePackages = config: {
    packageNames = map (package: package.name or "") config.home.packages;
    hasCsharpLs = builtins.any (package: (package.pname or "") == "csharp-ls") config.home.packages;
  };

  enabled = mkFixture pkgs true true;
  disabled = mkFixture pkgs false true;
  agentmemoryDisabled = mkFixture pkgs true false;
  darwinEnabled = mkFixture darwinPkgs true true;

  enabledConfig = enabled.config;
  kiroAgent = enabledConfig.xdg.configFile."pi/agent/agents/kiro-spec-orchestrator.md".source;
  render = pkgs.writeText "pi-module-render.json" (
    builtins.toJSON {
      enabled = summarize enabledConfig;
      disabled = summarize disabled.config;
      agentmemoryDisabled = summarize agentmemoryDisabled.config;
      darwin = summarizePackages darwinEnabled.config;
    }
  );

  expectedSources = builtins.fromJSON (builtins.readFile ../tests/package-metadata.json);

  packageProblems = lib.concatLists (
    lib.mapAttrsToList (
      name: expected:
      let
        package = piPackages.${name};
        inherit (package) src;
        actual = {
          pname = package.pname or null;
          version = package.version or null;
          srcName = builtins.baseNameOf (toString src);
          owner = src.owner or null;
          repo = src.repo or null;
          rev = src.rev or null;
          urls = src.urls or [ ];
          outputHash = src.outputHash or null;
        };
      in
      lib.concatLists (
        lib.mapAttrsToList (
          key: value:
          lib.optional (
            actual.${key} != value
          ) "${name}: expected ${key} ${builtins.toJSON value}, got ${builtins.toJSON actual.${key}}"
        ) (builtins.removeAttrs expected [ "url" ])
      )
      ++ lib.optional (
        (expected.url or null) != null && actual.urls != [ expected.url ]
      ) "${name}: expected source URL ${expected.url}, got ${builtins.toJSON actual.urls}"
    ) expectedSources
  );

  packageFixture =
    pkgs.runCommand "pi-packages-fixture"
      {
        nativeBuildInputs = with pkgs; [
          coreutils
          findutils
          gnugrep
        ];
        PI_AREA_ROOT = ../.;
      }
      ''
        set -euo pipefail
        cd "$PI_AREA_ROOT"

        for file in \
          extensions/pi-mcpproxy-go/index.ts \
          extensions/pi-mcpproxy-go/package.json \
          extensions/pi-mcpproxy-go/package-lock.json \
          pkgs/pi-lens/package-lock.json \
          pkgs/rpiv-todo/package-lock.json \
          pkgs/rpiv-todo/package.json \
          pkgs/rpiv-ask-user-question/package-lock.json; do
          test -f "$file"
        done

        grep -q 'const MCPPROXY_URL = "http://127.0.0.1:8080/mcp"' extensions/pi-mcpproxy-go/index.ts
        grep -q 'await client.listTools()' extensions/pi-mcpproxy-go/index.ts
        grep -q 'pi.registerTool' extensions/pi-mcpproxy-go/index.ts
        grep -q 'session_shutdown' extensions/pi-mcpproxy-go/index.ts
        grep -q '"@modelcontextprotocol/client": "2.4.0"' extensions/pi-mcpproxy-go/package.json
        grep -q '"lockfileVersion": 3' extensions/pi-mcpproxy-go/package-lock.json
        grep -qx 'min-release-age=7' extensions/pi-mcpproxy-go/.npmrc
        grep -qx 'min-release-age=7' pkgs/rpiv-todo/.npmrc

        grep -q '"name": "pi-lens"' pkgs/pi-lens/package-lock.json
        grep -q '"name": "@juicesharp/rpiv-todo"' pkgs/rpiv-todo/package-lock.json
        grep -q '"name": "@juicesharp/rpiv-ask-user-question"' pkgs/rpiv-ask-user-question/package-lock.json
        grep -qF 'cp ''${./pi-lens/package-lock.json} package-lock.json' pkgs/pi-lens.nix
        grep -qF 'cp ''${./rpiv-todo/package-lock.json} package-lock.json' pkgs/rpiv-todo.nix
        grep -qF 'cp ''${./rpiv-ask-user-question/package-lock.json} package-lock.json' pkgs/rpiv-ask-user-question.nix
        grep -qF 'cp index.ts "$out/index.ts"' pkgs/pi-mcpproxy-go.nix
        touch "$out"
      '';
in
{
  pi-module-fixture =
    pkgs.runCommand "pi-module-fixture"
      {
        nativeBuildInputs = [ pkgs.nodejs ];
        PI_MODULE_RENDER = render;
        PI_KIRO_AGENT = kiroAgent;
        PI_INSTRUCTIONS = agentInstructions;
        PI_AREA_SYSTEM = system;
      }
      ''
        node --test ${../tests/module-render.test.js}
        touch "$out"
      '';

  pi-packages-fixture =
    assert lib.assertMsg (
      packageProblems == [ ]
    ) "pi-packages-fixture: package provenance mismatch:\n${lib.concatStringsSep "\n" packageProblems}";
    packageFixture;
}
