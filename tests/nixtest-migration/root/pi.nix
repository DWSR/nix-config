{
  lib,
  personal,
  disabled,
  ...
}:
let
  inherit (lib) filter toLower;

  discard = value: builtins.unsafeDiscardStringContext value;

  search = pattern: text: builtins.length (builtins.split pattern text) > 1;

  word = pattern: "(^|[^[:alnum:]_])${pattern}([^[:alnum:]_]|$)";

  pi = personal.programs.pi.coding-agent;
  disabledPi = disabled.programs.pi.coding-agent;

  extensions = map discard pi.extensions;
  skills = map discard pi.skills;
  flySkillSource = discard (toString personal.xdg.configFile."opencode/skills/fly".source);
  instructions = discard (builtins.readFile pi.rules);
  lowerInstructions = toLower instructions;

  hasExtension =
    pattern: builtins.any (extension: builtins.match pattern extension != null) extensions;

  retiredWorkflowPatterns = [
    (word "obsidian")
    (word "vault")
    (word "mocs?")
    "memories/"
    "(vault|memory|obsidian)[-_ ]path"
    "write-note"
    "read-note"
    "list-notes"
    "search-by-tags"
    "search-vault"
    (word "memory-sync")
    (word "vault-curator")
    (word "vault-synthesizer")
  ];
  retiredWorkflow = builtins.any (pattern: search pattern lowerInstructions) retiredWorkflowPatterns;

  disabledPiPackageNames = map (package: package.name or "") disabled.home.packages;
  disabledPiFileNames =
    builtins.attrNames disabled.xdg.configFile ++ builtins.attrNames disabled.home.file;
  disabledPiFiles = filter (
    name: builtins.match "pi/.*" name != null || builtins.match ".*/pi/.*" name != null
  ) disabledPiFileNames;
  disabledPiPackages = filter (
    name: builtins.match "(pi|pi-.*|rpiv-.*|ponytail-.*)" name != null
  ) disabledPiPackageNames;
  disabledPiActivationPresent = builtins.hasAttr "piAgentMemorySecret" disabled.home.activation;
  disabledPiInstalled = builtins.elem disabledPi.finalPackage disabled.home.packages;
in
{
  suites."root/pi".tests = [
    {
      name = "OpenCode and Pi rendered startup contracts keep the shortened preflight and AgentMemory gate";
      type = "unit";
      expected = {
        enable = true;
        agentMemoryUrl = "http://127.0.0.1:3111";
        agentMemoryExtension = true;
        mcpproxyExtension = true;
        mcpPort = 8080;
        instructionAsset = true;
        stockAgentMemoryGuidance = true;
        retiredVaultWorkflow = false;
        flySkill = true;
      };
      actual = {
        inherit (pi) enable;
        agentMemoryUrl = pi.environment.AGENTMEMORY_URL.value;
        agentMemoryExtension = hasExtension ".*/integrations/pi/index\\.ts";
        mcpproxyExtension = hasExtension ".*pi-mcpproxy-go-[^/]*/index\\.ts";
        mcpPort = personal.home.mcp.listenPort;
        instructionAsset =
          builtins.match ".*/assets/instructions\\.md" (discard (toString pi.rules)) != null;
        stockAgentMemoryGuidance =
          search "agentmemory" lowerInstructions
          && search "memory_(recall|smart_search)" instructions
          && search "memory_(save|lesson_save)" instructions
          && search "retrieve_tools" instructions
          && search "mcpproxy" lowerInstructions;
        retiredVaultWorkflow = retiredWorkflow;
        flySkill =
          builtins.elem flySkillSource skills
          && builtins.match ".*/plugins/fly/skills/fly" flySkillSource != null;
      };
    }
    {
      name = "disabled Pi coding-agent contributes no rendered extension, rule, package, or AgentMemory wiring";
      type = "unit";
      expected = {
        enable = false;
        files = [ ];
        packages = [ ];
        activationPresent = false;
        installed = false;
      };
      actual = {
        inherit (disabledPi) enable;
        files = disabledPiFiles;
        packages = disabledPiPackages;
        activationPresent = disabledPiActivationPresent;
        installed = disabledPiInstalled;
      };
    }
  ];
}
