---
name: dendritic-nix
description: >-
  Apply the Dendritic Nix pattern when adding or changing this repository's root
  Nix configuration: feature-owned top-level modules contribute deferred NixOS,
  Darwin, or Home Manager modules, while explicit host selections compose them.
  Use for root flake composition and feature wiring; standalone area-flake
  internals remain independently owned.
---

# Dendritic Nix

Use the [Dendritic pattern](https://github.com/mightyiam/dendritic): non-entry-point Nix files are top-level Nixpkgs module-system modules, organized by the feature they contribute. A feature module can provide lower-level modules to multiple configuration classes. Host configurations select features; merely declaring a feature must not enable it.

## Before changing code

1. Read `.kiro/steering/structure.md` and the relevant migration spec, if one exists. Check the current root entry point and import boundary rather than assuming the migration is complete.
2. Keep root feature wiring separate from standalone `flakes/<area>/` implementations. Areas remain independently evaluable and must not import root host configuration.
3. Make the smallest feature-local change consistent with the current migration slice. Do not migrate unrelated selectors, hosts, or area internals as cleanup.

## Module shape

- Root feature modules belong under the feature directory established by the active design (the migration spec proposes `modules/features/`). They contribute implementation to declared top-level options; they do not directly assign published `flake.*` outputs.
- Use typed `lib.types.deferredModule` options for lower-level module fragments so contributions from distinct feature files merge before host evaluation. Keep option declarations and the feature's contributions named by purpose.
- A lower-level module may be contributed to more than one class (for example, NixOS and Home Manager) from one feature module. Do not copy feature configuration into each host profile.
- Host declarations own an explicit list of selected features and the lower-level constructor arguments. A feature is active only when selected for that host/class. Unsupported feature/host selections should fail with a useful name in the error.
- Import only the declared root module set. The migration design proposes `modules/default.nix` as the explicit import boundary; until that lands, follow the actual root entry point. Do not recursively import all Nix files or include package constructors, fixtures, entry points, `configurations/**`, or standalone area internals.
- Keep package constructors as ordinary Nix expressions (for example, `*.pkg.nix`) and outside the top-level module import set.
- Prefer a small number of meaningful lower-level module names, merging related contributions under a shared name instead of making every fragment a separate import-list entry. Do not add an `enable` option when importing the feature should be sufficient.

Example of a typed, mergeable contribution (adapt names to the established schema):

```nix
{ lib, ... }:
{
  options.repo.features.audio.nixos = lib.mkOption {
    type = lib.types.deferredModule;
    default = { };
  };

  config.repo.features.audio.nixos = {
    sound.enable = true;
  };
}
```

The host selector collects selected deferred modules and passes them to the existing `lib.nixosSystem`, `nix-darwin`, or Home Manager constructor. Preserve host-specific and nested Home Manager `specialArgs`/`extraSpecialArgs`; do not assume top-level module arguments are automatically available in lower-level evaluations.

## Output ownership and checks

- Keep public flake output publication in the single root publisher. Avoid duplicate selector claims and preserve existing selector names, systems, pin identity, ordering-sensitive overlays, package provenance, and lazy evaluation.
- Migrate each selector from a legacy provider atomically with its new owner. Retain the repository's origin/collision checks and selector baseline; do not weaken tests to accommodate a migration.
- Update the appropriate root checks and CI path policy for root module changes. Preserve area-scoped evaluation for area-only changes.
- Evaluate affected hosts and selector contracts on the pinned inputs. Record unsupported runner or nested-evaluator limitations as blockers, not passes. Never activate or deploy a host unless explicitly requested.

For pattern rationale and documented exceptions, see the upstream [pattern](https://github.com/mightyiam/dendritic#the-pattern) and [anti-patterns](https://github.com/mightyiam/dendritic#anti-patterns). This is a useful architecture, not a mandate: use a justified exception when the file is not a feature module, the existing subsystem has a stronger contract, or a migration slice requires preserving the established boundary.
