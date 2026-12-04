# Root binding for the reusable OpenCode web-console module
# (flakes/opencode/modules/opencode-web.nix). The guest identity, credential
# paths, LiteLLM catalog projection, SDD exports, Fabro workflow skill, and
# subagent prompts are supplied here; the service unit itself is owned by the
# OpenCode area.
{
  areaFabro,
  areaOpencode,
  areaSdd,
  config,
  litellmOpenCodeCatalog,
  pkgs,
  ...
}:
let
  ccSddInit = areaSdd.lib.mkCcSddInit {
    inherit pkgs;
    inherit (pkgs) cc-sdd-skills;
  };

  opencodePaths = areaOpencode.lib.pathsFor pkgs.stdenv.hostPlatform.system;
  cavemanSnippet = builtins.readFile opencodePaths.cavemanLite;
  withCaveman =
    base:
    pkgs.writeText (baseNameOf (toString base)) (builtins.readFile base + "\n\n" + cavemanSnippet);
in
{
  fabro.opencode = {
    enable = true;
    package = pkgs.opencode-pinned;
    environmentFile = config.sops.templates."opencode-env".path;
    signingKeyFile = config.sops.secrets."opencode-signing-key".path;
    litellmCatalog = litellmOpenCodeCatalog;
    userName = "Brandon McNama";
    userEmail = "brandonmcnama@outlook.com";
    agentsMd = builtins.readFile opencodePaths.guestAgentsMd;
    sddAgentsMd = builtins.readFile areaSdd.lib.paths.agentsCcSdd;
    inherit ccSddInit;
    sddCli = pkgs.cc-sdd;
    sddSkillsPackage = pkgs.cc-sdd-skills;
    ghStackPackage = pkgs.unstable.gh-stack;
    agentPrompts = {
      nix-pkg = withCaveman opencodePaths.agentNixPkg;
      kiro-spec-orchestrator = withCaveman areaSdd.lib.paths.kiroSpecOrchestrator;
      nvim-tailor = withCaveman opencodePaths.agentNvimTailor;
      security-auditor = withCaveman opencodePaths.agentSecurityAuditor;
    };
    skills = [
      {
        name = "fabro-workflow";
        source = areaFabro.lib.paths.fabroWorkflowSkill;
      }
      {
        name = "process-flow-diagram";
        source = opencodePaths.processFlowDiagramSkill;
      }
      {
        name = "architecture-diagram";
        source = opencodePaths.architectureDiagramSkill;
      }
    ];
  };
}
