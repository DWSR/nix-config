{
  description = "Agent skills, instructions, and prompts in AGENTS.md-compatible formats";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/24fa04fa841017cb27eb4c30b116ab36c6bc399d";

  outputs =
    { nixpkgs, ... }:
    let
      inherit (nixpkgs) lib;

      # Checks run on Linux only. The `lib` exports are system-independent
      # paths and strings, so a Darwin host reads them without a Darwin row.
      systems = [ "aarch64-linux" ];
      pkgsFor = system: import nixpkgs { inherit system; };

      # Upstream skill trees. Fetched through `builtins.fetchTree` with a NAR
      # hash so the exports stay pure and usable without a package set.
      fetchSkill =
        {
          owner,
          repo,
          rev,
          narHash,
        }:
        builtins.fetchTree {
          type = "github";
          inherit
            owner
            repo
            rev
            narHash
            ;
        };

      # AGENTS.md-compatible instruction documents (plain markdown).
      instructions = {
        global = ./AGENTS.md;
        agentmemory = ./instructions/agentmemory.md;
        sdd = ./instructions/sdd.md;
        guest = ./instructions/guest.md;
        pi = ./instructions/pi.md;
      };

      # AGENTS.md-compatible subagent prompts (markdown with optional YAML
      # frontmatter).
      agents = {
        nix-pkg = ./agents/nix-pkg.md;
        nvim-tailor = ./agents/nvim-tailor.md;
        security-auditor = ./agents/security-auditor.md;
        kiro-spec-orchestrator = ./agents/kiro-spec-orchestrator.md;
      };

      # Installable skill trees (a directory with SKILL.md).
      skills = {
        github-native-stacks = ./skills/github-native-stacks;
        fabro-workflow = ./skills/fabro-workflow;
        process-flow-diagram = "${
          fetchSkill {
            owner = "Cocoon-AI";
            repo = "process-flow-diagram-generator";
            rev = "6e0c72a3b4b46f87ac01ed1291f646bf77beafb0";
            narHash = "sha256-uKMCItuqK7JXeGeXvG3RiUg7xWLzlO93K3XMbVEn8ZI=";
          }
        }/process-flow-diagram";
        architecture-diagram = "${
          fetchSkill {
            owner = "Cocoon-AI";
            repo = "architecture-diagram-generator";
            rev = "4b9087d55268c79a935105439dbcd37b630fc3f3";
            narHash = "sha256-r1ABUPDqT1SEe9QSEsA/GcN2J5PQmhuxlXMl4EBi9Ro=";
          }
        }/architecture-diagram";
      };

      # Caveman-lite output style (MIT, adapted from JuliusBrussee/caveman).
      style = ./output-styles/caveman-lite.md;

      # Vendored caveman-lite compressions of upstream model system prompts.
      # These are package-patch inputs for one harness, not installable
      # instruction documents; see model-prompts/README.md.
      modelPrompts = {
        anthropic = ./model-prompts/anthropic.txt;
        beast = ./model-prompts/beast.txt;
        codex = ./model-prompts/codex.txt;
        default = ./model-prompts/default.txt;
        gemini = ./model-prompts/gemini.txt;
        gpt = ./model-prompts/gpt.txt;
        kimi = ./model-prompts/kimi.txt;
        trinity = ./model-prompts/trinity.txt;
      };

      applyStyle = base: builtins.readFile base + "\n\n" + builtins.readFile style;
    in
    {
      lib = {
        inherit
          instructions
          agents
          skills
          modelPrompts
          ;

        # Caveman-compatible export: the style plus every neutral agent
        # prompt with the style appended.
        caveman = {
          inherit style;
          apply = applyStyle;
          agents = lib.mapAttrs (_: applyStyle) agents;
        };
      };

      checks = lib.genAttrs systems (
        system:
        import ./checks/default.nix {
          pkgs = pkgsFor system;
          inherit
            instructions
            agents
            skills
            modelPrompts
            style
            ;
        }
      );
    };
}
