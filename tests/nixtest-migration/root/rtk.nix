# Root-owned RTK host-wiring Nixtest cases (spec nixtest-root-contracts, task
# 2.13; Requirements 1.1-1.4, 2.1, 2.4, 3.1-3.3, 4.1, 4.2, 4.4, 5.1-5.4).
#
# The subjects are the actual personal Darwin Home Manager configuration and
# the same host extended with `programs.opencode-rtk.defaultEnabled = false`.
# The cases read the declared RTK package, plugin, metadata, operator guide,
# wrapper commands, and smoke package; they never activate the host, start
# OpenCode, execute the wrapper resolver, build the RTK package, or read a
# secret. The peer assertion negative, wrapper-resolver execution, and plugin
# startup/rewrite behavior stay in the legacy `rtk-opencode-tests` and area
# `rtk-opencode-fixture` runtime suites.
{
  lib,
  personal,
  defaultDisabled,
  src,
  ...
}:
let
  inherit (lib) filter hasInfix toLower;

  discard = value: builtins.unsafeDiscardStringContext value;

  search = pattern: text: builtins.length (builtins.split pattern text) > 1;

  # Collapse all whitespace runs so the rendered wrapper can be compared as a
  # normalized declaration without depending on the Home Manager snippet's
  # indentation.
  collapse =
    text:
    builtins.concatStringsSep " " (
      builtins.filter builtins.isString (builtins.split "[[:space:]]+" text)
    );

  summarize =
    host:
    let
      rtk = host.programs.opencode-rtk;
      files = host.xdg.configFile;
      metadataFile = files.${rtk.metadataPath};
      metadata = builtins.fromJSON metadataFile.text;
      wrappers = builtins.filter (
        snippet: builtins.match ".*opencode_rtk_default.*" snippet != null
      ) host.home.opencode.wrapperCommands;
      wrapper = discard (builtins.concatStringsSep "\n" wrappers);
      pluginSource = discard (toString files."opencode/plugins/rtk.ts".source);
      guideText = discard files."opencode/rtk/README.md".text;
      packageBinPath = discard "${rtk.package}/bin";
      defaultState = if rtk.defaultEnabled then "enabled" else "disabled";
    in
    {
      inherit (rtk)
        enable
        defaultEnabled
        usageTag
        metadataPath
        ;
      packageName = rtk.package.pname or rtk.package.name;
      packageVersion = rtk.package.version;
      inherit metadata;
      metadataTextPresent = metadataFile ? text;
      pluginFilePresent = builtins.hasAttr "opencode/plugins/rtk.ts" files;
      pluginSourceIsRepositoryPlugin =
        builtins.match ".*/flakes/opencode/modules/opencode-plugins/rtk\\.ts" pluginSource != null;
      operatorGuidePresent = builtins.hasAttr "opencode/rtk/README.md" files;
      operatorGuideRestartGuidance = search "Restart OpenCode after a rebuild" guideText;
      packageInHomePackages = builtins.elem rtk.package host.home.packages;
      smokeTestPackageNameIsVerifier =
        builtins.match "rtk-opencode-smoke-test.*" rtk.smokeTestPackage.name != null;
      smokeTestPackageInHomePackages = builtins.elem rtk.smokeTestPackage host.home.packages;
      wrapperCount = builtins.length wrappers;
      wrapperPrependsRtkBin = hasInfix "${packageBinPath}:" wrapper;
      inherit defaultState;
      wrapperDeclaresDefaultState = hasInfix ''opencode_rtk_default="${defaultState}"'' wrapper;
    };

  resolverSummary =
    host:
    let
      rtk = host.programs.opencode-rtk;
      wrappers = builtins.filter (
        snippet: builtins.match ".*opencode_rtk_default.*" snippet != null
      ) host.home.opencode.wrapperCommands;
      wrapper = discard (builtins.concatStringsSep "\n" wrappers);
      flat = collapse wrapper;
      contains = needle: hasInfix needle flat;
      defaultState = if rtk.defaultEnabled then "enabled" else "disabled";
    in
    {
      inherit defaultState;
      defaultStateDeclared = contains ''opencode_rtk_default="${defaultState}"'';
      emptyOverrideUsesDefault = contains ''opencode_rtk_requested="$opencode_rtk_default"'';
      enabledOverrideArm = contains ''"1"|"true"|"enabled") opencode_rtk_requested="enabled"'';
      disabledOverrideArm = contains ''"0"|"false"|"disabled") opencode_rtk_requested="disabled" opencode_rtk_disable_reason="override"'';
      hostDefaultReason = contains ''opencode_rtk_disable_reason="host-default"'';
      usageTagExport = contains ''export OPENCODE_RTK_USAGE_TAG="rtk:$opencode_rtk_requested"'';
      effectiveExport = contains ''export OPENCODE_RTK_EFFECTIVE="$opencode_rtk_requested"'';
      disableReasonExport = contains ''export OPENCODE_RTK_DISABLE_REASON="$opencode_rtk_disable_reason"'';
      telemetryForcedOff = contains ''export RTK_TELEMETRY_DISABLED="1"'';
      invalidOverrideTag = contains ''export OPENCODE_RTK_USAGE_TAG="rtk:disabled"'';
      invalidOverrideReason = contains ''export OPENCODE_RTK_DISABLE_REASON="invalid-override"'';
      missingBinaryReason = contains ''opencode_rtk_disable_reason="missing-binary"'';
    };

  resolverExpected = defaultState: {
    inherit defaultState;
    defaultStateDeclared = true;
    emptyOverrideUsesDefault = true;
    enabledOverrideArm = true;
    disabledOverrideArm = true;
    hostDefaultReason = true;
    usageTagExport = true;
    effectiveExport = true;
    disableReasonExport = true;
    telemetryForcedOff = true;
    invalidOverrideTag = true;
    invalidOverrideReason = true;
    missingBinaryReason = true;
  };

  moduleSource = builtins.readFile (src + "/flakes/opencode/modules/opencode-rtk.nix");
  lowerModuleSource = toLower moduleSource;
  forbiddenPatterns = [
    "opencode-stable\\.db"
    "session[_-]?database"
    "session[_-]?history"
    "historical session data"
    "\\.local/share/opencode"
    "sqlite"
  ];
  forbiddenViolations = filter (
    pattern: search (toLower pattern) lowerModuleSource
  ) forbiddenPatterns;

  personalSummary = summarize personal;
  disabledSummary = summarize defaultDisabled;
in
{
  suites."root/rtk".tests = [
    {
      name = "personal host renders RTK package, plugin, metadata, wrapper env, guide, and smoke package";
      type = "unit";
      expected = {
        enable = true;
        defaultEnabled = true;
        packageName = "rtk";
        packageVersion = "0.40.0";
        usageTag = "{env:OPENCODE_RTK_USAGE_TAG}";
        metadataPath = "opencode/rtk/metadata.json";
        metadata = {
          feature = "rtk-install";
          packageName = "rtk";
          packageVersion = "0.40.0";
          sourceOwner = "rtk-ai";
          sourceRepo = "rtk";
          sourceRev = "v0.40.0";
          defaultEnabled = true;
          overrideEnv = "OPENCODE_RTK";
          effectiveEnv = "OPENCODE_RTK_EFFECTIVE";
          usageTagEnv = "OPENCODE_RTK_USAGE_TAG";
          telemetryEnv = "RTK_TELEMETRY_DISABLED";
          pluginPath = "opencode/plugins/rtk.ts";
        };
        metadataTextPresent = true;
        pluginFilePresent = true;
        pluginSourceIsRepositoryPlugin = true;
        operatorGuidePresent = true;
        operatorGuideRestartGuidance = true;
        packageInHomePackages = true;
        smokeTestPackageNameIsVerifier = true;
        smokeTestPackageInHomePackages = true;
        wrapperCount = 1;
        defaultState = "enabled";
        wrapperDeclaresDefaultState = true;
        wrapperPrependsRtkBin = true;
      };
      actual = personalSummary;
    }
    {
      name = "host default override keeps RTK installed and allows per-launch enable state";
      type = "unit";
      expected = {
        enable = true;
        defaultEnabled = false;
        metadataDefaultEnabled = false;
        packageInHomePackages = true;
        pluginFilePresent = true;
        smokeTestPackageInHomePackages = true;
        wrapperCount = 1;
        defaultState = "disabled";
        wrapperDeclaresDefaultState = true;
      };
      actual = {
        inherit (disabledSummary)
          enable
          defaultEnabled
          packageInHomePackages
          pluginFilePresent
          smokeTestPackageInHomePackages
          wrapperCount
          defaultState
          wrapperDeclaresDefaultState
          ;
        metadataDefaultEnabled = disabledSummary.metadata.defaultEnabled;
      };
    }
    {
      name = "wrapper resolver emits RTK usage tags for default and per-launch override states";
      type = "unit";
      expected = {
        enabledDefault = resolverExpected "enabled";
        disabledDefault = resolverExpected "disabled";
      };
      actual = {
        enabledDefault = resolverSummary personal;
        disabledDefault = resolverSummary defaultDisabled;
      };
    }
    {
      name = "RTK integration does not introduce OpenCode session database or history writers";
      type = "unit";
      expected = [ ];
      actual = forbiddenViolations;
    }
  ];
}
