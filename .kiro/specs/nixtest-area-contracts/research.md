# Research and gap analysis

## Summary

- **Feature:** `nixtest-area-contracts`
- **Discovery scope:** Brownfield migration of isolated area test suites.
- **Key findings:** The discovery census has 88 standalone test files under area flakes, not 88 pure-Nix tests. Most suites mix an area fixture assertion with runtime behavior, and areas are validated from independent locks and runners.

## Existing owners and gaps

| Area owner | Baseline JS/TS files | Relevant distinction |
|---|---:|---|
| `agentmemory` | 2 | Module and package provenance cases; importer and packaged runtime behavior are separate. |
| `pi` | 1 | HM-enabled/disabled render cases; extension/plugin cases stay runtime. |
| `builders` | 2 | Builder-role and Lima render projections; preserve Darwin/Linux applicability. |
| `fabro` | 2 | Service render plus stubbed reconciliation. |
| `fabro-vm` | 3 | Sandbox rules, loader, and lock-pin cases; fixture verifier is a separate process. |
| `home-base` | 5 | Tailscale Serve and Git-clone HM render mix with real local Git/LFS behavior. |
| `macos-desktop` | 2 | Hammerspoon semantic/render rules and `luac` syntax gate are distinct. |
| `mcp` | 6 | Module fixture diagnostics and signer/proxy/runtime fixtures share an area. |
| `omlx` | 1 | HM render and generated service declarations. |
| `opencode` | 64 | Cost, audit, launcher, session compaction, RTK, context budget, and patch suites; many assert plugin/CLI behavior, not Nix. |

The file counts come from the [baseline survey](../../steering/nixtest-migration-research.md#baseline); loop-generated and gated cases require an implementation-time case ledger. Existing [area matrix inventory](../../../.github/workflows/ci.yml) lists per-system selectors. No area test runner currently uses Nixtest.

The Home Base pilot from `nixtest-foundation` is counted once in that area's ledger; this spec migrates the remaining cases. Each area workstream owns only its area's flake/lock, fixtures, and coverage record. The large OpenCode suite is divided by test family where its Nix contracts and runtime behavior do not share one short unit of work.

## Requirement-to-asset map

| Requirement | Existing asset | Gap or constraint |
|---|---|---|
| 1: Case parity | Listed per-area test directories; their owner flakes export `checks.<system>` | No case-to-owner ledger distinguishes registered, skipped, generated, and direct-only tests. |
| 2: Isolation | [Area pin/edge validator](../../../scripts/flake-scope.py); `?dir=flakes/<area>` source capture | Some areas need declared sibling sources; no area may import the root or another area's private tree. Nixtest input identity and `dir` are not currently validated. |
| 3: Runtime preservation | `node --test` directories, helper modules, and dedicated Go/Lua/Python/process checks | Case files contain both configuration assertions and runtime behaviors; translate by behavior, not filename. |
| 4–5: Executable results | Existing area check selectors and native CI jobs | New selectors are not automatically scheduled. Full composed pin/CI updates belong to the downstream cutover feature. |

## Options

| Option | Benefits | Risks |
|---|---|---|
| Translate whole test files | Fewer initial file splits | Moves application, package-byte, process, and service behavior into Nix cases or drops coverage. |
| Classify and migrate area Nix contracts; retain runtime tests | Preserves ownership and test subjects | Requires explicit case mapping and leaves JS/TS harnesses in mixed directories until cutover. |
| Migrate only pure value comparisons | Smaller initial changes | Leaves exact Nix diagnostics, source contracts, and rendered artifact assertions on the retired path. |

## Research needed

- Refresh the checkout census and classify each registered case, including files selected only by `index.js`, `main`, or a fixture environment.
- For each area, identify whether a diagnostic is a Nix assertion value, a checked module failure, or a process-level evaluator outcome before choosing the observation path.
- Re-run each migrated area standalone on supported runners and compare the composed selector's lock identity after root `follows` integration.

**Effort / risk:** XL / high. The individual owner tasks are independent, but the case count, platform distinctions, and mixed application suites make blanket translation unsafe.
