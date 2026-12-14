{
  pkgs,
  nixpkgs,
  homeManager,
  system,
  agentAssets,
  ...
}:
let
  inherit (pkgs) lib;

  # Neutral package so the fixture never needs a real OpenCode build.
  opencodeFixture = pkgs.runCommand "opencode-fixture" { } ''
    mkdir -p "$out/bin"
    printf '#!/bin/sh\nexit 0\n' >"$out/bin/opencode"
    chmod +x "$out/bin/opencode"
  '';

  agentsCcSdd = ../../checks/fixtures/agents-cc-sdd.md;
  kiroOrchestrator = ../../checks/fixtures/kiro-orchestrator.md;

  interfaceModule =
    { lib, ... }:
    {
      options.programs.agentmemory = {
        enable = lib.mkOption {
          type = lib.types.bool;
          default = false;
        };
        bearerReference = lib.mkOption {
          type = lib.types.str;
          default = "fixture-bearer";
        };
        restPort = lib.mkOption {
          type = lib.types.port;
          default = 3111;
        };
      };

      config.home.opencode.agentAssets = agentAssets;
    };

  mkRtkHome =
    extraModule:
    homeManager.lib.homeManagerConfiguration {
      pkgs = import nixpkgs {
        inherit system;
        config.allowUnfree = true;
      };
      modules = [
        ../../modules/opencode.nix
        ../../modules/opencode-rtk.nix
        "${homeManager}/modules/programs/opencode.nix"
        interfaceModule
        {
          home.username = "opencode-fixture";
          home.homeDirectory = "/Users/opencode-fixture";
          home.stateVersion = "26.05";
          manual.manpages.enable = false;

          home.opencode = {
            package = opencodeFixture;
            enableCaveman = true;
            inherit agentsCcSdd;
            kiroSpecOrchestrator = kiroOrchestrator;
          };

          programs.opencode-rtk = {
            enable = true;
            package = pkgs.rtk;
          };
        }
        extraModule
      ];
    };

  summarizeRtk =
    hm:
    let
      inherit (hm) config;
      rtk = config.programs.opencode-rtk;
      files = config.xdg.configFile;
      metadataFile = files.${rtk.metadataPath};
      rtkWrappers = builtins.filter (
        snippet: builtins.match ".*opencode_rtk_default.*" snippet != null
      ) config.home.opencode.wrapperCommands;
    in
    {
      enabled = rtk.enable;
      inherit (rtk) defaultEnabled usageTag;
      packageName = rtk.package.pname or rtk.package.name;
      pluginFilePresent = builtins.hasAttr "opencode/plugins/rtk.ts" files;
      pluginSource = toString files."opencode/plugins/rtk.ts".source;
      metadataTextPresent = metadataFile ? text;
      metadata = builtins.fromJSON metadataFile.text;
      operatorGuidePresent = builtins.hasAttr "opencode/rtk/README.md" files;
      operatorGuideText = files."opencode/rtk/README.md".text;
      packageInHomePackages = builtins.elem rtk.package config.home.packages;
      smokeTestPackageName = rtk.smokeTestPackage.name;
      smokeTestPackageInHomePackages = builtins.elem rtk.smokeTestPackage config.home.packages;
      rtkWrapperCount = builtins.length rtkWrappers;
      rtkWrapper = builtins.head rtkWrappers;
    };

  rtkEnabled = summarizeRtk (mkRtkHome { });
  rtkDefaultDisabled = summarizeRtk (mkRtkHome {
    programs.opencode-rtk.defaultEnabled = lib.mkForce false;
  });

  moduleText = builtins.readFile ../../modules/opencode-rtk.nix;
  forbiddenSessionPatterns = [
    "opencode-stable\\.db"
    "session[_-]?database"
    "session[_-]?history"
    "historical session data"
    "\\.local/share/opencode"
    "sqlite"
  ];
  lineMatches =
    pattern: text:
    lib.any (line: builtins.match ".*${pattern}.*" (lib.toLower line) != null) (
      lib.splitString "\n" text
    );

  wrapperContractOk =
    host:
    host.rtkWrapperCount == 1
    && lib.hasInfix "opencode_rtk_default=" host.rtkWrapper
    && lib.hasInfix "OPENCODE_RTK_USAGE_TAG" host.rtkWrapper
    && lib.hasInfix "RTK_TELEMETRY_DISABLED=\"1\"" host.rtkWrapper;
in
{
  suites."opencode/rtk-module".tests = [
    {
      name = "neutral host fixture renders RTK package, plugin, metadata, wrapper env, guide, and smoke package";
      type = "assertions";
      assertions = {
        "the fixture enables RTK and its host default" = rtkEnabled.enabled && rtkEnabled.defaultEnabled;
        "the selected RTK package is named rtk" = rtkEnabled.packageName == "rtk";
        "the usage tag is the launcher env placeholder" =
          rtkEnabled.usageTag == "{env:OPENCODE_RTK_USAGE_TAG}";
        "the plugin file is rendered from the repo contract source" =
          rtkEnabled.pluginFilePresent
          && lib.hasSuffix "/flakes/opencode/modules/opencode-plugins/rtk.ts" rtkEnabled.pluginSource;
        "the rendered metadata carries the feature and package provenance" =
          rtkEnabled.metadataTextPresent
          && rtkEnabled.metadata.feature == "rtk-install"
          && rtkEnabled.metadata.packageName == "rtk"
          && rtkEnabled.metadata.packageVersion == "0.40.0"
          && rtkEnabled.metadata.sourceOwner == "rtk-ai"
          && rtkEnabled.metadata.sourceRepo == "rtk"
          && rtkEnabled.metadata.sourceRev == "v0.40.0";
        "the rendered metadata carries the default state and env contract" =
          rtkEnabled.metadata.defaultEnabled
          && rtkEnabled.metadata.overrideEnv == "OPENCODE_RTK"
          && rtkEnabled.metadata.effectiveEnv == "OPENCODE_RTK_EFFECTIVE"
          && rtkEnabled.metadata.usageTagEnv == "OPENCODE_RTK_USAGE_TAG"
          && rtkEnabled.metadata.telemetryEnv == "RTK_TELEMETRY_DISABLED"
          && rtkEnabled.metadata.pluginPath == "opencode/plugins/rtk.ts";
        "the operator guide is rendered with the restart instruction" =
          rtkEnabled.operatorGuidePresent
          && lib.hasInfix "Restart OpenCode after a rebuild" rtkEnabled.operatorGuideText;
        "the RTK package is installed" = rtkEnabled.packageInHomePackages;
        "the smoke-test package is installed and named" =
          rtkEnabled.smokeTestPackageInHomePackages
          && builtins.match "rtk-opencode-smoke-test.*" rtkEnabled.smokeTestPackageName != null;
        "the wrapper carries the resolver contract" = wrapperContractOk rtkEnabled;
      };
    }
    {
      name = "host default override keeps RTK installed and allows per-launch enable state";
      type = "assertions";
      assertions = {
        "the module stays enabled while the host default is disabled" =
          rtkDefaultDisabled.enabled && !rtkDefaultDisabled.defaultEnabled;
        "the rendered metadata reflects the disabled host default" =
          rtkDefaultDisabled.metadata.defaultEnabled == false;
        "the package, plugin, and smoke-test package remain installed" =
          rtkDefaultDisabled.packageInHomePackages
          && rtkDefaultDisabled.pluginFilePresent
          && rtkDefaultDisabled.smokeTestPackageInHomePackages;
        "the wrapper still carries the resolver contract" = wrapperContractOk rtkDefaultDisabled;
        "the wrapper embeds the disabled host default" =
          lib.hasInfix "opencode_rtk_default=\"disabled\"" rtkDefaultDisabled.rtkWrapper;
      };
    }
    {
      name = "RTK integration does not introduce OpenCode session database or history writers";
      type = "assertions";
      assertions = {
        "the module source is readable" = builtins.isString moduleText && moduleText != "";
      }
      // lib.listToAttrs (
        map (pattern: {
          name = "the module source does not match ${pattern}";
          value = !(lineMatches pattern moduleText);
        }) forbiddenSessionPatterns
      );
    }
  ];
}
