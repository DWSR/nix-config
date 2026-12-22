# Handoff: migrate Python and shell automation to Rust/Nix

Baseline audit: `main` at `59d08724` (Git revision read at audit time). Tracked
files in the repository root only; `.worktrees/` and build `result*` trees are
excluded. The inventory below is the original audit; migration status is tracked
separately here because implementations have since moved.

## Migration status

The migration is being delivered as one-commit PRs in native Stack [#1215](https://github.com/DWSR/nix-config/stacks/1215). These slices are implemented and stacked; merge and CI completion remain separate gates.

- **Queues 1–3:** implementation slices complete (root CI tools, Nixtest harness/companions, and Fabro workflow helpers).
- **Queue 4:** deskflow certificate (#1219), Linux builder validation (#1220), Postgres contract (#1221), SQLite local-destination contract (#1226), persistent emergency-halt contract (#1232), and disk-pressure guard contract (#1242) are implemented. The `tests/fly-app/contract-smoke/` Rust CLI is implemented locally; PR, native Stack membership, and hosted validation remain pending.
- **Queue 5:** `cc-sdd-init` (#1223), AgentMemory tools (#1224), Fabro Tailscale reconciliation (#1225), and Fabro VM image load/keep, smoke, environment reconciliation, and verification (#1227–#1230) are implemented. Linux builder 1Password sync is implemented on the local, unsubmitted `stack/python-shell-rewrite/31-builder-secret-sync` branch; macOS builder 1Password sync is implemented on the local, unsubmitted `stack/python-shell-rewrite/32-mac-builder-secret-sync` branch. SQLite backup rclone verification is implemented and committed locally on `stack/python-shell-rewrite/33-sqlite-rclone-verify`; remote GitHub/native Stack operations timed out, so the slice is unsubmitted and has no PR or Stack membership. MCP secret verification is implemented and committed locally on `stack/python-shell-rewrite/34-mcp-verify-secrets`; remote GitHub/native Stack operations remain unavailable, so this slice is unsubmitted with no PR or Stack membership. MCP 1Password sync rewrite is implemented locally on `stack/python-shell-rewrite/35-mcp-sync-rust`; it is unsubmitted and has no PR or Stack membership. MCP SOPS secret activation rewrite is implemented locally on `stack/python-shell-rewrite/36-mcp-secrets-activate`; it is unsubmitted and has no PR or Stack membership. Fabro 1Password secret sync is implemented locally on `stack/python-shell-rewrite/37-fabro-secret-sync`; it is unsubmitted, with no PR or Stack membership. Home-base Git clone isolation is implemented in the current local Queue 5 slice as a Rust CLI; it is unsubmitted, with no PR or Stack membership. The Fly deploy orchestrator is implemented locally on `stack/python-shell-rewrite/39-fly-deploy-rust` as a Rust CLI with offline tests. It replaces the deploy wrapper's embedded Bash/Python while keeping the existing publisher and reconciler interfaces. The Fly publisher Rust slice is committed locally on `stack/python-shell-rewrite/40-fly-publish-rust` (`cb134a45`) with 6 offline tests and Clippy passing. A deployment mock exposed a missing-image diagnostic mismatch; its parity fix is included in the local `stack/python-shell-rewrite/41-fly-reconcile-rust` commit. The Rust reconciler is implemented locally there with 44 reconciler mocks and 25 deployment tests passing. Its targeted interruption-cleanup test passes on Darwin; the full SOPS suite is Linux-only and was skipped. Full Fly Nix integration and live acceptance remain unverified. The builder's Fabro Darwin build-smoke literal is ported on the local, unsubmitted `stack/python-shell-rewrite/42-fabro-darwin-smoke-rust` branch; 10 Cargo tests and the Nix package/builder-role checks pass, including custom-default empty-override coverage with fake Podman. No live builder ran. The mac-builder-readiness shell literal is ported on the local, unsubmitted `stack/python-shell-rewrite/43-mac-builder-readiness-rust` branch; 14 shared-crate tests and the Nix package/builder-role checks pass with SSH/Nix mocked. The mac-builder-tailscale-auth literal is ported on the local, unsubmitted `stack/python-shell-rewrite/44-mac-builder-tailscale-auth-rust` branch; 20 shared-crate tests, targeted Clippy/rustfmt, and the Nix package/builder-role check pass with Tailscale, jq, and sleep stubbed. The packaged wrapper was smoke-tested only with a fake Tailscale status response; no live tailnet join or credential was used. The mac-builder-deploy literal is ported on the local, unsubmitted `stack/python-shell-rewrite/45-mac-builder-deploy-rust` branch; 25 shared-crate tests, targeted Clippy/rustfmt, the Nix package, and the builder-role check pass with SSH, 1Password, tar, and gzip stubbed. Its first-install fallback uses the nix-darwin revision pinned in the target `flake.lock`; no live SSH, 1Password, or builder deployment was used. The broader Queue 5 audit continues in other areas.
- **Validation:** Queue 4/5 slices still need clean hosted checks. PRs #1227–#1229 have required-result failures associated with cancelled workflow dispatches; #1230 has failing area/prek checks to diagnose.

The tables below are the original scope inventory, not a claim that every row
is still pending. Reconcile them against the status above when adding or
completing slices.

Source of the rule: [`AGENTS.md`](../AGENTS.md) requires preferring Rust or Nix
for executables, wrappers, tests, and automation over shell or Python scripts,
because typing, strict formatting, testability, and SDK access are cheaper than
stringing CLIs together. Exceptions must be explicit and are authorized only
for an area that legitimately uses another language (LiteLLM is Python), or a
trivial wrapper.

## Inventory

`git ls-files '*.py' '*.sh' '*.bash'` reports 107 files, ~43,000 lines:

| Cluster | Files | Lines | Language |
| --- | --- | --- | --- |
| Root `scripts/` | 6 | ~3,500 | 3 × Python, 3 × shell |
| `.fabro/workflows/*/scripts/` | 10 | ~5,000 | Python |
| Nixtest harness + companion apps | 12 | ~3,400 | Python |
| Flake shell checks (builders, fabro-vm, sqlite-backup, git-hooks, .git-issue) | 11 | ~2,800 | shell |
| Tests (`tests/`, `flakes/*/tests/`, `*.test.py`) | 59 | ~29,400 | 58 × Python, 1 × shell |
| Fixtures / format targets (`flakes/nixvim/tests/fixtures`) | 2 | 13 | Python + shell |
| LiteLLM in-process modules | 3 | ~250 | Python (exception) |
| Other (`flakes/audiomxd-governor/test.py`) | 1 | 40 | Python |

Of the ~43k lines, roughly **13.7k are non-test production/tooling code** and
~29.4k are test suites that exercise it and the Nix configuration. The tests
are not the first target: they are the oracle that proves each rewrite.

## Decision rule

For each file ask: **is this executable or automation?** If yes, it moves to a
Rust binary or a Nix expression. If it is a test that stubs or drives an
executable, it moves only when that executable moves, or when it can be
replaced by a native Rust integration test with no new framework. Never
convert a test into a rewrite of what it asserts.

Target language conventions already present in the repo: Rust crates inside
their owning area (for example [`flakes/sdd/scripts/kiro-spec/Cargo.toml`](../flakes/sdd/scripts/kiro-spec/Cargo.toml)
with `serde`/`serde_json`), and area flakes exporting packages so the root does
not need to know where the implementation lives (see `.kiro/steering/structure.md`).
A rewrite must not widen the root import boundary or move area selectors.

## Queue 1 — root CI tooling (highest value, smallest risk)

Pure-stdlib, offline-testable scripts invoked by CI and documented in
[`docs/nixtest.md`](../docs/nixtest.md) and [`docs/flake-layout.md`](../docs/flake-layout.md).
Each already has a synthetic-fixture suite that can become Rust integration
tests with the same cases.

| Target | Lines | Replacement | Preserve |
| --- | --- | --- | --- |
| [`scripts/flake-scope.py`](../scripts/flake-scope.py) | 1,160 | `nix-config` Rust CLI subcommand `flake-scope` (`validate`, `matrix`) exposed from a root or `flakes/builders`/CI package | Every named diagnostic, exit code, the reviewable CI execution policy JSON semantics, and lock-identity fields (`type`, `owner`, `repo`, `rev`, `dir`, `narHash`). Update callers in `flake/outputs.nix`/`flake.nix`, `.github/workflows/ci.yml`, `docs/nixtest.md`, `docs/flake-layout.md`. |
| [`scripts/ci-plan.py`](../scripts/ci-plan.py) | 1,114 | same CLI subcommand `ci-plan` (`dispatch`, `plan`, `check-inventory`) | `nix-mode` of `off` / `scoped` / `full`, 60 KB plan bound, lane names, root selector companionship rules, `.github/ci-root-checks.json` comparison. |
| [`scripts/nixtest-stage-inputs.py`](../scripts/nixtest-stage-inputs.py) | 788 | same CLI subcommand `nixtest-stage-inputs` (`stage`, `check`) | Cache key construction, manifest fields under the runner cache (never inside the checkout), `--offline` propagation, named stale/missing diagnostics. |

Keep the Python CLI wrappers out of the repo once the binary is exported:
update the README/guides that say `python3 scripts/...` to the Nix-built
binary. The suites [`tests/flake-layout/flake_scope.test.py`](../tests/flake-layout/flake_scope.test.py),
[`tests/ci-workflow/ci.test.py`](../tests/ci-workflow/ci.test.py), and
[`tests/nixtest-migration/staging.test.py`](../tests/nixtest-migration/staging.test.py)
are the parity oracle; port their fixtures, then delete them.

## Queue 2 — Nixtest harness and companion apps

The Nixtest evaluator contract is implemented in Python and loaded through
`PYTHONPATH` ([`flakes/nixtest-support/flake.nix`](../flakes/nixtest-support/flake.nix)
exports `pythonPath`, `adapter`, and `observe`). One Rust crate in the
`nixtest-support` area replaces the shared runtime and gives companions typed
CLI/observation handling.

| Target | Lines | Notes |
| --- | --- | --- |
| [`flakes/nixtest-support/lib/nixtest_harness.py`](../flakes/nixtest-support/lib/nixtest_harness.py) | 181 | Shared env isolation, bounded stream capture, timeout/signal handling, observation writing. Public contract of the harness crate. |
| [`flakes/nixtest-support/lib/nixtest-observe.py`](../flakes/nixtest-support/lib/nixtest-observe.py) | 213 | Manifest slot collector. Keep rejected/duplicate/extra-slot diagnostics. |
| [`checks/lib/nixtest-root-probe.py`](../checks/lib/nixtest-root-probe.py), [`.../nixtest-root-git-mcp-signing.py`](../checks/lib/nixtest-root-git-mcp-signing.py), [`.../nixtest-root-litellm-catalog.py`](../checks/lib/nixtest-root-litellm-catalog.py), [`.../nixtest-root-litellm-service.py`](../checks/lib/nixtest-root-litellm-service.py) | 1,577 | Root companion apps; convert after the harness so each is thin config + fixture. |
| [`flakes/home-base/scripts/nixtest-eval-tailscale-serve.py`](../flakes/home-base/scripts/nixtest-eval-tailscale-serve.py) | 486 | Area-owned companion. |
| [`flakes/fabro/scripts/nixtest-eval-fabro-service.py`](../flakes/fabro/scripts/nixtest-eval-fabro-service.py) | 348 | Area-owned companion. |
| [`flakes/fabro-vm/scripts/nixtest-eval-sandbox-pin.py`](../flakes/fabro-vm/scripts/nixtest-eval-sandbox-pin.py) | 306 | Area-owned companion. |
| [`flakes/macos-desktop/scripts/nixtest-eval-hammerspoon-keybindings.py`](../flakes/macos-desktop/scripts/nixtest-eval-hammerspoon-keybindings.py) | 287 | Area-owned companion. |

Wiring changes: `flakes/nixtest-support/lib/nixtest.nix` and each area's
`package.nix`/check definition must invoke the binary instead of a Python
script with `pythonPath`; update `docs/nixtest.md` and
[`flakes/nixtest-support/tests/harness.test.py`](../flakes/nixtest-support/tests/harness.test.py)
(the harness suite is parity evidence during migration). Verify the sandbox
path: companion apps run outside the derivation sandbox with store access, so
the binary must be in the check closure without pulling Python.

## Queue 3 — Fabro workflow helpers

~5,000 lines of Python under `.fabro/workflows/*/scripts/`:

| Target | Lines |
| --- | --- |
| `.fabro/workflows/oneshot/scripts/tools.py` | 1,525 |
| `.fabro/workflows/security-remediation/scripts/tools.py` | 700 |
| `.fabro/workflows/kiro-spec/scripts/tools.py` | 642 |
| `.fabro/workflows/failure-triage/scripts/tools.py` | 567 |
| `.fabro/workflows/dependabot/scripts/tools.py` | 415 |
| `.fabro/workflows/kiro-feedback/scripts/tools.py` | 344 |
| `.fabro/workflows/kiro-task/scripts/tools.py` | 264 |
| `.fabro/workflows/dispatch/scripts/dispatch-security-scan.py` | 209 |
| `.fabro/workflows/dispatch/scripts/dispatch-stack-scan.py` | 202 |
| `.fabro/workflows/dispatch/scripts/dispatch_stage.py` | 129 |

These already talk HTTP directly (stdlib `urllib`) to Fabro/GitHub rather than
only shelling out, so a Rust crate with typed serde payloads and a GitHub API
client is a good fit. Two constraints to resolve before starting:

- **Runtime availability.** Workflow steps run in a Fabro workflow container.
  Decide how the Rust binary is shipped (Nix-built CLI on the host bind mount
  vs. committed static binary vs. a `cargo` step). Do not assume `cargo` exists
  in the workflow image; verify per workflow.
- **Version pinning.** After changing any file under a workflow directory,
  `scripts/pin-workflow-versions.sh` must be re-run to re-register the package
  version (content-addressed). All of this lives outside the Nix flake, so the
  Nix check closure does not guard it; add a check that the compiled helpers
  exist and satisfy the tests in `tests/fabro-workflows/` and `tests/dispatch/`.

`dispatch_stage.py` monkey-patches `sys.exit` and the exception hook; the Rust
version needs an explicit error type/exit-code mapping, not a literal
translation.

## Queue 4 — shell harnesses and scripts

| Target | Lines | Replacement / notes |
| --- | --- | --- |
| [`tests/fly-app/contract-smoke/`](../tests/fly-app/contract-smoke/) | Rust CLI (`fly-contract-smoke`) using the Fly Machines API directly; keep the `FLY_SMOKE_CONFIRM_APP` gate, two-run stable-Machine-ID proof, and failure mode. Rust unit coverage replaces `contract-smoke.test.py`. |
| [`flakes/builders/scripts/linux-builder-live-validate.sh`](../flakes/builders/scripts/linux-builder-live-validate.sh) | 722 | Rust CLI in the builders area; preserve confirmation gating, offline modes used by tests, and no-fallback restart semantics. |
| [`flakes/fabro-vm/tests/litellm-db-init/run.sh`](../flakes/fabro-vm/tests/litellm-db-init/run.sh) | 495 | Postgres scratch-cluster contract check. Replace `run.sh` + `cluster.sh` with one Rust integration test binary that drives `PG_BINDIR` (`psql`, `pg_dump`) and asserts schema/grant/role declarations. Keep the named failing table/view/role diagnostics. |
| [`flakes/fabro-vm/tests/postgres-scratch/run.sh`](../flakes/fabro-vm/tests/postgres-scratch/run.sh) + [`cluster.sh`](../flakes/fabro-vm/tests/postgres-scratch/cluster.sh) | 247 + 92 | Same binary/crate as above; both checks are area-owned under `flakes/fabro-vm/tests/`. Note these checks intentionally use the guest PostgreSQL package from `default.nix` in both places. |
| [`flakes/sqlite-backup/tests/sqlite-backup/disk-pressure-guard.test.sh`](../flakes/sqlite-backup/tests/sqlite-backup/disk-pressure-guard.test.sh), [`persistent-emergency-halts.test.sh`](../flakes/sqlite-backup/tests/sqlite-backup/persistent-emergency-halts.test.sh), [`local-google-drive-destination.test.sh`](../flakes/sqlite-backup/tests/sqlite-backup/local-google-drive-destination.test.sh) | 626 + 374 + 62 | Rust integration tests that invoke the packaged `sqlite-backup` wrapper with the same rendered fixtures (`SQLITE_BACKUP_*_RENDER` env). |
| [`scripts/deskflow-generate-cert.sh`](../scripts/deskflow-generate-cert.sh) | 222 | Rust CLI wrapping `openssl`/`sops`/`git` subprocesses; keep the refusal-to-clobber, `--force` rotation, and SHA-256 fingerprint output. |
| [`scripts/pin-workflow-versions.sh`](../scripts/pin-workflow-versions.sh) | 61 | Small wrapper over the `fabro` CLI and `jq`; fold into the same Rust CLI as Queue 1 or move to a Nix app. |
| [`flakes/home-base/modules/git-hooks/dispatcher.sh`](../flakes/home-base/modules/git-hooks/dispatcher.sh) | 29 | Nix-generated script or tiny Rust wrapper; low priority. Check whether a generated shell hook is acceptable under the ">10 lines in Nix literals" rule before inlining it. |
| [`scripts/bootstrap-nix-github-token.sh`](../scripts/bootstrap-nix-github-token.sh) | 142 | **Constraint:** this must run on a freshly-imaged host *before* Nix exists. A Nix-built binary cannot be its delivery vehicle. Either keep it as an explicitly authorized trivial bootstrap exception, or decide on a prebuilt/notarized binary shipped outside Nix. Do not silently start the rewrite without that decision. |
| [`.git-issue/statuses.bash`](../.git-issue/statuses.bash) | 36 | Generated by `git-issue-compile-statuses`; fix the generator (outside this repo) or leave alone. Do not hand-edit. |

## Queue 5 — remaining shell embedded in Nix and long literals

`AGENTS.md` also forbids shell scripts longer than 10 lines inside Nix
literals. This audit did not enumerate `writeShellScript*` bodies or heredocs in
`.nix` files; treat that as the next measurement pass. Likely candidates are
the packages under `flakes/*/scripts/*.nix` and wrapper derivations that
`runCommand` shell blocks. Move each over 10 lines into the owning area's Rust
crate as its own subcommand and keep Nix to a thin `makeWrapper`/`install`
expression.

## Non-targets and authorized exceptions

- **LiteLLM in-process modules** —
  [`flakes/litellm/litellm_session_identity.py`](../flakes/litellm/litellm_session_identity.py),
  [`litellm_affinity_bridge.py`](../flakes/litellm/litellm_affinity_bridge.py),
  and [`flakes/litellm/tests/affinity-bridge/test_session_identity.py`](../flakes/litellm/tests/affinity-bridge/test_session_identity.py).
  They subclass LiteLLM's `CustomLogger` inside the Python proxy; Rust cannot
  provide that interface. Authorized exception already stated in `AGENTS.md`.
- **Nixvim format fixtures** —
  [`flakes/nixvim/tests/fixtures/test.py`](../flakes/nixvim/tests/fixtures/test.py)
  and [`test.sh`](../flakes/nixvim/tests/fixtures/test.sh) are intentionally
  badly formatted input for formatter checks. Keep them.
- **`flakes/audiomxd-governor/test.py`** is a `runpy` harness for an executable
  implemented elsewhere; rewrite only when that executable itself is rewritten.
- **Long-lived test suites for Nix material.** The ~29k lines of Python under
  `tests/` and `flakes/*/tests/` mostly assert evaluated Nix outputs and stub
  CLI boundaries. They are not automation in the sense of shipping behavior;
  keep them until the implementation each one covers is Rust, then port cases
  alongside that rewrite. Converting them as a standalone project would burn
  effort with no behavior change and would break the current parity oracle.

## Per-cluster order and how to verify

1. Queue 1 (root CI tooling) first: no runtime container constraints, the
   fixtures already exist, and the produced binary establishes the crate
   layout and packaging pattern for everyone else.
2. Queue 2 (Nixtest) second: shared harness first, then companions per area so
   each area check is independently verifiable with its existing
   `nix build --no-link 'path:.?dir=flakes/<area>#checks.aarch64-darwin.<check>'`
   command.
3. Queue 4 shell harnesses inside the areas that already own them
   (`fly-app` in root tests, builders, fabro-vm, sqlite-backup); do each area
   separately so selector inventories do not churn.
4. Queue 3 (workflows) only after the binary delivery question is answered;
   re-pin with `scripts/pin-workflow-versions.sh` and confirm the workflow
   tests.
5. Queue 5 last, area by area.

For every rewrite:

- Keep the existing check name and selector. If a selector or inventory entry
  must change, update `tests/nixtest-migration/coverage.test.py`,
  `.github/ci-root-checks.json`, `.github/workflows/ci.yml`, and
  `.github/ci-area-policy.json` in the same change.
- Demonstrate parity with: one valid input that still passes, one mutated or
  broken input that still fails with the same actionable diagnostic, and the
  relevant `tests/.../*.test.py` suite converted or still driving the new
  binary. Run Linux-only checks on `aarch64-linux`, not as `.drvPath` evals.
- Update the docs that show literal `python3 scripts/...` invocations
  (`docs/nixtest.md`, `docs/flake-layout.md`, `docs/fabro-workflows.md`).
- If the script is referenced from Nix, find every caller before deleting the
  file. Build through the owning area; do not add imports from an area into
  unrelated areas or move an implementation to the root to avoid packaging.
- Do not add a new framework or wrapper crate just to host a 60-line script.
  A single `nix-config` (or per-area) binary crate with subcommands is the
  intended shape; a "trivial wrapper" that only relays one command line may
  legitimately stay in Nix (the explicit `AGENTS.md` exception).

## Local hook note for verification runs

In this checkout, `prek` reports a `dependency-cooldown` failure whose output
names paths under `.worktrees/*` (cargo/go/npm manifests replicated by managed
worktrees). That is a pre-existing recursive-walk artifact, not a regression
from this migration; confirm on a clean checkout as noted in the earlier
handoff before attributing hook results to a rewrite. Do not weaken the cooldown
policy to silence it. The fix belongs in the hook's directory exclusion for
`.worktrees/`.
