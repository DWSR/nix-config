# Shared research: Nixtest migration

## Baseline

`origin/main` at `32aa847c1c607a51364f8ecd52775059c3c4dee0`. The source survey found 144 standalone `.test.js`, `.test.mjs`, and `.test.ts` files: 56 in root `tests/` and 88 in area flakes. It also found 33 JS/MJS support files in those trees and 16 private test-directory `package.json` files. Counts are a discovery census, not a count of executed or in-scope cases. Directory `main` fields, test registrations generated in loops, and legacy gates can make the execution set differ from the filenames.

| Owner | Baseline suite families | Gap to close |
| --- | --- | --- |
| Root builders and host setup | Linux/Mac remote builders, Fabro Darwin builds, Lima, personal Tailscale | The Linux [combined check](../../checks/integration/builders.nix) passes a projection; [the index](../../tests/linux-nix-remote-builder/index.js) only loads the combined suite in that mode. The direct suite has distinct diagnostics, fixtures, and script tests. |
| Root applications and MCP | AgentMemory–OpenCode, Pi, LiteLLM routing and service, Fly, Git MCP, GH Stack, grep.app, ast-grep, RTK | Host render, pin/source contracts, and package identity share files with real byte, permission, CLI, and daemon checks. The AgentMemory [matrix dispatcher](../../tests/agentmemory-opencode/index.js) pulls in area compaction cases but does not load every root test. The Fly CLI shell lane is distinct from the area flake. |
| Area modules | `agentmemory`, `pi`, `builders`, `fabro`, `fabro-vm`, `home-base`, `macos-desktop`, `mcp`, `omlx`; shared fixtures in `litellm` and `fly` | Module/metadata projections and platform-specific cases live beside runtime harnesses. [Sandbox pin cases](../../flakes/fabro-vm/tests/sandbox/pin.test.js) have both standalone-fixture and real-guest check subjects; the wrapper-negative cases only apply to the fixture. |
| Area OpenCode | Cost diagnosis, nono audit, nono launcher, session compaction, RTK, subagent context budget, turn timestamps | Runtime-heavy trees are not wholesale Nix migrations. Trace each assertion to the renderer/configuration, package input, patch/CLI behavior, or operational documentation it actually tests. [OpenCode checks](../../flakes/opencode/checks/default.nix) run pure JS and Node type-stripped TS with deliberate prerequisites. |

## Requirement gaps

| Requirements | Existing asset | Missing or constrained |
| --- | --- | --- |
| 1, 5 | Native `checks.<system>`; Node projections, fixtures, and direct entrypoints | **Missing:** case-level ownership and coverage map. Account for registered, skipped, and direct-only cases as well as already-native checks and surviving Node consumers. The [layout spec](../specs/flake-repository-layout/requirements.md) preserves existing subjects and selectors. |
| 1.3, 2 | Production assertion records, pure Nix fixture tests, Fly's [store-free diagnostic replay](../../flakes/fly/tests/module.test.nix) | **Constraint:** some legacy cases need actual evaluator stderr and status, including a zero-exit warning. Some render projections read generated files via import from derivation (IFD). Unrelated evaluator/store failure is not the expected failure. |
| 3 | [Layout commands](../../docs/flake-layout.md), root origin merger and compatibility aliases | **Constraint:** standalone area URI must capture the repo with `?dir=flakes/<area>` when it needs a declared sibling. Alias the composed area check, not a derivation from a separate lock context. `attrNames` is discovery, `.drvPath` and `--no-build` evaluate, and `nix build` executes a check. |
| 4 | Direct root inputs, per-area locks, root `follows`, [pin validation](../../scripts/flake-scope.py) | **Missing:** Nixtest edge checks including `dir`, required edges, and `narHash`. Current root [registry filter](../../flake/compat.nix) would register Nixtest; [prewarm traversal](../../flakes/fabro-vm/scripts/fabro-flake-inputs.nix) would retain it through an area edge as well as directly. The downstream [Fly consumer lock](../../tests/fly-app/fixture/flake.lock) composes root. |
| 5 | [CI plan](../../scripts/ci-plan.py), [root inventory](../../.github/ci-root-checks.json), [native lanes and `Required result`](../../.github/workflows/ci.yml) | **Constraint:** new attrs do not schedule themselves; some root names are excluded from the full PR build loop. Root `no-direct-sops-unit-paths` is declared but absent from the current Darwin routing inventory; verify on the implementation base and track separately rather than attributing its failure to Nixtest. |

`updated_at`: 2026-12-09.

The CI inventory now routes `no-direct-sops-unit-paths` to the
`aarch64-darwin` root lane. The gap above describes the surveyed baseline
only. The test-only Nixtest foundation and Home Base pilot are now wired;
the [migration roadmap](roadmap-nixtest-migration.md) tracks the remaining work.
See the [reviewed root inventory][root-ci] for check routing.

[root-ci]: ../../.github/ci-root-checks.json

### Representative parity traps

- [LiteLLM catalog](../../tests/litellm-routing/catalog.test.js) and [Hammerspoon validation](../../flakes/macos-desktop/tests/hammerspoon-keybindings/validation.test.js) match real `throw` diagnostics. The Hammerspoon `luac -p` gate is separate. [Home Base Tailscale](../../flakes/home-base/tests/tailscale-serve/hm-render.test.js) checks required and forbidden messages, including builtin/module option errors not available as assertion records.
- The [root Git MCP signing tests](../../tests/git-mcp/hm-render.test.js) force the actual Darwin toplevel `.drvPath`, test enabled and disabled MCP, and distinguish malformed input from stack overflow. [Personal builder dispatch](../../tests/linux-nix-remote-builder/personal-dispatch.test.js) distinguishes a missing-pin warning with usable machine output from a malformed-pin rejection. A generic catch or a synthetic area host does not preserve either.
- [Fabro service](../../flakes/fabro/tests/fabro-service/hm-render.test.js) can skip its negative case on a read-only store error. [LiteLLM service](../../tests/litellm-service/hm-render.test.js) and [Linux builder integration](../../checks/integration/builders.nix) read rendered YAML, wrappers, or an `@` builders file. The input attrset is not a substitute for an assertion about a rendered value. Tests about built bytes, modes, execution, or closure remain in the runtime lane.
- The [Linux builder README contract](../../tests/linux-nix-remote-builder/readme-contract.test.js) evaluates the documented expression, not a hand-copied equivalent. Git MCP source contracts exercise lexer-like controls such as quoted/comment decoys and heredoc behavior. Patch selection/order is declarative packaging; the patched program's behavior is not.

## Upstream evidence

- [Nixtest v1.5.0](https://gitlab.com/api/v4/projects/69537646/repository/tags/v1.5.0) resolves to `c4ab29d7964ac1fabca4960aad12fe8c71242077`. The [release feed](https://gitlab.com/api/v4/projects/69537646/releases/permalink/latest) still listed v1.4.1 during research. The pinned source is [MIT](https://gitlab.com/TECHNOFAB/nixtest/-/blob/c4ab29d7964ac1fabca4960aad12fe8c71242077/LICENSE.md); its [Go package](https://gitlab.com/TECHNOFAB/nixtest/-/blob/c4ab29d7964ac1fabca4960aad12fe8c71242077/package.nix) has a fixed vendor hash. The `?dir=lib` [subflake](https://gitlab.com/TECHNOFAB/nixtest/-/blob/c4ab29d7964ac1fabca4960aad12fe8c71242077/lib/flake.nix) uses caller-supplied `pkgs`; it does not require moving the consumer to flake-parts.
- [`mkNixtestConfig`](https://nixtest.projects.tf/reference/#mknixtestconfig) exposes `finalConfig` (normalized Nix suite list) and `finalConfigJson` (JSON file derivation). A `unit` can export `actual = null` as a typed placeholder. The CLI accepts an [exported JSON suite list](https://gitlab.com/TECHNOFAB/nixtest/-/blob/c4ab29d7964ac1fabca4960aad12fe8c71242077/internal/types/types.go) with explicit test types; it compares decoded values (object key order immaterial, array order significant). The subflake exposes no CLI package output; [`sourceInfo.outPath`](https://github.com/NixOS/nix/blob/2.36.0/src/libflake/call-flake.nix) locates the upstream package at the checkout root. Upstream exposes no ready-made flake check; merely building a manifest or wrapper runs nothing.
- At this pin the [CLI](https://gitlab.com/TECHNOFAB/nixtest/-/blob/c4ab29d7964ac1fabca4960aad12fe8c71242077/cmd/nixtest/main.go) returns 2 for failed cases, 1 for file/JSON errors, and 0 for an empty or all-skipped run. Eval/export errors prevent the runner from starting. The [runner](https://gitlab.com/TECHNOFAB/nixtest/-/blob/c4ab29d7964ac1fabca4960aad12fe8c71242077/internal/runner/runner.go) applies skip filters after export; filtering at the CLI cannot protect unselected Nix thunks.
- The [upstream manifest exporter](https://gitlab.com/TECHNOFAB/nixtest/-/blob/c4ab29d7964ac1fabca4960aad12fe8c71242077/lib/default.nix#L24-33) interpolates JSON into a single-quoted shell `echo`. Apostrophes in Nix source or render text do not reliably round-trip through that exporter.
- [`tryEval`](https://nix.dev/manual/nix/2.36/language/builtins.html#builtins-tryEval) catches forced `throw`/failed `assert` but returns no diagnostic and does not catch `abort` or builtin type errors. Nixtest [`script`, `actualDrv`, and VM execution](https://gitlab.com/TECHNOFAB/nixtest/-/blob/c4ab29d7964ac1fabca4960aad12fe8c71242077/internal/nix/service.go) can invoke `nix build`; `script` has a restricted environment by default. Neither belongs unqualified inside a sandboxed check builder.
- The [upstream build log](https://gitlab.com/TECHNOFAB/nixtest/-/jobs/18624281152/raw) covers Linux amd64, not the consumer's two ARM lanes. The [runner record](../../docs/flake-layout.md#known-builder-blockers) documents Intel Darwin as an existing blocker; upgraded nixpkgs stdenv also rejects Intel on paths using that pin. The [Dependabot Nix input parser](https://github.com/dependabot/dependabot-core/blob/main/nix/lib/dependabot/nix/lockfile/dependency_input.rb) skips an explicit original revision, so source-SHA bumps require coordinated lock changes.

## Options and risk

| Option | Effort / risk | Trade-off |
| --- | --- | --- |
| Use upstream wrapper directly in top-level CI | M / high | Fewer adapters; changes the check execution contract and needs new routing wherever check derivations currently gate coverage. |
| Add a separate shared support flake | L / medium | One adapter source. A support edge outside `flakes/<area>` needs resolver, lock, cache-key, and discovery support; making it a new area changes the reviewed inventory. |
| Extend current check derivations with thin owner-local adapters and a top-level diagnostic exception | L / medium | Preserves area ownership and existing build lanes; requires a common contract, two runner conformance paths, and explicit staging for test sources outside deployed closures. |

Typed render results, file observations, and evaluator results all fit the same named JSON comparison envelope. Upstream handles comparison/reporting; the gap is scheduling and collecting observations, not another test runner. The feature designs define owner-specific adapters and their integration contracts.

## Evidence still required

- Native build, passing, failing, and empty-selection evidence on `aarch64-darwin` and `aarch64-linux` using the actual locked consumer package sets and CI evaluator. Record Intel results and blockers as such; no new Intel support is implied.
- Prove the diagnostic adapter against the actual Tailscale option forcing and real Darwin host projections. Compare status and diagnostic against a legacy baseline and valid controls. Fail if a process could not reach the intended evaluator boundary.
- Prove clean locked standalone and composed resolution, compatibility selector parity, registry/prewarm closure exclusion, and offline test-cache staging. Refresh the source census and CI baseline at implementation start to account for changes after `32aa847c`. An old nested-evaluator failure or inability to obtain baseline evidence blocks retirement of its cases.

No consumer tests, Nix builds, or deployed host changes were performed during specification research.
