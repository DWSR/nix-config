# Requirements Document

## Introduction

This specification defines the required behavior for [CI check sharding](brief.md).

## Boundary Context

The runner counts cover Nix check execution, not the jobs that plan, report, or run independent gates. Standalone area checks and root checks use different lock contexts even when they share a name.

## Requirements

### Requirement 1: Discover eligible work

**Objective:** As a contributor, I want CI to select the required checks from the tested revision, so that check additions do not require a second inventory.

#### Acceptance Criteria

1. When CI selects Nix work, the planner shall preserve current dispatch, changed-path and dependent-area selection, full fallback, and intentional exclusion rules.
2. When a revision requires Nix checks, the planner shall discover eligible root and standalone check outputs and companion work from that revision before scheduling any check worker.
3. When a check is added, the planner shall include it without an inventory edit on eligible full plans and on scoped plans selecting its area and system or, for an unruled root check, ordinary root work on its system.
4. If discovery fails, required lock or layout validation fails, or a selected routing rule refers to a missing check, the planner shall fail instead of publishing a successful partial or empty plan.
5. When policy selects no work, CI shall identify why no checks were scheduled.

### Requirement 2: Run bounded native shards

**Objective:** As a maintainer, I want CI to use fewer native runners, so that checks share setup and spend less time waiting for a Darwin runner.

#### Acceptance Criteria

1. When the plan contains Darwin work, CI shall assign all of it to one `aarch64-darwin` worker.
2. When the plan contains Linux work, CI shall assign it to five `aarch64-linux` workers, or one per independently schedulable work item if fewer than five exist.
3. When a platform has no work, CI shall start no check worker for it.
4. When CI partitions the work, the same mechanism shall assign each planned work item to exactly one compatible shard in a reproducible order.
5. While executing a shard, the worker shall run one planned item at a time using the tested revision and its locked inputs.
6. If a check fails, CI shall retain its failure and continue independent planned work on the same and other shards unless cancelled or prevented by an infrastructure failure.

### Requirement 3: Preserve special validation

**Objective:** As a maintainer, I want the consolidated workers to exercise the same behaviors as the current jobs.

#### Acceptance Criteria

1. When Lima validation is selected, the Darwin worker shall run it under the non-root Nix build identity it requires.
2. When Fly runtime validation is selected, a Linux worker shall run its deploy-program build, generator and deploy-app evaluation, and loopback test suites without deploying to Fly.
3. When Home Base's native proof is selected, a Linux worker shall preserve its connected staging, isolated-store proof, standalone builds, and diagnostic evaluator checks in dependency order.
4. When a main push requires Nix work, the Darwin worker shall retain its IFD preflight and no-build evaluation without counting that evaluation as a build pass.
5. When policy marks a selector or platform unsupported or evaluation-only, CI shall not report it as a passed build.

### Requirement 4: Share setup and caches

**Objective:** As a maintainer, I want checks on a worker to share the local Nix store, so that they avoid repeated restores and uploads.

#### Acceptance Criteria

1. When a shard runs, the worker shall perform one standard Nix installation and at most one restore and save per cache type, independent of its item count.
2. While workers run in parallel, their cache writes shall not compete for the same key or replace another platform or shard's cache.
3. When the workflow runs outside a main-branch push, the workers shall not save or purge Nix store caches.
4. Before cutover, the maintainers shall verify full cold and warm runs within the hosted time and disk limits and record the change in worker count, cache time, and workflow elapsed time against the existing workflow.

### Requirement 5: Report a trustworthy verdict

**Objective:** As a contributor, I want the existing `Required result` to reflect the plan and execution, so that missing checks do not appear green.

#### Acceptance Criteria

1. When planning and execution complete, CI shall report the selected work per shard and the outcome of each attempted check or companion operation.
2. If required planning or execution is missing, skipped unexpectedly, fails, or is cancelled, the required result shall not report success.
3. When CI intentionally skips Nix work, the required result shall accept that skip only if dispatch or validated planning identifies no applicable work.
4. When CI runs independent gates, the required result shall retain their existing contribution and keep the `Required result` check name.
