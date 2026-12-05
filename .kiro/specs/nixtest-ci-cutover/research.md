# Research and gap analysis

## Summary

- **Feature:** `nixtest-ci-cutover`
- **Discovery scope:** Brownfield in-repository CI selection and test-harness cleanup.
- **Key findings:** CI plans area and root selectors from separate inventories; new outputs do not schedule themselves. A common required result rejects planned missing/failed jobs, but branch-protection settings are external.

## Requirement-to-asset map

| Requirement | Existing asset | Gap or constraint |
|---|---|---|
| 1: Parity gate | Test suites, static file census, [owner features](../../../.kiro/steering/roadmap-nixtest-migration.md) | No case-level ledger. It must include direct-only and gated cases and record separate `ported`/`retained` evidence. |
| 2: Routing | [Area matrix](../../../.github/workflows/ci.yml), [root selector catalog](../../../.github/ci-root-checks.json), [planner](../../../scripts/ci-plan.py) | Paths are explicitly mapped; changed test files are not automatically discovered. Root full mode builds all unfiltered checks while scoped mode builds selected names. |
| 3: Failures | [Required result job](../../../.github/workflows/ci.yml) and root/area planned job handling | Companion output must join the owning selection in full and scoped modes; missing or failed companion cannot be filtered or be main-only. |
| 4–5: Runtime cleanup/docs | Existing `package.json`, Node wrappers, [flake layout docs](../../../docs/flake-layout.md) | Keep JS/TS setup used by surviving app/runtime cases. No rule-set change or new CI provider is in scope. |

## Options

| Option | Benefits | Risks |
|---|---|---|
| Add a new required migration job | Clear ownership | New required branch-protection configuration is outside repository control and adds a runner. |
| Add exact selectors/companions to existing lanes | Reuses existing required result and native runner guarantees | Requires synchronized area, root, matrix, and trigger updates. |
| Retain only the existing broad Node lane until the end | No intermediate routing work | New checks can silently drift and have no required execution proof before cleanup. |

## Research needed

- Validate scoped and full plan parity for each area/root path and test negative handling when a declared selector/companion is missing or fails.
- Verify the Fly Nix contract is built on the existing native ARM Linux shell lane without removing loopback deployment checks.
- Record existing root inventory drift and verify it on the implementation base; do not make an unrelated repair part of this migration.
- Review GitHub protection only as operator context; the migration cannot change its external settings.

The [flake layout rollout notes](../../../docs/flake-layout.md#ci-planning) state that `Required result` must be configured as the branch-protection check before scoped routing is relied on. External branch protection is outside this migration and, per operator direction, is not a cutover gate; in-repository job behavior can be verified, but merge enforcement remains an external setting.

**Effort / risk:** M / medium. The routing model exists, but multi-inventory consistency and runtime-safe cleanup require regression coverage.
