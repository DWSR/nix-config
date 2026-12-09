{
  pkgs,
  homeManager,
  ...
}:
let
  inherit (pkgs) lib;

  fixturePackage = pkgs.runCommand "agentmemory-fixture" { } ''
    mkdir -p "$out/bin" "$out/lib/node_modules/@agentmemory/agentmemory/plugin/opencode"
    printf '#!/bin/sh\nexit 0\n' > "$out/bin/agentmemory"
    chmod +x "$out/bin/agentmemory"
    printf 'export const AgentmemoryCapturePlugin = {};\n' > "$out/lib/node_modules/@agentmemory/agentmemory/plugin/opencode/agentmemory-capture.ts"
  '';

  mkFixture =
    enable:
    homeManager.lib.homeManagerConfiguration {
      pkgs = pkgs.extend (_final: _prev: { agentmemory = fixturePackage; });
      modules = [
        ../../modules/agentmemory.nix
        {
          home.username = "agentmemory-fixture";
          home.homeDirectory = "/Users/agentmemory-fixture";
          home.stateVersion = "26.05";
          programs.agentmemory = lib.mkIf enable {
            enable = true;
            dataDir = "/tmp/agentmemory-fixture/data";
            runtimeDir = "/tmp/agentmemory-fixture/runtime";
            logDir = "/tmp/agentmemory-fixture/logs";
            restPort = 35111;
            streamPort = 35112;
            viewerPort = 35113;
            enginePort = 61134;
            bm25MaxEntries = 1234;
            bm25PersistMaxEntries = 567;
            bearerReference = "fixture-bearer";
          };
        }
      ];
    };

  summarize =
    config:
    let
      cfg = config.programs.agentmemory;
      settingsPath = "${cfg.runtimeDir}/.env";
      pluginPath = "opencode/plugins/agentmemory-capture.ts";
      agent = config.launchd.agents.agentmemory or null;
      reaper = config.launchd.agents.agentmemory-session-reaper or null;
    in
    {
      inherit (cfg) enable;
      packages = map (candidate: candidate.name or "") config.home.packages;
      inherit settingsPath;
      settings = config.home.file.${settingsPath}.text or null;
      launchd = lib.mapNullable (a: {
        label = a.config.Label;
        programArguments = map toString a.config.ProgramArguments;
        runAtLoad = a.config.RunAtLoad;
        keepAlive = a.config.KeepAlive;
        workingDirectory = toString a.config.WorkingDirectory;
        environment = a.config.EnvironmentVariables;
      }) agent;
      pluginSource = lib.mapNullable (file: toString file.source) (
        config.xdg.configFile.${pluginPath} or null
      );
      reaperLabel = lib.mapNullable (r: r.config.Label) reaper;
      reaperProgramArguments = lib.mapNullable (r: map toString r.config.ProgramArguments) reaper;
    };

  enabled = summarize (mkFixture true).config;
  disabled = summarize (mkFixture false).config;

  agentmemoryPackages =
    packages:
    builtins.filter (
      name: builtins.match "(agentmemory|restart-agentmemory|opencode-cache-validate).*" name != null
    ) packages;

  expectedSettings = {
    AGENTMEMORY_DATA_DIR = "/tmp/agentmemory-fixture/data";
    AGENTMEMORY_RUNTIME_DIR = "/tmp/agentmemory-fixture/runtime";
    AGENTMEMORY_URL = "http://127.0.0.1:35111";
    AGENTMEMORY_VIEWER_URL = "http://127.0.0.1:35113";
    AGENTMEMORY_SECRET_REFERENCE = "fixture-bearer";
    AGENTMEMORY_TOOLS = "core";
    AGENTMEMORY_BM25_MAX_ENTRIES = "1234";
    AGENTMEMORY_BM25_PERSIST_MAX_ENTRIES = "567";
    AGENTMEMORY_AUTO_COMPRESS = "false";
    AGENTMEMORY_III_VERSION = "0.11.5";
    OTEL_ENABLED = "false";
    OTEL_METRICS_ENABLED = "false";
    III_REST_PORT = "35111";
    III_STREAM_PORT = "35112";
    III_VIEWER_PORT = "35113";
    III_ENGINE_PORT = "61134";
    III_URL = "ws://127.0.0.1:61134";
  };

  expectedSettingsLines = lib.mapAttrsToList (name: value: "${name}=${value}") expectedSettings;

  expectedLaunchdEnvironment = builtins.removeAttrs expectedSettings [
    "AGENTMEMORY_URL"
    "AGENTMEMORY_VIEWER_URL"
  ];

  renderedSettingsLines = lib.splitString "\n" (enabled.settings or "");

  missingSettings = builtins.filter (
    line: !(lib.elem line renderedSettingsLines)
  ) expectedSettingsLines;

  launchdEnvironment = builtins.listToAttrs (
    map (name: {
      inherit name;
      value = enabled.launchd.environment.${name} or null;
    }) (builtins.attrNames expectedLaunchdEnvironment)
  );

  enabledActual = {
    inherit (enabled) enable;
    packages = lib.sort (a: b: a < b) (agentmemoryPackages enabled.packages);
    inherit (enabled) settingsPath;
    inherit missingSettings;
    inherit launchdEnvironment;
    launchdLabel = enabled.launchd.label;
    launchdProgramArgumentMatches = lib.hasSuffix "/bin/agentmemory" (
      lib.last enabled.launchd.programArguments
    );
    runAtLoad = enabled.launchd.runAtLoad;
    keepAlive = enabled.launchd.keepAlive;
    workingDirectory = enabled.launchd.workingDirectory;
    pluginSourceMatches =
      builtins.match ".*/lib/node_modules/@agentmemory/agentmemory/plugin/opencode/agentmemory-capture\\.ts" enabled.pluginSource
      != null;
    inherit (enabled) reaperLabel;
    reaperProgramArgumentMatches = lib.hasSuffix "/bin/agentmemory-reap-sessions" (
      lib.last enabled.reaperProgramArguments
    );
  };

  enabledExpected = {
    enable = true;
    packages = [
      "agentmemory"
      "agentmemory-import-obsidian"
      "agentmemory-reap-sessions"
      "agentmemory-status"
      "opencode-cache-validate"
      "restart-agentmemory"
    ];
    settingsPath = "/tmp/agentmemory-fixture/runtime/.env";
    missingSettings = [ ];
    inherit launchdEnvironment;
    launchdLabel = "dev.dwsr.agentmemory";
    launchdProgramArgumentMatches = true;
    runAtLoad = true;
    keepAlive = true;
    workingDirectory = "/tmp/agentmemory-fixture/runtime";
    pluginSourceMatches = true;
    reaperLabel = "dev.dwsr.agentmemory.session-reaper";
    reaperProgramArgumentMatches = true;
  };

  disabledActual = {
    inherit (disabled) enable;
    packages = agentmemoryPackages disabled.packages;
    inherit (disabled) settings;
    inherit (disabled) launchd;
    inherit (disabled) pluginSource;
    inherit (disabled) reaperLabel;
  };

  disabledExpected = {
    enable = false;
    packages = [ ];
    settings = null;
    launchd = null;
    pluginSource = null;
    reaperLabel = null;
  };
in
{
  suites."agentmemory/module-render".tests = [
    {
      name = "enabled rendering installs the runtime inventory and launchd service";
      type = "unit";
      expected = enabledExpected;
      actual = enabledActual;
    }
    {
      name = "disabled rendering contributes no runtime files, packages, or service";
      type = "unit";
      expected = disabledExpected;
      actual = disabledActual;
    }
  ];
}
