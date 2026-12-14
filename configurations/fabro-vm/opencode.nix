# Root binding for the reusable OpenCode web-console module
# (flakes/opencode/modules/opencode-web.nix). The guest identity, credential
# paths, LiteLLM catalog projection, SDD exports, Fabro workflow skill, and
# subagent prompts are supplied here; the service unit itself is owned by the
# OpenCode area.
{
  areaAgents,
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

  withCaveman = base: pkgs.writeText (baseNameOf (toString base)) (areaAgents.lib.caveman.apply base);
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
    agentsMd = builtins.readFile areaAgents.lib.instructions.guest;
    sddAgentsMd = builtins.readFile areaAgents.lib.instructions.sdd;
    inherit ccSddInit;
    sddCli = pkgs.cc-sdd;
    sddSkillsPackage = pkgs.cc-sdd-skills;
    ghStackPackage = pkgs.unstable.gh-stack;
    agentPrompts = {
      nix-pkg = withCaveman areaAgents.lib.agents.nix-pkg;
      kiro-spec-orchestrator = withCaveman areaAgents.lib.agents.kiro-spec-orchestrator;
      nvim-tailor = withCaveman areaAgents.lib.agents.nvim-tailor;
      security-auditor = withCaveman areaAgents.lib.agents.security-auditor;
    };
    skills = [
      {
        name = "fabro-workflow";
        source = areaAgents.lib.skills.fabro-workflow;
      }
      {
        name = "process-flow-diagram";
        source = areaAgents.lib.skills.process-flow-diagram;
      }
      {
        name = "architecture-diagram";
        source = areaAgents.lib.skills.architecture-diagram;
      }
    ];
  };
}
