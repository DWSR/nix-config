# Technical Design

## Overview

One Linux planning job supplies a validated matrix to one native worker job. A work manifest binds each shard to the tested revision and determines its serial execution order.

## Boundary Commitments

- **Owns:** The [eligible-work contract](requirements.md#requirement-1-discover-eligible-work), native shard manifest, cache lifecycle, and integration with the existing required gate. The planner selects; the worker executes without reselecting; the gate checks completion without running Nix.
- **Out of Boundary:** The [brief's exclusions](brief.md#out-of-boundary) apply. Check owners still define behaviors and outputs. This change may move runner-side commands, not alter what they test.
- **Allowed Dependencies:** Existing area manifests, reviewed DAG and routing policy, locks and flake outputs, GitHub-hosted runners, Python standard library, Bash, and currently referenced actions. No new scheduling service or dependency.
- **Revalidation Triggers:** Re-run parity and hosted proofs after changes to the manifest, runner labels, omission or companion policy, daemon order, partitioning, or cache namespace.

## Architecture

`scope-matrix` retains the Linux control-plane role and gains names-only discovery. The existing root, area, Lima, and Fly worker jobs converge on `nix-checks`. The `result` job retains the required context and its independent dependencies.

```mermaid
flowchart LR
    D[dispatch] --> P[scope-matrix]
    D --> G[Independent gates]
    P --> W[nix-checks matrix]
    P --> R[Required result]
    W --> R
    D --> R
    G --> R
```

The planner and executor share a typed Python contract; neither imports the other. The workflow uses `actions/checkout@v7.0.1`, `cachix/install-nix-action@v31.11.5`, `nix-community/cache-nix-action@v7.0.2`, and `actions/cache@v6.1.0` without version changes.

## File Structure Plan

| Path | Responsibility |
|---|---|
| `scripts/flake-scope.py`, `flake/outputs.nix` | Keep offline registration, manifest, pin, DAG, dependency, and policy structure validation. Remove the copied `AREA_CHECKS` inventory from `flake-layout-scope`; keep the check and its structural assertions. |
| `scripts/ci-plan.py`, `.github/ci-root-checks.json` | Retain dispatch and root routing policy; discover names, apply root and area policy, and emit the partition. Keep the area execution policy in `.github/ci-area-policy.json`. |
| `scripts/ci_shards.py` (new) | Shared typed manifest and input validation. |
| `scripts/ci-run-shard.py`, `scripts/ci-fly-runtime.sh` (new) | Serial execution, daemon phases, check outcomes, and the extracted Fly shell recipe. |
| `.github/workflows/ci.yml` | Plan/worker wiring, one cache lifecycle per native job, independent gates, and the required verdict. Refresh `.github/workflows/actions.lock` only if its generated references change. |
| `tests/ci-workflow/ci.test.py`, `tests/ci-workflow/shards.test.py` (new) | Routing, parity, partition, executor, and result contract regressions. |
| `tests/flake-layout/flake_scope.test.py`, `tests/flake-layout/baseline.test.py`, `tests/flake-layout/baseline.json` | Structural fixtures and revised CI topology assertions. Preserve non-CI baselines. |
| `docs/flake-layout.md`, `.kiro/steering/tech.md` | Contributor instructions and scheduling convention. |

## Components and Interfaces

### Discovery and selection

- Preserve dispatch and path classification, including stack, `.kiro/`-only, and full fallback rules. Add the new planner/executor paths to the existing full-trigger policy. Before discovery, validate registration, manifests, locks/pins, reviewed DAG, Dependabot coverage, and policy shape offline across the whole repository.
- In `scope-matrix` on `ubuntu-latest`, use one Nix install, no store archive restore, and a 30-minute job bound. Discover the two native `checks.<system>` name sets at the root and all standalone area catalogs before filtering. Use `nix eval --json` with `builtins.attrNames` (per system for area sets), IFD disabled, and lock updates and writes forbidden. Use `.` for composed root checks and `path:.?dir=flakes/<area>` for standalone checks. Keep plans outside the flake source tree.
- Compare each area catalog to its manifest and policy: reject missing or empty declared sets, undeclared non-empty sets, and stale check rules. A published empty set on an undeclared system, such as Fly on Darwin, is not a build target. List names for legacy evaluation-only or omitted sets only for validation; never schedule their checks. Keep the offline `flake-layout-scope` check independent of Nix subprocess discovery.
- Apply existing root system assignments, `linuxIgnored`, exclusions, and dedicated operations before default eligibility. Known names published on a different system, such as the Linux root `hammerspoon-keybindings` alias, do not gain a new route. Full plans take all eligible names. Scoped plans retain explicit root triggers and add unruled root checks only on systems that already have an ordinary root build selected. Selected area outputs default to included except for static or conditional omissions; a conditional check returns on matching paths or full plans. Root aliases are not deduplicated against standalone names.
- Discovery errors, empty native root sets, and stale rules for expected outputs fail with flake/system/check context. An empty scoped plan is valid only after explicit selection or omission rules account for it. Full plans include Lima and Fly and cannot be empty. If Linux cannot discover the required names without IFD, stop cutover; do not fall back to copied names or a discovery Mac.

### Work items and matrix

Each work item belongs to one system. Its identity is `(source, system, selector)` for a build and `(kind, system)` for a companion. The planner receives the tested SHA, event name, and ref from the workflow; it includes `darwin-eval` only for `push` to `refs/heads/main` with active Nix work. The worker does not reselect by event. Only typed data crosses the job boundary.

| `kind` | Payload | Execution order and constraints |
|---|---|---|
| `lima` | None | Darwin only, first under installed Nix daemon configuration. Builds root `lima-vm-config-validate` exactly once as a non-root Nix build. |
| `fly-runtime` | None | Linux only, under installed daemon configuration. Keep the deploy-package build, root generator and all `deploy-*` program evaluations, and pinned Node/Python loopback recipe; no live Fly credentials or deployment. |
| `home-base` | Non-empty list of selected standalone check names | One Linux bundle: stage, preflight, isolated cold-store proof, selected builds, and evaluator app. It owns those build identities; no standalone duplicate items. |
| `build` | Source (`root` or a registered area ID) and selector name | One locked `nix build --no-link` per selector in its original flake context. |
| `darwin-eval` | None | Main push only, last on Darwin. Materialize `.drvPath` for every published Darwin check, including build omissions, then run the existing `nix flake check --no-build` gate. Report evaluation separately from builds. |

Order per system as in the table, with ascending canonical identity within each kind. Use round-robin placement into `min(item_count, cap)` non-empty shards, where `cap` is 1 for Darwin and 5 for Linux. Keep that relative order inside each shard. Validate that the partition is disjoint and complete, including the Home Base members, before publishing outputs.

| `scope-matrix` output | Contract |
|---|---|
| `matrix` | JSON object with one `include` list. Each row has allowlisted `system` and `runner`, zero-based integer `shard`, and a JSON `manifest` string. The manifest contains schema `version: 1`, checkout `revision`, matching `system` and `shard`, and non-empty ordered `items`. Labels are fixed: `aarch64-darwin` → `macos-latest`; `aarch64-linux` → `ubuntu-24.04-arm`. |
| `has-work` | String `true` if the include list is non-empty, otherwise `false`. Gate at job level before `fromJSON` matrix expansion. |
| `plan-meta` | JSON with `version`, `revision`, effective `mode` (`scoped` or `full`), non-empty `reason`, and `counts`, keyed by system with non-negative integer `items` and `shards`. Empty plans carry their omission reason. |

Limit the serialized outputs together to 64 KiB UTF-8 so they fit both job outputs and Linux step environment variables. Reject invalid or oversized outputs before publishing. The summary lists scope, omissions, and all selected IDs by shard. No raw changed paths, shell fragments, cache secrets, or runtime logs travel in the matrix.

### Native execution and caches

- Run `nix-checks` with `fail-fast: false`, no `continue-on-error`, and the same 360-minute ceiling on both platforms. Check out the same SHA as the planner. Verify manifest version, revision, native `builtins.currentSystem`, item shapes, and unique IDs. Area and selector names use repository kebab-case (`[a-z0-9][a-z0-9-]*`); reject invalid names instead of dropping them. Pass manifest fields via environment, not shell interpolation. Construct installables via command argument lists.
- Use one installer and one cache step per type. Execute the Lima or Fly item before the daemon override when present. Before the first remaining item, clear `build-users-group` and restart once using `launchctl` or `systemctl` on that worker. Keep Home Base's separate proof store and each companion's scratch paths and environment local to its operation.
- Record start, duration and disposition for each item and per-check outcomes for Home Base builds. Dependencies within a companion stop on failure and are reported as not run. Ordinary check failures do not stop later independent items. Return nonzero for any failed or unaccounted item, invalid manifest, wrong system, or setup failure. Successful process exit means every expected operation in the manifest passed.
- For each cache type, key by `ci-shard-v1-<type>-<system>-s<shard>-<lock-digest>-<revision>`; the digest covers root and area locks. Restore at most one entry from the same version, type, system, and slot, favoring the same lock digest for evaluation data. Use no legacy or cross-slot fallback. Keep Nix store save main-push-only and evaluation cache write scopes unchanged. Disable worker-side purge; rely on GitHub eviction. No `actions: write` grant is needed for purge, and checkout credentials are not persisted in planner or worker workspaces.

### Required verdict

| Valid dispatch state | Required planning result | Required worker result |
|---|---|---|
| `off` with an explicit reason | Skipped | Skipped |
| Active, validated empty scoped plan | Successful with consistent outputs | Skipped |
| Active, non-empty plan | Successful with consistent outputs | Success |

`result` continues to use `always()` with explicit `needs`. Pass the bounded plan outputs separately from dispatch flags and job statuses; do not serialize the whole `needs` context or include the changed-path payload. Validate plan schema, revision, row/count consistency, and `has-work`. Reject missing outputs, failed or cancelled required jobs, unexpected skips, and a full dispatch presented as a scoped plan. Keep the verdict checkout-free. Use the matrix aggregate only with unconditional row execution and the executor's all-items success rule; do not combine matrix job outputs with identical names. Preserve the independent gate rules and the `Required result` name.

## Requirements Traceability

| Criteria | Contract | Verification |
|---|---|---|
| 1.1, 1.2, 1.3, 1.4, 1.5 | Discovery and selection | Scoped/full/off parity; new live names; structural and discovery failure controls. |
| 2.1, 2.2, 2.3, 2.4 | Work items and matrix | Cardinalities, deterministic assignment, uniqueness, and native-only mapping. |
| 2.5, 2.6 | Native execution | Ordered locked invocations and mixed-result controls. |
| 3.1, 3.2, 3.3, 3.4, 3.5 | Work items and daemon phases | Native companion proofs and omission regression fixtures. |
| 4.1, 4.2, 4.3, 4.4 | Native execution and caches; cutover | Setup and key assertions, warm/cold hosted runs. |
| 5.1, 5.2, 5.3, 5.4 | Summaries and required verdict | Gate truth table, failure/skip controls, unchanged check context. |

## Testing Strategy

- Compare `(flake, system, check)` sets and companion selections against the legacy planner at the same workload revision. Exercise full, affected-area with transitive dependents, Lima-only, Fly-only, Home Base, conditional omissions, unclassified fallback, and off plans. Keep legacy snapshots in tests, not runtime code.
- Port the existing layout positive and negative assertions to the offline and live validation stages. Test unruled root and area names, the root cross-system alias, corrupt locks/manifests in unselected areas, stale rules, missing and undeclared area sets, and valid empty scoped plans. Keep pre-plan workflow tests and the existing Actions lock coverage check.
- Stub commands to verify serial order, one daemon transition at most, revision/platform mismatch rejection, and nonzero exit when any required operation fails. Exercise matrix cardinalities, the output byte limit, lost outputs, valid skips, and mixed shard results.

## Cutover and Rollback

Prove Linux-to-native names parity with IFD disabled before replacing production routing. Run the candidate graph on the existing hosted labels in an operator-approved staging context; use an isolated default-branch push to exercise the main-only evaluation and cache saves without changing production triggers. Require cold archive misses, warm same-lock restores on equivalent full plans, and a PR control with no store save. Record run links, job counts, setup/restore/save duration and hit/miss per worker, workflow creation-to-verdict time, and peak Nix store and scratch usage in the cutover task evidence. Verify the daemon sequence and that planning and all workers fit their job and disk limits, including cache post steps.

Include hosted negative controls for a failed or cancelled worker while a sibling passes. Do not merge the replacement or remove old behavior until the parity, companion, status, and capacity proofs hold. Roll back by reverting the planner/worker/gate contract change together; `Required result` remains valid without a ruleset edit. Do not compensate for capacity failures by silently omitting checks or starting extra native workers.
