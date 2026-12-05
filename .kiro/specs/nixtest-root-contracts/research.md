# Research and gap analysis

## Summary

- **Feature:** `nixtest-root-contracts`
- **Discovery scope:** Brownfield integration tests over root host and composed flake outputs.
- **Key findings:** Root suites include actual host and cross-area subjects, and some direct-only cases assert warning/status or exact evaluator stderr. The area fixture is not a substitute for these subjects.

## Requirement-to-asset map

| Requirement | Existing asset | Gap or constraint |
|---|---|---|
| 1: Real subjects | [Root output composition](../../../flake/outputs.nix); [integration checks](../../../checks/integration/) | Some Node suites consume a generated report; root must produce the report from the actual host or guest config. Area fixtures are a separate case. |
| 2: Diagnostics | [Git MCP host negatives](../../../tests/git-mcp/hm-render.test.js), [personal builder pin cases](../../../tests/linux-nix-remote-builder/personal-dispatch.test.js), [LiteLLM catalog](../../../tests/litellm-routing/catalog.test.js) | `tryEval` cannot reproduce messages. Missing-pin warning is successful with output; invalid key is a rejection. Some checks need a process at the real host evaluator boundary. |
| 3: Source/artifact | [Linux builder README contract](../../../tests/linux-nix-remote-builder/readme-contract.test.js), [Git MCP source scanner](../../../tests/git-mcp/hm-render.test.js), root builder projections | Actual docs/source and rendered output must be inspected; copying the expression or testing only input attrsets loses parity. |
| 4–5: Focus/safety | Root `checks.<system>` selectors and [root CI selection](../../../.github/ci-root-checks.json) | Some runtime selectors are excluded from full cold CI. Root Nixtest checks must be separable from runtime and secret-dependent paths while compatibility names stay stable. |

The [shared research](../../steering/nixtest-migration-research.md#representative-parity-traps) has more exact examples, including Home Base option diagnostics and real/fixture pairs.

The root [LiteLLM catalog suite](../../../tests/litellm-routing/catalog.test.js) contains twelve negative evaluator cases matching the production `litellm-catalog:` diagnostic; a valid separate-evaluation control also guards that projection. The root Git MCP suite contains 23 invalid signing fixtures against the actual Darwin toplevel, including MCP-enabled/disabled controls and a stack-overflow exclusion. The personal builder suite distinguishes a successful missing-pin warning with serialized output from a malformed-key rejection. Keep these cases in the root diagnostic mapping, not in an area fixture ledger.

## Options

| Option | Benefits | Risks |
|---|---|---|
| Reuse area-fixture cases as root coverage | Avoids duplicating checks | Does not exercise actual hosts, selector composition, or root warning/diagnostic contracts. |
| Create root-owned cases and only needed lazy diagnostic probes | Preserves the root subject and keeps evaluation local to the selected check | The companion must use the actual pinned evaluator and must not be hidden inside a sandboxed build. |
| Continue broad `node --test` root directories | Preserves current harness behavior | Keeps Nix assertions tied to Node and may pull runtime dependencies into focused validation. |

## Risks and evidence needed

- Root enumeration must not force unrelated derivations or host outputs. Add per-case laziness tests for root probes.
- Diagnostic companions run outside the check derivation to use the normal store; they must never activate a host or print secret values.
- Existing runtime processes, Go-before-Node ordering, signer deadlines, and output-byte checks stay in their current lanes.
- Root selector names and exact check bodies need to be refreshed against the final implementation base; discovery used commit `32aa847c`.
- A lazy probe needs an explicit regression that listing/selecting unrelated checks does not evaluate its host extension or another probe.

**Effort / risk:** L / high. Most value projections are reusable, but host forcing order and contractual diagnostics need real root execution proof.
