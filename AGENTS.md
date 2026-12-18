# Repository guidance

- When changing root Nix flake composition or host feature wiring, follow the Dendritic pattern and repository boundaries in `.kiro/steering/structure.md`. Consult `flakes/agents/skills/dendritic-nix/SKILL.md` when available and the active `.kiro/specs/dendritic-repository-migration/` spec before editing.
- Keep feature contributions in root top-level modules, use typed deferred modules for mergeable lower-level configuration, and let explicit host selectors choose features. Do not use this as a reason to rewrite standalone `flakes/<area>/` implementations or widen the root import boundary.
- Prefer Rust or Nix for executables, wrappers, tests, and automation instead of shell scripts or Python scripts. Typing, strict formatting, testability, and SDK access give stronger guard rails than stringing CLIs together — call APIs directly (e.g., GitHub API rather than shelling out to `gh`).
- Exceptions to the language preference must be explicit and are authorized only when the change is directly related to an area that uses another language for an external reason (e.g., tests for LiteLLM changes may stay in Python because LiteLLM is Python), or when the wrapper is trivial in complexity.
- Do not embed shell scripts longer than 10 lines in Nix literals; move them into a Rust executable or a dedicated script file.
