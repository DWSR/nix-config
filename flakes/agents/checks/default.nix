{
  pkgs,
  instructions,
  agents,
  skills,
  modelPrompts,
  style,
}:
let
  inherit (pkgs) lib;

  # "name path" lines consumed by the shell loops below. Coerce the paths
  # with interpolation, not `toString`: `toString` drops string context, so
  # the derivation would lose the store dependencies and a sandboxed Linux
  # builder would see the files as empty.
  rows = attrs: lib.concatMapStrings (name: "${name} ${attrs.${name}}\n") (lib.attrNames attrs);

  vendoredSkills = [
    skills.github-native-stacks
    skills.fabro-workflow
  ];
in
{
  agents-assets =
    pkgs.runCommand "agents-assets"
      {
        instructionRows = rows (instructions // agents);
        modelPromptRows = rows modelPrompts;
        skillPaths = lib.concatMapStrings (path: "${path}\n") vendoredSkills;
      }
      ''
        fail() {
          echo "agents-assets: $*" >&2
          exit 1
        }

        # Every instruction and agent prompt is a non-empty AGENTS.md document:
        # markdown with a leading heading or YAML frontmatter.
        while read -r name path; do
          [ -n "$name" ] || continue
          [ -s "$path" ] || fail "instruction/agent document '$name' is empty ($path)"
          grep -qE '^(#|---)' "$path" ||
            fail "instruction/agent document '$name' does not start with a markdown heading or frontmatter ($path)"
        done <<EOF
        $instructionRows
        EOF

        # Anthropic- and Agent-Skills-style frontmatter is what a harness reads
        # to discover a skill, so both keys are mandatory.
        while read -r skill; do
          [ -n "$skill" ] || continue
          [ -f "$skill/SKILL.md" ] || fail "skill $skill has no SKILL.md"
          grep -q '^name:' "$skill/SKILL.md" || fail "skill $skill has no name: frontmatter"
          grep -q '^description:' "$skill/SKILL.md" ||
            fail "skill $skill has no description: frontmatter"
        done <<EOF
        $skillPaths
        EOF

        while read -r name path; do
          [ -n "$name" ] || continue
          [ -s "$path" ] || fail "model prompt '$name' is empty ($path)"
        done <<EOF
        $modelPromptRows
        EOF

        [ -s "${style}" ] || fail "caveman-lite output style is empty"

        printf 'agents-assets: %d instructions/agents, %d skills, %d model prompts verified\n' \
          "$(printf '%s\n' "$instructionRows" | grep -c .)" \
          "$(printf '%s\n' "$skillPaths" | grep -c .)" \
          "$(printf '%s\n' "$modelPromptRows" | grep -c .)" >"$out"
      '';
}
