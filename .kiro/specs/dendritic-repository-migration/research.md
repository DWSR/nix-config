# Research: dendritic-repository-migration

## Findings from upstream documentation

- [Dendritic README](https://github.com/mightyiam/dendritic#the-pattern): non-entry-point configuration files are top-level modules, named by feature, able to contribute to several lower-level configurations. The README explicitly allows package-constructor exceptions and recommends declared `deferredModule` options for mergeable lower-level values; importing a module should generally select its feature rather than require a new `enable` switch.
- [Flake-parts existing-flake guide](https://flake.parts/getting-started.html#existing-flake): `mkFlake { inherit inputs; }` accepts existing outputs under `flake`; `systems` must be set explicitly. Root presently has no direct flake-parts input, although transitive versions are present in `flake.lock`.
- [Flake-parts core options](https://flake.parts/options/flake-parts.html): `perSystem.checks`, `apps`, `packages`, `formatter`, and `devShells` transpose to published outputs; `flake.nixosConfigurations` is a lazy attribute set. Overlay definitions are not order-mergeable. Raw `flake` output values are not a substitute for an owner-aware collision check.
- [Flake-parts module arguments](https://flake.parts/module-arguments.html): top-level `config` and per-system `config` are distinct; default `pkgs` do not include this repository's overlay and unfree policy. NixOS and Home Manager `specialArgs` are independent of both.

## Brownfield gap map

| Requirements | Existing asset | Gap / constraint |
| --- | --- | --- |
| 1, 5 | `flake/outputs.nix`, `configurations/`, `home-manager/common/default.nix` | No root top-level feature module evaluation; host/profile selection and reusable feature contributions are interleaved. |
| 2 | `tests/flake-layout/baseline.json`, `flake/compat.nix` | Selector inventory and origin-aware check merger exist; equivalence of live host projections and non-check output collision needs migration tests. |
| 3 | `flakes/<area>/{flake.nix,flake.lock,area.json}`, `scripts/flake-scope.py` | Area isolation already exists. Root direct flake-parts pin must not disturb area `follows` identity or `path:.?dir=flakes/<area>` addressing. |
| 4 | `checks/integration/`, `.github/ci-root-checks.json`, `scripts/ci-plan.py` | New `modules/**` path needs explicit root full-trigger policy; legacy structure assertions in `tests/flake-layout/compat.test.py` require revision without weakening duplicate/missing-selector proofs. |

## Migration approach comparison

| Option | Value | Cost / risk |
| --- | --- | --- |
| Continue extending hand-written `flake/outputs.nix` | No new dependency; existing compatibility checks unchanged | Does not deliver feature-owned top-level composition. |
| Replace all 16 area flakes and root in one dendritic cutover | Uniform module model | Loses independent evaluation and creates a large, non-reviewable lock/CI migration. |
| Root flake-parts bridge, then feature/host/output slices | Preserves area contracts and enables incremental selector comparison | Requires careful output partition, module scope handling, and a final bridge removal. |

## Risks to resolve in design

- The personal Darwin host's `specialArgs` and nested Home Manager `extraSpecialArgs` include `inputs`, `outputs`, and `username`; the Fabro guest additionally receives area catalogs, host-derived Lima mount tags, image/rsync pins, and prewarmed input sources. Module composition must preserve those bindings lazily.
- The personal profile enables OpenCode, AgentMemory, Hammerspoon, and Lima; Deskflow is deliberately disabled. The two builders have smaller profiles. Automatic root imports must not silently enable dormant features.
- `self.checks` feeds shell/pre-commit wiring and baseline tests. Mixing legacy `flake` values with `perSystem` outputs for the same selector can cause duplicate definitions or recursion. Preserve `flake/compat.nix` name-only origin diagnostics; explicitly sequence the handoff.
- `flake/compat.nix` currently publishes every non-area flake input in the personal host registry and `/etc/nix/path`; a direct `flake-parts` root input would add an alias absent from `tests/flake-layout/baseline.json` unless filtered.
- CI documents unavailable `x86_64-darwin` builders and nested-evaluator/ARM Linux blockers. Record those as blockers rather than passes. `tests/flake-layout/compat.test.py` currently matches literal root-delegation structure.

## Research still needed at implementation time

- Before the first root input/lock update, verify which pinned flake-parts revision can be chosen without changing existing area dependency identities; compare standalone and composed locks.
- Before replacing a selector group, evaluate a small probe of flake-parts merge behavior for that group (notably overlays and checks) using the pinned revision. No migration or probe has been run during specification.
