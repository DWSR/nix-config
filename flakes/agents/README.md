# Agents area

One home for the agent-facing prose this repository installs: instructions,
subagent prompts, output styles, and skills. Everything is plain
`AGENTS.md`-style markdown or an Agent-Skills `SKILL.md` tree, so a consumer
adapts it to its own harness instead of the repository owning harness formats.

## Layout

| Path | Kind | Consumers |
| --- | --- | --- |
| `AGENTS.md` | Global rules (AGENTS.md chunk) | OpenCode `programs.opencode.context` |
| `instructions/agentmemory.md` | AgentMemory rules chunk | OpenCode `context` |
| `instructions/sdd.md` | cc-sdd/Kiro SDD chunk | OpenCode `context` |
| `instructions/guest.md` | Fabro guest server host rules | OpenCode web console (`fabro.opencode.agentsMd`) |
| `instructions/pi.md` | Pi managed instructions | Pi `programs.pi.coding-agent.rules` |
| `agents/*.md` | Subagent prompts | OpenCode `programs.opencode.agents`, Pi agent render |
| `skills/<name>/SKILL.md` | Installable skill trees | OpenCode `opencode/skills/<name>` |
| `output-styles/caveman-lite.md` | Output style snippet | Appended to subagent prompts |
| `model-prompts/*.txt` | Vendored upstream model system prompts | OpenCode package patch only |

## Outputs

`lib.instructions`, `lib.agents`, `lib.skills`, and `lib.modelPrompts` are
paths to the neutral files above. `lib.caveman` is the caveman-compatible set:
`style` plus `apply`/`agents`, which return each prompt with the style appended
so consumers do not concatenate it themselves.

Checks run on `aarch64-linux` only; the `lib` exports are system-independent.
