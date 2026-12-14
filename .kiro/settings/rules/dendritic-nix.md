# Dendritic Nix Composition

## Scope

Apply when implementing or reviewing root flake composition, host wiring, or a feature that contributes to multiple Nix configuration classes. Do not apply this as a mandate to rewrite standalone `flakes/<area>/` internals.

## Rules

- Follow the Dendritic pattern: root non-entry-point Nix files are top-level module-system modules organized around a feature; those features contribute lower-level NixOS, nix-darwin, or Home Manager modules.
- Declare typed `deferredModule` options for mergeable lower-level contributions. Keep feature logic together rather than duplicating it across host profiles.
- Host selectors explicitly choose feature groups. Declaration alone does not enable a feature; invalid selected feature/host pairs should fail clearly.
- Use the root module import boundary defined by the active design (the migration design proposes `modules/default.nix`; until implemented, follow the actual root entry point). Do not auto-import package constructors, fixtures, entry points, `configurations/**`, or area internals.
- Keep the single root output publisher responsible for public flake selectors. Preserve selectors, host behavior, pins, overlay order, lazy evaluation, and origin/collision checks through each migration slice.
- Keep area flakes independently evaluable and root-free. Add root validation/CI coverage for composition changes while preserving area-scoped checks.
- Preserve host constructor arguments, including `specialArgs` and nested Home Manager `extraSpecialArgs`. Do not deploy or activate hosts as part of code implementation.
- Treat Dendritic as a pattern, not dogma: document a narrow exception where a non-module file, existing contract, or bounded migration slice requires it.

Use the `dendritic-nix` skill in `flakes/agents/skills/dendritic-nix/SKILL.md` for implementation guidance when the skill is available. Read `.kiro/steering/structure.md` and the applicable Dendritic migration spec before editing.
