# Project Structure

## Organization Philosophy

Organize reusable code by domain and assemble it at the root. Areas export
interfaces that host profiles consume; profiles decide which features to enable
and supply values specific to a machine or deployment.

## Directory Patterns

### Root Integration

`flake.nix` declares inputs and delegates output assembly to `flake/`.
`configurations/<role>/` owns concrete host and guest profiles;
`home-manager/common/` composes shared user settings. Root overlays assemble
the host-facing package set from area exports and existing overrides.

### Area Implementation

`flakes/<area>/` owns a related set of modules, packages, overlays, and fixtures.
For example, [Home Base](../../flakes/home-base/flake.nix) exports shell and Git
modules with standalone checks. Keep domain-specific packages in the owning
area and shared package policy in `flakes/packages/`. An area has its own
`flake.nix`, `flake.lock`, and `area.json`, and root registers it as `area-<id>`.

### Validation Ownership

Keep isolated fixtures and check definitions in their area. Use root
`checks/integration/` and `tests/` for contracts involving actual hosts or more
than one area. Keep repository-wide formatting and hook definitions in
`checks/repo.nix`.

## Naming Conventions

- Use kebab-case for area names, feature files, and check selectors. Use
  `default.nix` as the entry point for a multi-file module or profile.
- Name Nix constructors `mk…` and preserve existing option namespaces and
  public selector names when moving an implementation.

## Import Organization

Use relative imports for local files and explicit flake exports across areas.
For example, the shared Home Manager profile combines a local configuration
with a module exported by Home Base:

```nix
imports = [
  ./ghostty.nix
  inputs.area-home-base.homeManagerModules.git
];
```

Declare sibling dependencies in the consuming area's inputs, such as
`path:../packages`, and use root `follows` to bind them to the composed area.
Select a standalone area with `path:.?dir=flakes/<area>` from the repo root so
Nix captures the enclosing tree and can resolve sibling paths. See the
[flake layout guide](../../docs/flake-layout.md#area-commands).

## Code Organization Principles

- Put reusable options and defaults in the owning module. Set enablement and
  deployment values in the consuming profile.
- Expose modules, packages, and library helpers through named flake outputs.
  Re-export composed outputs under existing root selectors for compatibility.
- Test a feature against a neutral fixture in its area and exercise real host
  wiring at root when the integration is part of the contract.
