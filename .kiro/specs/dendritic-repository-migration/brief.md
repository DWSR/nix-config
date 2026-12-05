# Brief: dendritic-repository-migration

## Problem

> Create a spec to migrate the repository to a https://github.com/mightyiam/dendritic style pattern. Do not ask questions, make best guesses and create the spec. Assume everything up to the task list is approved.

The maintainer needs feature-centric composition across Darwin, NixOS, and Home Manager without duplicating host wiring in a large root outputs file. The existing area-flake split makes tests independently addressable but root composition remains centralized.

## Current State

`flake.nix` delegates to a hand-written `flake/outputs.nix`; `configurations/`, `home-manager/`, `flake/`, and root checks wire named outputs from 16 independent `flakes/<area>/` roots. Area flakes and root selector/CI contracts were established by `flake-repository-layout`.

## Desired Outcome

Root configuration is assembled from feature-named top-level modules, each contributing to applicable outputs and lower-level host modules. Area flakes remain independently addressable, while root selectors, host behavior, integration coverage, pin identities, and deployment commands remain stable.

## Approach

Use a root flake-parts evaluation with an explicitly imported `modules/` tree. Adopt dendritic feature ownership and declared, mergeable deferred lower-level module options where a feature spans configuration classes. Move root composition in bounded slices; keep a temporary compatibility bridge until its final outputs move. Keep independent area flakes as deliberate satellite-flake boundaries rather than nesting their source files in the root module auto-import set. Package constructors, test fixtures, scripts, entry points, and area-local Nix modules remain explicitly documented exceptions. This is a new composition migration, not an undo of the earlier flake-repository-layout split.

## Scope

- **In**: Root flake-parts bootstrap and direct pin; feature-owned root output and host composition; explicit selection of lower-level NixOS/nix-darwin/Home Manager modules; compatibility of area flakes, root selectors, checks, CI, lockfiles, and operator guidance.
- **Out**: Rewriting each area's internal flake, replacing standalone area checks with root evaluation, changing service behavior or secrets, unrequested dependency upgrades, activation or deployment, and turning every Nix file in the repository into a top-level module.

## Boundary Candidates

- Root top-level feature modules own cross-class composition; area flakes own reusable implementations and standalone fixtures.
- Root host/profile selection owns which named feature groups are included; feature modules own their cross-host contributions.
- Root integration checks own real-host assertions; area checks own host-free verification.

## Out of Boundary

Existing area flakes and feature specs retain their independent public outputs and operational contracts. No live host switching, credential provisioning, or upstream area-flake architecture rewrite.

## Upstream / Downstream

- **Upstream**: `flake-repository-layout` selector baseline, area inputs/locks, existing host profiles and pin policy, and the dendritic pattern's top-level/lower-level module distinction.
- **Downstream**: Root flake consumers, CI scope planner, host operators, and future feature owners.

## Existing Spec Touchpoints

- **Extends**: None; the earlier layout spec's area boundaries remain in force.
- **Adjacent**: `flake-repository-layout` governs area ownership, checks, pins, and published selectors. Current service specs govern behavior, not composition style.

## Constraints

The migration is structural: retain all supported root selectors, systems, production package provenance, and secrets bindings. Keep `path:.?dir=flakes/<area>` valid for area-local checks, and retain the root collision diagnostics or an equivalent owner-aware failure. Resolve imports statically from the root `modules/` tree; do not infer imports from `self` or sweep all repository Nix files. Stage changes so each slice can compare against `tests/flake-layout/baseline.json`. Choice of a root-only dendritic layer and area-flake exceptions is an explicit best-guess assumption for the requested no-questions workflow.
