{
  pkgs,
  ...
}:
let
  inherit (pkgs) lib;

  cliWrapperSource = builtins.readFile ../../scripts/subagent-context-budget.nix;
  smokeWrapperSource = builtins.readFile ../../scripts/subagent-context-budget-smoke-test.nix;
  moduleSource = builtins.readFile ../../modules/subagent-context-budget.nix;

  lineMatches =
    pattern: text:
    lib.any (line: builtins.match ".*${pattern}.*" line != null) (lib.splitString "\n" text);

  smokeWrapperTerms = [
    "name = \"subagent-context-budget-smoke-test\""
    "SUBAGENT_CONTEXT_BUDGET_SMOKE_CLI"
    "SUBAGENT_CONTEXT_BUDGET_SMOKE_METADATA"
    "SUBAGENT_CONTEXT_BUDGET_SMOKE_PLUGIN_SELF_CHECK"
    "SUBAGENT_CONTEXT_BUDGET_SMOKE_CATALOG"
    "[smoke-test-failure: %s] %s\\n"
    "cli_missing"
    "metadata_missing"
    "metadata_invalid"
    "plugin_self_check_failed"
    "smoke_plan_failed"
    "smoke-plan"
  ];
in
{
  suites."opencode/subagent-context-budget-module".tests = [
    {
      name = "subagent-context-budget CLI Nix wrapper installs expected binary";
      type = "assertions";
      assertions = {
        "the wrapper is a writeShellApplication named subagent-context-budget" =
          lineMatches "name[[:space:]]*=[[:space:]]*\"subagent-context-budget\"" cliWrapperSource;
        "the wrapper runs on nodejs" = lib.hasInfix "nodejs" cliWrapperSource;
        "the wrapper execs subagent-context-budget.js" =
          lib.hasInfix "subagent-context-budget.js" cliWrapperSource;
      };
    }
    {
      name = "runtime smoke wrapper exposes deterministic checks and override environment";
      type = "assertions";
      assertions = lib.listToAttrs (
        map (term: {
          name = "the smoke wrapper includes ${term}";
          value = lib.hasInfix term smokeWrapperSource;
        }) smokeWrapperTerms
      );
    }
    {
      name = "Home Manager module exposes and installs CLI and smoke-test packages";
      type = "assertions";
      assertions = {
        "the module callPackage-resolves the CLI wrapper" =
          lineMatches "pkgs\\.callPackage[[:space:]]+\\.\\./scripts/subagent-context-budget\\.nix" moduleSource;
        "the module callPackage-resolves the smoke wrapper" =
          lineMatches "pkgs\\.callPackage[[:space:]]+\\.\\./scripts/subagent-context-budget-smoke-test\\.nix" moduleSource;
        "the module declares read-only package options" =
          lineMatches "package[[:space:]]*=[[:space:]]*lib\\.mkOption" moduleSource
          && lineMatches "smokeTestPackage[[:space:]]*=[[:space:]]*lib\\.mkOption" moduleSource
          && lineMatches "readOnly[[:space:]]*=[[:space:]]*true" moduleSource;
        "the module installs both configured packages in home.packages" =
          lineMatches "home\\.packages[[:space:]]*=[[:space:]]*\\[" moduleSource
          && lib.hasInfix "cfg.package" moduleSource
          && lib.hasInfix "cfg.smokeTestPackage" moduleSource;
      };
    }
  ];
}
