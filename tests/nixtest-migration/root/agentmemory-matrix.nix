# Root-owned AgentMemory matrix and package-selection Nixtest cases (spec
# nixtest-root-contracts, task 2.11; Requirements 1.1-1.4, 2.1, 2.2, 2.4,
# 3.1-3.3, 4.1, 4.2, 4.4, 5.1-5.4).
#
# The subjects are the actual personal Darwin Home Manager configuration, the
# same host extended with `programs.agentmemory.enable = false`, the actual
# root package selection (`agentMemoryPackage = pkgs.agentmemory` and
# `pkgs.iii-engine`), and the declarative root flake/overlay sources. The
# cases never build or read package contents, never start the daemon or any
# importer, never activate the host, and never read a secret value. Package
# contents, activation, and importer behavior are covered by the area's own
# fixtures.
{
  lib,
  personal,
  disabled,
  agentMemoryPackage,
  overlayPackage,
  upstreamVersion,
  iiiEnginePackage,
  src,
  ...
}:
let
  inherit (lib)
    attrNames
    concatStringsSep
    filter
    hasInfix
    hasPrefix
    mapAttrs
    toLower
    ;

  search = pattern: text: builtins.length (builtins.split pattern text) > 1;

  discard = value: builtins.unsafeDiscardStringContext value;

  packageNameOf = package: package.name or package.pname or "";

  host = personal;
  agentMemory = host.programs.agentmemory;
  settingsPath = "${agentMemory.runtimeDir}/.env";
  settingsPresent = builtins.hasAttr settingsPath host.home.file;
  settingsText = if settingsPresent then discard host.home.file.${settingsPath}.text else "";
  mcpText = discard host.xdg.configFile."mcpproxy/mcp_config.json".text;
  lowerMcpText = toLower mcpText;
  mcp = builtins.fromJSON mcpText;
  mcpServerNames = map (server: server.name) mcp.mcpServers;
  agentMemoryServers = filter (server: server.name == "agentmemory") mcp.mcpServers;
  homeTexts = map (value: if value ? text && value.text != null then discard value.text else "") (
    builtins.attrValues (
      lib.filterAttrs (name: _: builtins.match ".*agentmemory.*" name != null) host.home.file
    )
  );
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

  urlsOf =
    text:
    let
      lines = lib.splitString "\n" text;
      urlLines = builtins.filter (line: builtins.match ".*=.*://.*" line != null) lines;
    in
    map (line: builtins.elemAt (lib.splitString "=" line) 1) urlLines;

  noBearerLiteral =
    text:
    !(builtins.any (
      line:
      builtins.match ".*AGENTMEMORY_SECRET[[:space:]]*=[[:space:]]*[\"']?[A-Za-z0-9][A-Za-z0-9._-]{7,}.*" line
      != null
      || builtins.match ".*Authorization:[[:space:]]*Bearer[[:space:]]+[A-Za-z0-9]{8,}.*" line != null
    ) (lib.splitString "\n" text));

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
          discard (builtins.head agentMemoryJob.config.ProgramArguments)
        );
        EnvironmentVariables = mapAttrs (_: discard) agentMemoryJob.config.EnvironmentVariables;
        StandardOutPath = discard agentMemoryJob.config.StandardOutPath;
        StandardErrorPath = discard agentMemoryJob.config.StandardErrorPath;
      };

  expectedDataDir = "${host.xdg.dataHome}/agentmemory";
  expectedRuntimeDir = "${host.home.homeDirectory}/.agentmemory";
  expectedLogDir = "${host.home.homeDirectory}/Library/Logs/agentmemory";
  expectedLaunchdEnvironment = {
    AGENTMEMORY_DATA_DIR = expectedDataDir;
    AGENTMEMORY_RUNTIME_DIR = expectedRuntimeDir;
    AGENTMEMORY_SECRET_REFERENCE = "agentmemory-bearer";
    AGENTMEMORY_TOOLS = "core";
    AGENTMEMORY_BM25_MAX_ENTRIES = "100000";
    AGENTMEMORY_BM25_PERSIST_MAX_ENTRIES = "50000";
    AGENTMEMORY_AUTO_COMPRESS = "false";
    AGENTMEMORY_III_VERSION = "0.11.5";
    OTEL_ENABLED = "false";
    OTEL_METRICS_ENABLED = "false";
    III_REST_PORT = "3111";
    III_STREAM_PORT = "3112";
    III_VIEWER_PORT = "3113";
    III_ENGINE_PORT = "49134";
    III_URL = "ws://127.0.0.1:49134";
  };
  expectedLaunchd = {
    Label = "dev.dwsr.agentmemory";
    RunAtLoad = true;
    KeepAlive = true;
    ProgramArgumentCount = 1;
    ProgramArgumentBasename = "agentmemory";
    EnvironmentVariables = expectedLaunchdEnvironment;
    StandardOutPath = "${expectedLogDir}/agentmemory.log";
    StandardErrorPath = "${expectedLogDir}/agentmemory.error.log";
  };
  expectedSettings =
    concatStringsSep "\n" [
      "AGENTMEMORY_DATA_DIR=${expectedDataDir}"
      "AGENTMEMORY_RUNTIME_DIR=${expectedRuntimeDir}"
      "AGENTMEMORY_URL=http://127.0.0.1:3111"
      "AGENTMEMORY_VIEWER_URL=http://127.0.0.1:3113"
      "AGENTMEMORY_SECRET_REFERENCE=agentmemory-bearer"
      "AGENTMEMORY_TOOLS=core"
      "AGENTMEMORY_BM25_MAX_ENTRIES=100000"
      "AGENTMEMORY_BM25_PERSIST_MAX_ENTRIES=50000"
      "AGENTMEMORY_AUTO_COMPRESS=false"
      "AGENTMEMORY_III_VERSION=0.11.5"
      "OTEL_ENABLED=false"
      "OTEL_METRICS_ENABLED=false"
      "III_REST_PORT=3111"
      "III_STREAM_PORT=3112"
      "III_VIEWER_PORT=3113"
      "III_ENGINE_PORT=49134"
      "III_URL=ws://127.0.0.1:49134"
    ]
    + "\n";
  expectedUrls = [
    "http://127.0.0.1:3111"
    "http://127.0.0.1:3113"
    "ws://127.0.0.1:49134"
  ];

  allGeneratedText = concatStringsSep "\n" (
    [
      settingsText
      mcpText
      (if launchdSummary == null then "" else builtins.toJSON launchdSummary.EnvironmentVariables)
    ]
    ++ homeTexts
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
  disabledHomeTexts =
    map (value: if value ? text && value.text != null then discard value.text else "")
      (
        builtins.attrValues (
          lib.filterAttrs (name: _: builtins.match ".*agentmemory.*" name != null) disabled.home.file
        )
      );
  disabledGeneratedText = concatStringsSep "\n" ( [ disabledMcpText ] ++ disabledHomeTexts );

  flakeSource = builtins.readFile (src + "/flake.nix");
  compositionSource = builtins.readFile (src + "/flake/outputs.nix");
  rootOverlaySource = builtins.readFile (src + "/overlays/default.nix");
  packageOverlaySource = builtins.readFile (src + "/flakes/agentmemory/pkgs/agentmemory.nix");
  moduleSource = builtins.readFile (src + "/flakes/agentmemory/modules/agentmemory.nix");
  iiiOverlaySource = builtins.readFile (src + "/flakes/agentmemory/pkgs/iii-engine.nix");

  flakePinsUpstream = hasInfix "github:DWSR/agentmemory" flakeSource;
  rootOverlaySelectsAreaOverlay =
    hasInfix "agentmemory = inputs.area-agentmemory.overlays.agentmemory" rootOverlaySource
    && hasInfix "(agentmemory final prev)" rootOverlaySource;
  compositionSelectsPkgs = hasInfix "agentMemoryPackage = pkgs.agentmemory" compositionSource;
  moduleDefaultsToPkgs = hasInfix "default = pkgs.agentmemory" moduleSource;
  packageOverlayRetainsPatchesAndNpmDeps =
    hasInfix "agentmemory =" packageOverlaySource
    && hasInfix "overrideAttrs" packageOverlaySource
    && hasInfix "inputs.agentmemory.packages" packageOverlaySource
    && hasInfix "npmDeps = final.importNpmLock" packageOverlaySource
    && hasInfix "npmConfigHook = final.importNpmLock.npmConfigHook" packageOverlaySource;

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

  sourcePinsBothDarwinReleases =
    hasInfix "iii-aarch64-apple-darwin" iiiOverlaySource
    && hasInfix "iii-x86_64-apple-darwin" iiiOverlaySource
    && hasInfix "iiiVersion = \"0.11.5\"" iiiOverlaySource
    && hasInfix "iiiRevision = " iiiOverlaySource;
  sourceHasNoSecondAgentMemoryDefinition =
    !(search "buildNpmPackage" iiiOverlaySource)
    && !(search "agentmemory[[:space:]]*=" iiiOverlaySource);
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
        ports = {
          rest = 3111;
          stream = 3112;
          viewer = 3113;
          engine = 49134;
        };
        bearerReference = "agentmemory-bearer";
        launchd = expectedLaunchd;
        settings = expectedSettings;
        urls = expectedUrls;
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
        settingsHasNoSecretAssignment = true;
      };
      actual = {
        inherit (agentMemory) enable;
        dataDir = toString agentMemory.dataDir;
        runtimeDir = toString agentMemory.runtimeDir;
        logDir = toString agentMemory.logDir;
        ports = {
          rest = agentMemory.restPort;
          stream = agentMemory.streamPort;
          viewer = agentMemory.viewerPort;
          engine = agentMemory.enginePort;
        };
        inherit (agentMemory) bearerReference;
        launchd = launchdSummary;
        settings = settingsText;
        urls = urlsOf settingsText;
        secretReference = host.home.mcp.keychainSecrets."agentmemory-bearer";
        inherit agentMemoryPackageNames;
        hasObsidianImporter = builtins.elem "agentmemory-import-obsidian" hostPackageNames;
        hasNoBearerLiteral = noBearerLiteral allGeneratedText;
        settingsHasNoSecretAssignment = !(hasInfix ("AGENTMEMORY_SECRET" + "=") settingsText);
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
      name = "the effective AgentMemory package comes from the flake and retains its patches";
      type = "unit";
      expected = {
        pname = "agentmemory";
        version = upstreamVersion;
        sourceRevision = "0d9306db408b1243a5b27dfa0d0c3c2790d9f6a6";
        iiiVersion = "0.11.5";
        iiiRevision = "iii/v0.11.5";
        patches = [
          "bm25-index-cap.patch"
          "disable-otel.patch"
        ];
        selectedPackageMatchesOverlay = true;
        moduleUsesSelectedPackage = true;
        flakePinsUpstream = true;
        rootOverlaySelectsAreaOverlay = true;
        compositionSelectsPkgs = true;
        moduleDefaultsToPkgs = true;
        packageOverlayRetainsPatchesAndNpmDeps = true;
      };
      actual = {
        inherit (agentMemoryPackage)
          pname
          version
          sourceRevision
          iiiVersion
          iiiRevision
          ;
        patches = map (patch: builtins.baseNameOf (toString patch)) agentMemoryPackage.patches;
        selectedPackageMatchesOverlay =
          discard agentMemoryPackage.drvPath == discard overlayPackage.drvPath;
        moduleUsesSelectedPackage =
          discard host.programs.agentmemory.package.drvPath == discard agentMemoryPackage.drvPath;
        inherit
          flakePinsUpstream
          rootOverlaySelectsAreaOverlay
          compositionSelectsPkgs
          moduleDefaultsToPkgs
          packageOverlayRetainsPatchesAndNpmDeps
          ;
      };
    }
    {
      name = "the separate iii-engine overlay pins both Darwin releases without a second AgentMemory definition";
      type = "unit";
      expected = {
        aarch64 = {
          definitions = [ "iii-engine" ];
          definesAgentMemory = false;
          pname = "iii-engine";
          version = "0.11.5";
          sourceRevision = "iii/v0.11.5";
          srcUrl = "https://github.com/iii-hq/iii/releases/download/iii/v0.11.5/iii-aarch64-apple-darwin.tar.gz";
          srcHashIsSha256 = true;
        };
        x86_64 = {
          definitions = [ "iii-engine" ];
          definesAgentMemory = false;
          pname = "iii-engine";
          version = "0.11.5";
          sourceRevision = "iii/v0.11.5";
          srcUrl = "https://github.com/iii-hq/iii/releases/download/iii/v0.11.5/iii-x86_64-apple-darwin.tar.gz";
          srcHashIsSha256 = true;
        };
        rootOverlay = {
          pname = "iii-engine";
          version = "0.11.5";
          sourceRevision = "iii/v0.11.5";
          srcNameHasArm = true;
          srcUrl = "https://github.com/iii-hq/iii/releases/download/iii/v0.11.5/iii-aarch64-apple-darwin.tar.gz";
        };
        sourcePinsBothDarwinReleases = true;
        sourceHasNoSecondAgentMemoryDefinition = true;
      };
      actual = {
        aarch64 = iiiSummary "aarch64-darwin";
        x86_64 = iiiSummary "x86_64-darwin";
        rootOverlay = {
          inherit (iiiEnginePackage) pname version sourceRevision;
          srcNameHasArm = hasInfix "iii-aarch64-apple-darwin" (
            builtins.baseNameOf (toString iiiEnginePackage.src)
          );
          srcUrl = iiiEnginePackage.src.url or "";
        };
        inherit sourcePinsBothDarwinReleases sourceHasNoSecondAgentMemoryDefinition;
      };
    }
  ];
}
