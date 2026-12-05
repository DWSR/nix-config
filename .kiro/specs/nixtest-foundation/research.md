# Research and gap analysis

## Summary

- **Feature:** `nixtest-foundation`
- **Discovery scope:** Brownfield test-runner and flake-input integration.
- **Key findings:** There is no existing Nixtest integration. The root and Home Base own different lock contexts. Current production registry and guest prewarm logic would expose a newly declared flake unless it is explicitly excluded.

## Requirement-to-asset map

| Requirement | Existing asset | Gap or constraint |
|---|---|---|
| 1–2: Results and observation | [Home Base Tailscale renderer check](../../../flakes/home-base/checks/tailscale-serve-render.nix), [baseline runtime tests](../../../flakes/home-base/tests/tailscale-serve/hm-render.test.js) | Runs a nested evaluator through Node, matches both required/forbidden diagnostics, and uses `read-only` store mode on Darwin. No adapter currently validates cases and process outcomes. |
| 3: Test-only and offline execution | [root inputs](../../../flake.nix), [registry filter](../../../flake/compat.nix), [Fabro prewarm traversal](../../../flakes/fabro-vm/scripts/fabro-flake-inputs.nix) | Registry includes every non-area flake; recursive prewarm walks all child inputs. The test-only source must be excluded without dropping ordinary dependencies. |
| 4: Native runner conformance | [area check systems](../../../flakes/home-base/flake.nix), [area CI matrix](../../../.github/workflows/ci.yml) | `aarch64-darwin` and `aarch64-linux` are native lanes. Upstream evidence only shows Linux amd64. Native source build and actual runner behavior remain unverified. |
| 5: Pilot | Home Base check and fixture modules above | No focused Nixtest selector exists; verify the valid render and one contractual invalid option before bulk migration. |

## Architecture options

| Option | Benefits | Risks |
|---|---|---|
| Use the upstream wrapper/export as-is | Lowest adapter surface | Upstream v1.5.0 export uses shell `echo` with single-quoted JSON. It also does not reject an empty suite set. |
| Owner-local thin adapter over upstream library and runner | Keeps area execution locked and explicit; can guard empty cases and write literal JSON | Root and Home Base wrapper conformance must remain aligned; observations need a bounded protocol. |
| Build a repository-owned runner | Full control of export and failure model | Duplicates upstream comparison/reporting and creates a second testing framework. |

## Upstream findings

The immutable source is [v1.5.0](https://gitlab.com/api/v4/projects/69537646/repository/tags/v1.5.0), commit `c4ab29d7964ac1fabca4960aad12fe8c71242077`, under MIT. Its [`?dir=lib` flake](https://gitlab.com/TECHNOFAB/nixtest/-/blob/c4ab29d7964ac1fabca4960aad12fe8c71242077/lib/flake.nix) accepts caller `pkgs` and exposes `mkNixtestConfig`; it does not export a ready check. The normalized manifest can be encoded as literal JSON and the runner invoked by an owning check. See [shared upstream evidence](../../steering/nixtest-migration-research.md#upstream-evidence) for CLI exits, `tryEval`, and source references.

## Integration findings

Home Base's current area check runs Node and a nested evaluator; its Darwin invocation uses `local?read-only=true`. The error cases for unsupported types/options are evaluator diagnostics, not all module assertion records. A typed assertion-only pilot would not establish this diagnostic path. The observation collector therefore needs an area-owned evaluator app that runs outside the derivation builder and reports its status and diagnostic. The [Home Base baseline check](../../../flakes/home-base/checks/tailscale-serve-render.nix) and [fixture suite](../../../flakes/home-base/tests/tailscale-serve/hm-render.test.js) are the pilot assets. The app is the first area implementation of the protocol, not a root host probe.

The upstream library has no CLI output in its `?dir=lib` flake. The caller builds `package.nix` from the exact pinned source root with its own `pkgs`. Its generated manifest must not be used because it shells out to `echo` with single-quoted JSON. Literal serialization of `finalConfig` retains the upstream case semantics without adding a serializer dependency.

## Risks and evidence needed

- Native Go package build and runner pass/fail behavior must be observed with the locked consumer set on both ARM systems.
- A zero-test runner exits successfully. A filtered or empty manifest must be rejected before invocation.
- Test source staging is external to the deployed store prewarm. Prove ordinary offline probes with deployment prewarm alone and test probes with a separate worker cache.
- The Home Base invalid-option diagnostic must be reached on the expected evaluator boundary; a failure to obtain the store is not a pass.

**Effort / risk:** L / high. Runner adoption is bounded, but two lock contexts, produced closures, offline staging, and diagnostic parity all need evidence.
