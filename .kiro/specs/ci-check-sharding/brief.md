# Brief: ci-check-sharding

## Problem

> Use a worktree to create the spec. Create a spec for modifying the CI so that it dynamically calculates the set of all checks to run and then boots a single darwin runner to run each of these checks sequentially. A significant amount of time is spent restoring and saving caches plus the number of parallel darwin runners is significantly constrained. For linux runners, the same calculation should be done but the work should be sharded into 5 runners. Use the same pattern for both platform, just a different number of shards.

## Current State

[`ci.yml`](../../../.github/workflows/ci.yml) routes Nix work into root, area/system, Lima, and Fly jobs. Root and area jobs use checked-in selector inventories and repeat Nix setup and cache transfers across workers.

## Desired Outcome

Compute the complete eligible Nix check plan before starting native check workers. For non-empty work, run one serial Darwin shard and up to five Linux shards, with serial execution and one cache lifecycle per worker.

## Approach

Extend the existing planner to discover flake selectors and emit one shared worker matrix. Include Lima and Fly as typed work in the same shard budgets, as confirmed in discovery. Keeping them as separate jobs would exceed the budgets on runs that select them.

## Scope

- **In:** Eligible root and standalone area derivations, Lima validation, Fly and Home Base companion operations, the push-only Darwin evaluation, Nix caches, and their contribution to `Required result`.
- **Out:** Changes to PR/full/off routing policy, intentional exclusions or supported systems, test contents, and independent gates such as CodeQL, `prek`, and PR hygiene.

## Boundary Candidates

- Planning owns scope, live discovery, and partitioning; native workers own execution and reuse of their local Nix store; the result gate owns the workflow verdict.

## Out of Boundary

- New runner infrastructure, ruleset changes, new cache providers, cross-run serialization, Nixtest migration, and Fly deployments.

## Upstream / Downstream

- **Upstream:** Flake output sets, area manifests, lockfiles, CI dispatch and routing policy, existing hosted runner labels.
- **Downstream:** Required CI status, contributor validation instructions, and check additions from area or root owners.

## Existing Spec Touchpoints

- **Extends:** None.
- **Adjacent:** [`flake-repository-layout`](../flake-repository-layout/requirements.md) defines root/area ownership. [`nixtest-ci-cutover`](../nixtest-ci-cutover/requirements.md) owns test migration and parity; this spec preserves its scheduling seam, not its assertions.

## Constraints

Use existing ARM64 runners and locked inputs. Preserve the execution conditions of each existing lane. Prove the consolidated workload fits the hosted time and disk budgets before replacing the existing jobs.
