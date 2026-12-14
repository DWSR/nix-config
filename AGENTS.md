# Repository guidance

- When changing root Nix flake composition or host feature wiring, follow the Dendritic pattern and repository boundaries in `.kiro/steering/structure.md`. Consult `flakes/agents/skills/dendritic-nix/SKILL.md` when available and the active `.kiro/specs/dendritic-repository-migration/` spec before editing.
- Keep feature contributions in root top-level modules, use typed deferred modules for mergeable lower-level configuration, and let explicit host selectors choose features. Do not use this as a reason to rewrite standalone `flakes/<area>/` implementations or widen the root import boundary.
