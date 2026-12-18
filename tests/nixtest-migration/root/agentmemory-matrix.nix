# Root-owned AgentMemory host-render and package-selection Nixtest cases (spec
# nixtest-root-contracts, task 2.11; Requirements 1.1-1.4, 2.1, 2.2, 2.4,
# 3.1-3.3, 4.1, 4.2, 4.4, 5.1-5.4).
#
# The subjects are the actual personal Darwin Home Manager configuration, the
# same host extended with `programs.agentmemory.enable = false`, and the
# selected area packages. Package contents, activation, fork/SDK/engine
# compatibility, and importer behavior stay in the area fixtures.
{
  lib,
  personal,
  disabled,
  agentMemoryPackage,
  overlayPackage,
  iiiEnginePackage,
  src,
  ...
}:
let
  inherit (lib)
    attrNames
    concatStringsSep
    elemAt
    filter
    hasInfix
    hasPrefix
    head
    intersectAttrs
    listToAttrs
    mapAttrs
    splitString
    tail
    toLower
    ;

  search = pattern: text: builtins.length (builtins.split pattern text) > 1;

  discard = value: builtins.unsafeDiscardStringContext value;

  packageNameOf = package: package.name or package.pname or "";

  parseEnv =
    text:
    listToAttrs (
      map (line: {
        name = elemAt (splitString "=" line) 0;
        value = concatStringsSep "=" (tail (splitString "=" line));
      }) (filter (line: line != "" && !(hasPrefix "#" line)) (splitString "\n" text))
    );

  host = personal;
  agentMemory = host.programs.agentmemory;
  settingsPath = "${agentMemory.runtimeDir}/.env";
  settingsPresent = builtins.hasAttr settingsPath host.home.file;
  settingsText = if settingsPresent then discard host.home.file.${settingsPath}.text else "";
  settings = parseEnv settingsText;
  mcpText = discard host.xdg.configFile."mcpproxy/mcp_config.json".text;
  lowerMcpText = toLower mcpText;
  mcp = builtins.fromJSON mcpText;
  mcpServerNames = map (server: server.name) mcp.mcpServers;
  agentMemoryServers = filter (server: server.name == "agentmemory") mcp.mcpServers;
  hostPackageNames = map packageNameOf host.home.packages;
  agentMemoryPackageNames = filter (
    name: hasPrefix "agentmemory" name || name == "restart-agentmemory"
  ) hostPackageNames;
  obsidianPackageNames = filter (name: hasInfix "mcp-obsidian" name) hostPackageNames;
  retiredPipelinePackageNames = filter (
    name:
    builtins.elem name [
      "memory-sync"
      "cavemem-import-vault"
    ]
  ) hostPackageNames;
  agentMemoryJob = host.launchd.agents.agentmemory or null;
  mcpViolations = filter (needle: search needle lowerMcpText) [
    "obsidianvaultpath"
    "mcp-obsidian"
    "memory-sync"
    "cavemem-import-vault"
  ];

  noBearerLiteral =
    text:
    !(builtins.any (
      line:
      builtins.match ".*AGENTMEMORY_SECRET[[:space:]]*=[[:space:]]*[\"']?[A-Za-z0-9][A-Za-z0-9._-]{7,}.*" line
      != null
      || builtins.match ".*Authorization:[[:space:]]*Bearer[[:space:]]+[A-Za-z0-9]{8,}.*" line != null
    ) (splitString "\n" text));

  launchdSummary =
    if agentMemoryJob == null then
      null
    else
      {
        Label = agentMemoryJob.config.Label;
        RunAtLoad = agentMemoryJob.config.RunAtLoad;
        KeepAlive = agentMemoryJob.config.KeepAlive;
        ProgramArgumentCount = builtins.length agentMemoryJob.config.ProgramArguments;
        ProgramArgumentBasename = builtins.baseNameOf (
          discard (head agentMemoryJob.config.ProgramArguments)
        );
        EnvironmentVariables = mapAttrs (_: discard) agentMemoryJob.config.EnvironmentVariables;
        StandardOutPath = discard agentMemoryJob.config.StandardOutPath;
        StandardErrorPath = discard agentMemoryJob.config.StandardErrorPath;
      };

  expectedDataDir = "${host.xdg.dataHome}/agentmemory";
  expectedRuntimeDir = "${host.home.homeDirectory}/.agentmemory";
  expectedLogDir = "${host.home.homeDirectory}/Library/Logs/agentmemory";
  expectedRuntimeEnv = {
    AGENTMEMORY_DATA_DIR = expectedDataDir;
    AGENTMEMORY_RUNTIME_DIR = expectedRuntimeDir;
    AGENTMEMORY_SECRET_REFERENCE = agentMemory.bearerReference;
    AGENTMEMORY_TOOLS = "core";
    AGENTMEMORY_BM25_MAX_ENTRIES = "100000";
    AGENTMEMORY_BM25_PERSIST_MAX_ENTRIES = "50000";
    AGENTMEMORY_AUTO_COMPRESS = "false";
    AGENTMEMORY_III_VERSION = iiiEnginePackage.version or "";
    OTEL_ENABLED = "false";
    OTEL_METRICS_ENABLED = "false";
    III_REST_PORT = toString agentMemory.restPort;
    III_STREAM_PORT = toString agentMemory.streamPort;
    III_VIEWER_PORT = toString agentMemory.viewerPort;
    III_ENGINE_PORT = toString agentMemory.enginePort;
    III_URL = "ws://127.0.0.1:${toString agentMemory.enginePort}";
  };
  observedSettings = intersectAttrs expectedRuntimeEnv settings;
  observedLaunchdEnvironment =
    if launchdSummary == null then
      { }
    else
      intersectAttrs expectedRuntimeEnv launchdSummary.EnvironmentVariables;
  expectedLaunchd = {
    Label = "dev.dwsr.agentmemory";
    RunAtLoad = true;
    KeepAlive = true;
    ProgramArgumentCount = 1;
    ProgramArgumentBasename = "agentmemory";
    StandardOutPath = "${expectedLogDir}/agentmemory.log";
    StandardErrorPath = "${expectedLogDir}/agentmemory.error.log";
  };
  observedLaunchd =
    if launchdSummary == null then null else removeAttrs launchdSummary [ "EnvironmentVariables" ];

  allGeneratedText = concatStringsSep "\n" (
    [
      settingsText
      mcpText
      (if launchdSummary == null then "" else builtins.toJSON launchdSummary.EnvironmentVariables)
    ]
    ++ map (value: if value ? text && value.text != null then discard value.text else "") (
      builtins.attrValues (
        lib.filterAttrs (name: _: builtins.match ".*agentmemory.*" name != null) host.home.file
      )
    )
  );

  disabledAgentMemory = disabled.programs.agentmemory;
  disabledSettingsPath = "${disabledAgentMemory.runtimeDir}/.env";
  disabledSettingsPresent = builtins.hasAttr disabledSettingsPath disabled.home.file;
  disabledMcpText = discard disabled.xdg.configFile."mcpproxy/mcp_config.json".text;
  lowerDisabledMcpText = toLower disabledMcpText;
  disabledMcp = builtins.fromJSON disabledMcpText;
  disabledAgentMemoryCount = builtins.length (
    filter (server: server.name == "agentmemory") disabledMcp.mcpServers
  );
  disabledLaunchdAgentNames = filter (name: hasPrefix "agentmemory" name) (
    attrNames disabled.launchd.agents
  );
  disabledPackageNames = map packageNameOf disabled.home.packages;
  disabledAgentMemoryPackageNames = filter (
    name: hasPrefix "agentmemory" name || name == "restart-agentmemory"
  ) disabledPackageNames;
  disabledGeneratedText = concatStringsSep "\n" (
    [ disabledMcpText ]
    ++ map (value: if value ? text && value.text != null then discard value.text else "") (
      builtins.attrValues (
        lib.filterAttrs (name: _: builtins.match ".*agentmemory.*" name != null) disabled.home.file
      )
    )
  );

  iiiSummary =
    system:
    let
      overlay = import (src + "/flakes/agentmemory/pkgs/iii-engine.nix") { };
      fakeFinal = {
        stdenv.hostPlatform.system = system;
        fetchurl = args: { inherit (args) url hash; };
        stdenvNoCC.mkDerivation = args: args;
        lib.licenses.elastic20 = "elastic20";
      };
      probed = overlay fakeFinal { };
    in
    {
      definitions = attrNames probed;
      definesAgentMemory = builtins.elem "agentmemory" (attrNames probed);
      inherit (probed.iii-engine) pname version;
      sourceRevision = probed.iii-engine.passthru.sourceRevision;
      srcUrl = probed.iii-engine.src.url;
      srcHashIsSha256 = hasPrefix "sha256-" probed.iii-engine.src.hash;
    };
in
{
  suites."root/agentmemory-matrix".tests = [
    {
      name = "personal host wires the AgentMemory runtime";
      type = "unit";
      expected = {
        enable = true;
        dataDir = expectedDataDir;
        runtimeDir = expectedRuntimeDir;
        logDir = expectedLogDir;
        bearerReference = "agentmemory-bearer";
        launchd = expectedLaunchd;
        runtimeEnv = {
          settings = expectedRuntimeEnv;
          launchd = expectedRuntimeEnv;
        };
        secretReference = "op://Private/AgentMemory/Bearer";
        agentMemoryPackageNames = [
          "agentmemory"
          "agentmemory-status"
          "restart-agentmemory"
          "agentmemory-reap-sessions"
          "agentmemory-import-obsidian"
        ];
        hasObsidianImporter = true;
        hasNoBearerLiteral = true;
        settingsHaveNoSecretAssignment = true;
        urlsAgreeWithPorts = true;
      };
      actual = {
        inherit (agentMemory) enable;
        dataDir = toString agentMemory.dataDir;
        runtimeDir = toString agentMemory.runtimeDir;
        logDir = toString agentMemory.logDir;
        inherit (agentMemory) bearerReference;
        launchd = observedLaunchd;
        runtimeEnv = {
          settings = observedSettings;
          launchd = observedLaunchdEnvironment;
        };
        secretReference = host.home.mcp.keychainSecrets."agentmemory-bearer";
        inherit agentMemoryPackageNames;
        hasObsidianImporter = builtins.elem "agentmemory-import-obsidian" hostPackageNames;
        hasNoBearerLiteral = noBearerLiteral allGeneratedText;
        settingsHaveNoSecretAssignment = !(hasInfix ("AGENTMEMORY_SECRET" + "=") settingsText);
        urlsAgreeWithPorts =
          settings.AGENTMEMORY_URL == "http://127.0.0.1:${toString agentMemory.restPort}"
          && settings.AGENTMEMORY_VIEWER_URL == "http://127.0.0.1:${toString agentMemory.viewerPort}"
          && settings.III_URL == "ws://127.0.0.1:${toString agentMemory.enginePort}";
      };
    }
    {
      name = "the focused AgentMemory host-render matrix validates personal and disabled runtimes";
      type = "assertions";
      assertions = {
        "personal host enables AgentMemory" = agentMemory.enable;
        "personal host registers the AgentMemory MCP server exactly once" =
          builtins.length agentMemoryServers == 1;
        "personal mcpproxy config includes AgentMemory" = builtins.elem "agentmemory" mcpServerNames;
        "personal host omits the Obsidian MCP server" = !(builtins.elem "obsidian" mcpServerNames);
        "personal host omits the Obsidian vault-path option" =
          !(builtins.hasAttr "obsidianVaultPath" host.home.mcp);
        "personal host omits Obsidian MCP packages" = obsidianPackageNames == [ ];
        "personal host omits retired pipeline packages" = retiredPipelinePackageNames == [ ];
        "personal mcpproxy config omits Obsidian and retired pipeline references" = mcpViolations == [ ];
        "personal generated AgentMemory content contains no bearer literal" =
          noBearerLiteral allGeneratedText;
        "personal settings contain no AgentMemory secret assignment" =
          !(hasInfix ("AGENTMEMORY_SECRET" + "=") settingsText);
        "disabled AgentMemory variant is disabled" = disabledAgentMemory.enable == false;
        "disabled variant registers no AgentMemory launchd service" = disabledLaunchdAgentNames == [ ];
        "disabled variant writes no AgentMemory settings file" = !disabledSettingsPresent;
        "disabled variant installs no AgentMemory packages" = disabledAgentMemoryPackageNames == [ ];
        "disabled variant registers no AgentMemory MCP server" = disabledAgentMemoryCount == 0;
        "disabled variant mcpproxy config contains no AgentMemory reference" =
          !(search "agentmemory" lowerDisabledMcpText);
        "disabled variant generated content contains no bearer literal" =
          noBearerLiteral disabledGeneratedText;
      };
    }
    {
      name = "the effective AgentMemory package matches the selected overlay and module";
      type = "unit";
      expected = {
        pname = "agentmemory";
        patches = [
          "bm25-index-cap.patch"
          "disable-otel.patch"
        ];
        selectedPackageMatchesOverlay = true;
        moduleUsesSelectedPackage = true;
      };
      actual = {
        inherit (agentMemoryPackage) pname;
        patches = map (patch: builtins.baseNameOf (toString patch)) agentMemoryPackage.patches;
        selectedPackageMatchesOverlay =
          discard agentMemoryPackage.drvPath == discard overlayPackage.drvPath;
        moduleUsesSelectedPackage =
          discard host.programs.agentmemory.package.drvPath == discard agentMemoryPackage.drvPath;
      };
    }
    {
      name = "the separate iii-engine overlay agrees with the selected root package";
      type = "unit";
      expected = {
        aarch64 = {
          definitions = [ "iii-engine" ];
          definesAgentMemory = false;
          pname = iiiEnginePackage.pname or "";
          version = iiiEnginePackage.version or "";
          sourceRevision = iiiEnginePackage.passthru.sourceRevision or "";
          srcUrl = iiiEnginePackage.src.url or "";
          srcHashIsSha256 = true;
        };
        rootOverlay = {
          pname = iiiEnginePackage.pname or "";
          version = iiiEnginePackage.version or "";
          sourceRevision = iiiEnginePackage.passthru.sourceRevision or "";
          srcNameHasArm = true;
          srcUrl = iiiEnginePackage.src.url or "";
        };
      };
      actual = {
        aarch64 = iiiSummary "aarch64-darwin";
        rootOverlay = {
          inherit (iiiEnginePackage) pname version;
          sourceRevision = iiiEnginePackage.passthru.sourceRevision or "";
          srcNameHasArm = hasInfix "iii-aarch64-apple-darwin" (
            builtins.baseNameOf (toString iiiEnginePackage.src)
          );
          srcUrl = iiiEnginePackage.src.url or "";
        };
      };
    }
  ];
}
