# Nixtest contracts

The repository asserts its Nix contracts with
[Nixtest](https://gitlab.com/TECHNOFAB/nixtest) instead of Node test harnesses.
The runner is a **test-only** input: it is not deployed, not prewarmed on hosts,
and never reads a real credential or activates a host. This guide covers how to
run the remaining contracts, what each result means, and where the migration
inventory lives.

## Focused commands

Each area publishes its migrated checks under its own flake, and root publishes
the composed host/guest contracts. Build the selector you are changing; a
selector name or `.drvPath` evaluation is not proof that a case ran.

```sh
# Area check (standalone area flake, resolved from the repository root).
nix build --no-link 'path:.?dir=flakes/<area>#checks.aarch64-darwin.<check>'
nix build --no-link 'path:.?dir=flakes/<area>#checks.aarch64-linux.<check>'

# Root selector (composed flake).
nix build --no-link '.#checks.aarch64-darwin.<selector>'
nix build --no-link '.#checks.aarch64-linux.<selector>'

# Discover selector names without building anything.
nix eval --json 'path:.?dir=flakes/<area>#checks.aarch64-darwin' --apply builtins.attrNames
nix eval --json '.#checks.aarch64-darwin' --apply builtins.attrNames

# The whole area or root evaluation, without building checks.
nix flake check --no-build 'path:.?dir=flakes/<area>'
nix flake check --no-build 'path:.'
```

The CI routing inventory names every selector and the runner it uses:

```sh
nix eval --json .#checks.aarch64-darwin --apply builtins.attrNames > /tmp/live-checks.json
nix-config ci-plan check-inventory --system aarch64-darwin \
  --live /tmp/live-checks.json
nix-config flake-scope validate --root . \
  --checks /tmp/area-checks.json --dag /tmp/area-dag.json
```

`area-checks.json` and `area-dag.json` are the reviewed `AREA_CHECKS` and
`AREA_DAG` blocks from `.github/workflows/ci.yml`. The `scope-matrix` job
writes them to disk and runs `nix-config flake-scope matrix` + `nix-config ci-plan plan`;
`check-inventory` runs in the `flake-check`/`flake-check-linux` jobs against
a `nix eval ... attrNames` file. `nix-config flake-scope validate` is a local
lock and manifest audit, not a CI step.

## Companion apps

Some evaluator diagnostics cannot be expressed as a Nix assertion value (for
example a CLI rejection message or a successful warning). Those cases have a
lazy companion app whose name starts with `nixtest-eval-` and names its owning
selector. All companion apps are subcommands of `nixtest-companion` from
`flakes/nixtest-support`; no Python runtime or `PYTHONPATH` is required. Run the
companion together with its selector; it evaluates a valid control first, then
the fixed rejection fixtures.

| Selector | Companion(s) |
| --- | --- |
| `nixtest-conformance` | `nixtest-eval-root-registration` |
| `nixtest-root-git-mcp-signing` | `nixtest-eval-root-git-mcp-signing` |
| `nixtest-root-litellm-catalog` | `nixtest-eval-root-litellm-catalog` |

```sh
nix run .#apps.aarch64-darwin.nixtest-eval-root-litellm-catalog \
  -- --output "$TMPDIR/nixtest-eval-root-litellm-catalog.json"
```

Area rows also run owner-scoped companions in the same job as their check:
`nixtest-eval-fabro-service` (fabro), `nixtest-eval-sandbox-pin` (fabro-vm),
`nixtest-eval-tailscale-serve` (home-base), and
`nixtest-eval-hammerspoon-keybindings` (macos-desktop).

CI runs every planned companion inside the required root jobs
(`flake-check` on `aarch64-darwin`, `flake-check-linux` on `aarch64-linux`).
A missing companion app or a nonzero companion exit fails the job and therefore
`Required result`; the list is published by the planner in full and scoped
plans alike.

## Platforms and blockers

| System | Status |
| --- | --- |
| `aarch64-darwin` | Supported; native root and area lane (`macos-latest`). |
| `aarch64-linux` | Supported; native root and area lane (`ubuntu-24.04-arm`). |

`x86_64-darwin` is not a supported system: the shared nixpkgs 26.11 pin dropped
it, so no manifest or CI lane declares it.

Every ledger records per-platform status under `platforms`: `selected`
(executed on that system's lane), `excluded` (the reviewed area policy omits
the row, with the focused command and routing reason), or `blocked` (the pin
or builder prevents evaluation). Excluded and blocked rows are never reported
as passes.

A record whose selector was retired with its subject (the `linux-builder`,
`mac-builder`, and `fabro-vm` guests) keeps its rows and declares `retirement`
(`check`, `removedBy`, `reason`) instead of `ci`/`platforms`: those fields
describe current routing and must never name a selector the inventory no
longer has.

## Executed, evaluation-only, and blocked

- **Executed** — the selector or companion was built/run on its applicable
  system and exited zero (or produced its declared rejection). Only this counts
  as parity evidence.
- **Evaluation-only** — `nix eval ...drvPath` or `nix flake check --no-build`
  proves the selector exists and evaluates; it does not execute the case.
- **Blocked/excluded** — recorded with the command and reason; retained as a
  documented gap, never as a pass.

## Offline staging

Deployment prewarm deliberately excludes the `nixtest` input, so a connected
runner stages the locked test source before an offline check can use it:

```sh
nix-config nixtest-stage-inputs stage --root . --system aarch64-darwin --cache-dir "$RUNNER_TEMP/nixtest-stage"
nix-config nixtest-stage-inputs check --root . --system aarch64-darwin --cache-dir "$RUNNER_TEMP/nixtest-stage"
```

The Home Base CI row runs the same two commands and then the two-phase staging
proof in `flake/test-cli/tests/staging.rs`. The locked source identity
is audited offline by `nix-config flake-scope validate`, which compares the
root, standalone-area, composed-area, and Fly-consumer fixture pins.

## Migration ledgers

Each owner records its baseline-to-replacement mapping in a ledger:

- `flakes/<area>/tests/nixtest/coverage.json` — area-owned contracts.
- `tests/nixtest-migration/coverage/root-*.json` — root host, guest, tool, and
  service contracts; `root-selectors.json` is a state-only integration record.

A row's `state` is one of `ported`, `retained`, `blocked`, `excluded`, or
`out-of-scope`. `ported` rows carry the replacement selector/case, execution
evidence, and an entry in the record's `ci` list, unless the record declares
`retirement` because that replacement check was removed from the repository;
`retained` rows keep their runtime gate; `out-of-scope` rows are non-JS/TS
harness behavior (native Nix checks or runtime/app behavior).

`tests/nixtest-migration/coverage.test.py` validates the ledgers offline and
runs in the `scope-matrix` job. Add a new owner to its `RECONCILED_RECORDS`
tuple in the same change that adds the ledger, and give it `ci` and `platforms`
evidence.

### Final counts

Every in-scope baseline assertion is accounted for exactly once. Two
`ported` rows are migration-added contract coverage (annotated in their
`baselineSubcase`) rather than baseline subcases; they are included in the
`ported` column below:

| Owner | Ported | Retained | Out of scope |
| --- | --- | --- | --- |
| `agentmemory` | 7 | 1 | 0 |
| `builders` | 25 | 0 | 0 |
| `fabro` | 15 | 9 | 0 |
| `fabro-vm` | 58 | 17 | 0 |
| `home-base` | 17 | 18 | 0 |
| `macos-desktop` | 9 | 6 | 5 |
| `mcp` | 4 | 86 | 1 |
| `opencode` | 20 | 785 | 6 |
| `pi` | 3 | 0 | 1 |
| `root` (all `root-*.json`) | 163 | 18 | 0 |
| **Total** | **321** | **940** | **13** |

The `mcp` ledger also records `omlx` under `removedOwners`: that owner was
deleted from the repository and contributes no rows.

Runtime suites (process, database, Git, loopback, packaged-executable
behavior) stay in their existing JS/TS checks and CI lanes. External
branch-protection settings are operator-managed and outside this migration.
