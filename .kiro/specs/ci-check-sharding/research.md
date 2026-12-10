# Research and Gap Analysis

Baseline: `770eab8` on `main`. The [repository rules query](https://api.github.com/repos/DWSR/nix-config/rules/branches/main) returned `Required result` as the required Actions context.

## Gap Analysis

| Requirement | Existing assets | Gap or constraint |
|---|---|---|
| 1 | [Dispatch and route planner](../../../scripts/ci-plan.py); [layout validator](../../../scripts/flake-scope.py); [root rules](../../../.github/ci-root-checks.json); [area policy](../../../.github/ci-area-policy.json) | Root live names are used only to detect drift after a native worker starts. `AREA_CHECKS` in CI and `flake-layout-scope` duplicates standalone names. Keep full structural validation before filtering; replace copied names without removing explicit path, runner, and omission policy. |
| 2 | [Native jobs](../../../.github/workflows/ci.yml); [workflow tests](../../../tests/ci-workflow/ci.test.py) | A full plan selects 58 Darwin and 8 Linux root builds, 6 Darwin and 14 Linux area rows, plus Lima and Fly. No shared partition or execution interface exists. Root/area aliases must stay distinct because they use different locks. |
| 3 | [Lima derivation](../../../checks/integration/lima.nix); [workflow companion steps](../../../.github/workflows/ci.yml) | `limactl` runs *inside* a derivation and rejects root: invoking the client as non-root after the build-user override is not sufficient. Fly's nested Nix and loopback tests need the shell; its sandboxed check is not equivalent. Home Base's proof and the Darwin push evaluation cover more than check derivations. |
| 4 | [Hosted timing sample](#hosted-timing-sample); existing Nix installer and caches | Each legacy job does its own setup. Shared shard keys would compete for immutable entries; isolated keys avoid collisions but consume a shared cache quota. Serial runtime and peak disk use are unknown. |
| 5 | [`Required result` and its tests](../../../.github/workflows/ci.yml#L958-L1095) | The gate expects five legacy Nix job IDs and associated flags. A Fly-only change can have zero ordinary area and Linux root builds. Matrix-level status alone does not prove every planned item ran. |

| Approach | Strengths | Costs |
|---|---|---|
| Extend the existing workflow inline | Smallest change to job structure. | Inlines manifest parsing, two daemon modes, and failure accounting in YAML; hard to validate separately. |
| Replace CI with a new scheduler | Independent planning and execution contracts. | Duplicates or migrates proven dispatch and lock validation with no need for new infrastructure. |
| Extend the Python planner plus a shared shard executor | Reuses routing and makes partition and failure behavior independently testable. | Requires an atomic workflow contract cutover; native proofs are still needed. |

Effort: medium, spanning planner, validators, worker, workflow, and contract tests. Risk: medium, driven by existing flake evaluation and runner resource limits rather than new dependencies.

## Hosted Timing Sample

[Successful main push, run 48423565133](https://github.com/DWSR/nix-config/actions/runs/48423565133) at the baseline commit. The Actions jobs API provided step timestamps. These totals exclude dispatch, planning, reporting, and independent gates.

| Native execution | Workers | Sum of job durations | Sum of Nix store cache steps (restore and post) | First start to last finish |
|---|---:|---:|---:|---:|
| Darwin | 8 | 115m 15s | 39m 22s | 55m 04s |
| Linux | 16 | 29m 46s | 9m 04s | 6m 03s |

Post steps include cache behavior beyond transfer. The worker span is not a measure of the total workflow or a forecast for serial execution. Reduced runner and cache work does not imply reduced elapsed time.

## Platform and Integration Findings

- [Nix laziness](https://nix.dev/manual/nix/2.36/language/evaluation#laziness) and the [IFD setting](https://nix.dev/manual/nix/2.36/command-ref/conf-file#conf-allow-import-from-derivation) allow name-only evaluation without forcing values. Shape-dependent IFD still fails, even when warm. [Root composition](../../../flake/compat.nix) probes source set names and [MCP](../../../flakes/mcp/checks/default.nix#L280-L298) can assert before returning a set. Linux enumeration of the real Darwin sets with IFD off needs a hosted parity proof; it does not prove the derivations build. Use [locked eval](https://nix.dev/manual/nix/2.36/command-ref/new-cli/nix3-eval) with lock updates forbidden, not just disk writes forbidden.
- Root publication is broader than scheduling. For example, [the root flake](../../../flake/outputs.nix#L1907-L1914) publishes `hammerspoon-keybindings` on all supported systems, but [routing](../../../.github/ci-root-checks.json#L261-L265) selects only its Darwin root build. The standalone Linux check is separate.
- [Actions dynamic matrices](https://docs.github.com/en/actions/reference/workflows-and-actions/expressions#fromjson) can consume a Linux planner's output and use per-row labels. [Job `if`](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#jobsjob_idif) runs before expansion. [Job outputs](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#jobsjob_idoutputs) have a 1 MB per-job limit (estimated as UTF-16), and equal matrix output names can overwrite one another. [A skipped required check can be treated as successful](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/collaborating-on-repositories-with-code-quality-features/troubleshooting-required-status-checks#handling-skipped-but-required-checks).
- [Hosted limits](https://docs.github.com/en/actions/reference/limits) cap a standard job at six hours. [Runner specs](https://docs.github.com/en/actions/reference/runners/github-hosted-runners#supported-runners-and-hardware-resources) list ARM64 for both current runner labels and nominal 14 GB SSDs; usable Nix store, scratch, and cache archive headroom require measurement on the actual image.
- [Nix cache restore](https://github.com/nix-community/cache-nix-action/blob/v7.0.2/src/restoreImpl.ts) can restore one prefix match without combining several archives. The [save path](https://github.com/nix-community/cache-nix-action/blob/v7.0.2/src/saveImpl.ts) skips an existing primary key; save-time GC cannot prevent earlier disk exhaustion. [Purge](https://github.com/nix-community/cache-nix-action/blob/v7.0.2/src/utils/purge.ts) can remove sibling entries when prefixes overlap. [Actions cache scopes and limits](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching#restrictions-for-accessing-a-cache) constrain branch reuse and default quota; idle caches are subject to eviction. Neither cache merges concurrent writes to one key.

## Design Synthesis Findings

- The legacy workers differ in executable preconditions, not in which job owns a store. The installed daemon already supports the two special jobs; the root-build override is the later state needed by the ordinary root and area jobs.
- No added action or external scheduler is required for bounded assignment. The new integration is the typed partition and runner-side outcome accounting; GitHub already provides job expansion, scheduling, and terminal state.
- The layout check can validate manifests and lock edges without recursive Nix discovery. Live name validation belongs with planning, which has both the standalone lock context and the working evaluator.

## Proofs Still Needed

- Complete names-only catalog from a Linux planner at a clean locked checkout, compared with native names for the two target systems. Distinguish missing expected check sets from documented omissions.
- Full and scoped plan parity against legacy selection; include Lima-only, Fly-only, Home Base, conditional omissions, stack and `.kiro/` skips, and full fallback.
- Cold and warm combined workers with the actual daemon sequence, cache behavior, timings, disk high-water measurements, and required-check failure controls. No native CI was triggered and no feasibility result is assumed by this specification.
