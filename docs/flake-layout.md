# Scoped repository flakes

`tests/flake-layout/baseline_check.py` checks a live inventory against
`baseline.json`; runner blockers are reported separately, never as a pass.
`tests/flake-layout/flake_scope.test.py` enforces the scoped area
registration, manifest, lock/pin, root-line-cap, and command-map contracts.

## Area commands

Each registered area owns `area.json`,
`flake.nix`, and `flake.lock`; root registers it as `area-<id>` and the
manifest `systems` must match the reviewed checks inventory. Areas with sibling
`path:` inputs must be addressed through the full capture; a direct
`path:./flakes/<area>` copies only the subdirectory and breaks its
`path:../<sibling>` inputs. Use `path:.?dir=flakes/<area>` (the same pattern as
`flakes/mcp`).

Run one area check with the table command; run an area's whole check set with:

```sh
nix flake check --no-build 'path:.?dir=flakes/<area>'
```

`nix flake check` evaluates only the current system unless you pass
`--system <system>` or `--all-systems`; run it on each declared system (or in
native CI) to cover the whole area. Ownership follows the design's area table;
shared pin/input updates are a single root-integrator change (`flake.lock` plus
the affected area locks), never an area-local edit to a host configuration.

The full root aggregate remains:

```sh
nix flake check --no-build 'path:.'
```

| Area | Systems | Checks | Command |
| --- | --- | --- | --- |
| `agentmemory` | `aarch64-darwin`; `x86_64-darwin` evaluate-only (no Intel builder; the nixtest checks fail evaluation because the shared nixpkgs pin 26.11 dropped x86_64-darwin) | `agentmemory-importer-fixture`, `agentmemory-module-fixture`, `agentmemory-package-fixture`, `nixtest-module-render`, `nixtest-package-contract` | `nix build --no-link 'path:.?dir=flakes/agentmemory#checks.<system>.<check>'` |
| `audiomxd-governor` | `aarch64-darwin` | `audiomxd-governor` | `nix build --no-link 'path:.?dir=flakes/audiomxd-governor#checks.<system>.<check>'` |
| `builders` | `aarch64-darwin` (builder roles route to Linux; the positive Lima cases stay on change triggers); `aarch64-linux` | `builder-roles-fixture`, `lima-vm-fixture`, `nixtest-builder-roles`, `nixtest-lima-vm` | `nix build --no-link 'path:.?dir=flakes/builders#checks.<system>.<check>'` |
| `fabro` | `aarch64-darwin` (standalone row omitted by the area execution policy; root selectors cover only the legacy composed Darwin suites, and `nixtest-fabro-service` Darwin routing is deferred to `nixtest-ci-cutover`); `x86_64-darwin` evaluate-only (no Intel builder; the nixtest check fails evaluation because the shared nixpkgs pin 26.11 dropped x86_64-darwin); `aarch64-linux` | `fabro-service`, `fabro-tailscale-reconcile`, `nixtest-fabro-service` | `nix build --no-link 'path:.?dir=flakes/fabro#checks.<system>.<check>'` |
| `fabro-vm` | `aarch64-darwin` (standalone row omitted by the area execution policy; root guest and sandbox selectors cover the real Darwin guest); `aarch64-linux` (the iii engine publishes no x86 artifacts) | `boot-image-fixture`, `fabro-service-fixture`, `iii-packages`, `nixtest-sandbox-loader`, `nixtest-sandbox-pin`, `nixtest-sandbox-rules`, `sandbox-loader-fixture`, `sandbox-pin-fixture`, `sandbox-rules-fixture` | `nix build --no-link 'path:.?dir=flakes/fabro-vm#checks.<system>.<check>'` |
| `fly` | `aarch64-linux` | `fly-app-consumer`, `fly-app-image`, `fly-app-module` | `nix build --no-link 'path:.?dir=flakes/fly#checks.<system>.<check>'` |
| `home-base` | `aarch64-darwin` (standalone row omitted by the area execution policy; root clone-isolation host and personal Tailscale selectors cover the personal-host wiring, and Darwin routing for the expanded `nixtest-tailscale-serve` and new `nixtest-git-clone-isolation` checks is deferred to `nixtest-ci-cutover`); `x86_64-darwin` evaluate-only (no Intel builder; the nixtest checks fail evaluation because the area nixpkgs pin 26.11 dropped x86_64-darwin); `aarch64-linux` | `git-cache-clone`, `git-cache-clone-package`, `git-clone-isolation`, `git-clone-isolation-package`, `nixtest-git-clone-isolation`, `nixtest-tailscale-serve`, `shell-render`, `tailscale-serve-render` | `nix build --no-link 'path:.?dir=flakes/home-base#checks.<system>.<check>'` |
| `litellm` | `aarch64-darwin` (standalone row omitted by the area execution policy; root routing, affinity, and service selectors cover the composed Darwin service); `x86_64-darwin` evaluate-only (no Intel builder); `aarch64-linux` | `litellm-affinity-bridge-fixture`, `litellm-catalog-fixture`, `litellm-gateway-fixture`, `litellm-home-manager-fixture`, `litellm-package-provenance` (the home-manager fixture is omitted on x86_64-darwin and the provenance check is Linux-only) | `nix build --no-link 'path:.?dir=flakes/litellm#checks.<system>.<check>'` |
| `macos-desktop` | `aarch64-darwin` (host-free renderers route to Linux; the bundle, annotations, semantics, and host wiring stay on change triggers); `x86_64-darwin` evaluate-only (no Intel builder; the new `nixtest-hammerspoon-keybindings` check fails evaluation because the shared nixpkgs pin dropped x86_64-darwin); `aarch64-linux` | `deskflow-render`, `hammerspoon-annotations`, `hammerspoon-brightness-ac-semantic`, `hammerspoon-caffeinate-semantic`, `hammerspoon-config-semantic`, `hammerspoon-config-semantic-rejects-bogus`, `hammerspoon-deskflow-watchdog-render`, `hammerspoon-deskflow-watchdog-semantic`, `hammerspoon-deskflow-watchdog-tests`, `hammerspoon-keybindings`, `hammerspoon-package`, `hammerspoon-timezone-menubar-semantic`, `hammerspoon-timezone-menubar-tests`, `nixtest-hammerspoon-keybindings` (the aarch64-darwin set is full; x86_64-darwin and aarch64-linux run subsets) | `nix build --no-link 'path:.?dir=flakes/macos-desktop#checks.<system>.<check>'` |
| `mcp` | `aarch64-darwin` (portable renderers route to Linux; the Darwin signer, gh-stack, SOPS bridge, and change-triggered GitHub server stay on Darwin); `x86_64-darwin` evaluate-only (no Intel builder; the nixtest checks fail evaluation because the shared nixpkgs pin dropped x86_64-darwin); `aarch64-linux` | `github-mcp-server`, `mcp-packages`, `git-mcp-fixture`, `gh-stack-mcp-fixture`, `grep-app-mcp-fixture`, `ast-grep-mcp-fixture`, `mcp-sops-bridge-fixture`, `nixtest-packages`, `nixtest-module-render`, `nixtest-sops-bridge` (the gh-stack and SOPS-bridge fixtures and `nixtest-sops-bridge` are Darwin-only; Linux runs the portable subset including `nixtest-packages` and `nixtest-module-render`) | `nix build --no-link 'path:.?dir=flakes/mcp#checks.<system>.<check>'` |
| `nixvim` | `aarch64-darwin` (standalone row omitted by the area execution policy; root Nixvim selectors still test the deployed Mac configuration); `x86_64-darwin` evaluate-only (no Intel builder); `aarch64-linux` | `nixvim-config-fixture`, `nixvim-integration-fixture`, `nixvim-smoke-fixture`, `nixvim-textobjects-keymaps-fixture` | `nix build --no-link 'path:.?dir=flakes/nixvim#checks.<system>.<check>'` |
| `opencode` | `aarch64-darwin` (portable selectors route to Linux; the native nono suites, the aarch64-darwin-only `nixtest-nono-module` render contract, and change-triggered package smoke stay on Darwin); `x86_64-darwin` evaluate-only (no Intel builder; the shared nixpkgs 26.11 pin dropped x86_64-darwin); `aarch64-linux` | `nixtest-nono-module` (aarch64-darwin only), `nixtest-rtk-module`, `nixtest-subagent-context-budget-module`, `opencode-cost-diagnosis-tests`, `opencode-nono-audit-tests`, `opencode-nono-audit-validate-check`, `opencode-nono-fixture`, `opencode-nono-validate-check`, `opencode-turn-timestamps-package`, `opencode-turn-timestamps-tests`, `opencode-web-fixture`, `rtk-opencode-fixture`, `rtk-opencode-validate-check`, `session-compaction-tests`, `subagent-context-budget-tests` (the nono fixture/validate checks and `nixtest-nono-module` are aarch64-darwin-only, the RTK and context-budget module contracts run natively on the aarch64-darwin and aarch64-linux rows while the shared 26.11 nixpkgs pin blocks x86_64-darwin evaluation, and the turn-timestamp package runs where the upstream artifact evaluates) | `nix build --no-link 'path:.?dir=flakes/opencode#checks.<system>.<check>'` |
| `packages` | `aarch64-darwin` (standalone row omitted by the area execution policy; the Linux metadata check evaluates the Darwin package set); `x86_64-darwin` evaluate-only (no Intel builder); `aarch64-linux` | `overlay-metadata` | `nix build --no-link 'path:.?dir=flakes/packages#checks.<system>.<check>'` |
| `pi` | `aarch64-darwin` (standalone row omitted by the area execution policy; the Linux fixture evaluates the Darwin package set, and Darwin routing for `nixtest-module-render` is deferred to `nixtest-ci-cutover`); `x86_64-darwin` evaluate-only (no Intel builder; the nixtest check fails evaluation because the shared nixpkgs pin 26.11 dropped x86_64-darwin); `aarch64-linux` | `nixtest-module-render`, `pi-module-fixture`, `pi-packages-fixture` | `nix build --no-link 'path:.?dir=flakes/pi#checks.<system>.<check>'` |
| `rex` | `aarch64-darwin` (full set; upstream publishes no `x86_64-darwin` release, so the area declares no Intel row); `aarch64-linux` (`rex-skill` only, the app bundle is macOS-only) | `rex-app`, `rex-skill` | `nix build --no-link 'path:.?dir=flakes/rex#checks.<system>.<check>'` |
| `sdd` | `aarch64-darwin` (standalone row omitted by the area execution policy; root `kiro-spec` checks cover the Mac package); `x86_64-darwin` evaluate-only (no Intel builder); `aarch64-linux` | `kiro-spec-cli`, `sdd-packages` | `nix build --no-link 'path:.?dir=flakes/sdd#checks.<system>.<check>'` |
| `sqlite-backup` | `aarch64-darwin` (the CLI smoke routes to Linux; the native pipeline and real Litestream smoke stay on change triggers); `x86_64-darwin` evaluate-only (no Intel builder); `aarch64-linux` | `litestream-runtime-pin`, `sqlite-backup-cli`, `sqlite-backup-tests` (the x86_64-darwin and aarch64-linux systems run subsets; the Darwin verifier activation module stays a root integration check) | `nix build --no-link 'path:.?dir=flakes/sqlite-backup#checks.<system>.<check>'` |

The `fly` row lists the area checks that build on ARM Linux. The deploy
runtime itself is host-native and also published as
`packages.aarch64-darwin.fly-app-deploy`; root exposes the Darwin
`fly-app-generator` check for the macOS root job.

The `lima-vm-fixture` covers `limaVM` and `limaLinuxBuilder`; the mac-guest
render proof stays in root `mac-nix-remote-builder` (`tests/mac-nix-remote-builder/personal-guest-render.test.js`), not `lima-vm-service`, which only records `macGuestPackage.drvPath`.
The `builder-roles-fixture` renders the Linux builder role with neutral
values, checks the mac builder public-cache policy's negative assertions, and
evaluates the portable operator packages without credentials.

The Home Base lane also runs the evaluator companion app
`nixtest-eval-tailscale-serve` after its focused `nixtest-tailscale-serve`
check build. The app's valid control and the twelve fixed invalid-exposure
diagnostics (the listener-port pilot plus the eleven migrated variants) are
one complete run; a nonzero app exit fails the lane.
`nixtest-git-clone-isolation` covers the enabled and disabled Home Manager
render of the `git-cache-clone` wrapper.

The macOS Desktop lane also runs the evaluator companion app
`nixtest-eval-hammerspoon-keybindings` after its focused
`nixtest-hammerspoon-keybindings` check build. The valid control and the six
fixed malformed-fixture diagnostics are one complete run; a nonzero app exit
fails the lane. The new contract check routes to the `aarch64-linux` row, while
the existing `hammerspoon-keybindings` Node harness (including its `luac -p`
gate) and every Lua/native suite remain in place.

`iii-packages` remains a root selector on all three systems. The supported
aarch64 systems alias the area derivation; `x86_64-darwin` evaluates the same
area assertion builder in the root pin context because the iii engine publishes
no Intel artifacts and the area intentionally declares no x86 lane. The
`boot-image-fixture` instantiates the exported `boot`/`image` modules with a
neutral kernel package and mount tag; the real guest still supplies the
stationary `nixpkgs-image` rev, the host-derived Lima tags, and the guest-only
`fabro-vm-image` selector from root. The
`fabro-service-fixture` area check instantiates the exported Fabro server
module with neutral catalog, sops, and host identity values, so its option
schema cannot hide in the root guest.

The three sandbox fixture subjects instantiate the exported
`sandbox`/`sandbox-image` modules with neutral values; `sandbox-rules-fixture`
covers the loader/keeper/reconciler units, container mounts, installed
tools, image option tree, and prewarm binding, `sandbox-loader-fixture` covers
the loader/keep/reconcile/smoke bodies and the verify subcommand contract with
faked host tools, and `sandbox-pin-fixture` covers lock-edge resolution, the
negative lock fixtures, the recursive prewarm walk graph, and the manifest
derivation. Root keeps the real-guest `fabro-sandbox-tests` (which evaluates
the actual `fabro-vm` guest subject) and `fabro-sandbox-pinned` (root
`flake.lock`), plus the guest-derived
`packages.aarch64-linux.fabro-sandbox-{image,image-digest,smoke,verify}`
selectors; the four selectors and the fixture checks use the area's shared
artifact constructors.

The area also owns the migrating Nixtest contracts over the same synthetic
subjects: `nixtest-sandbox-rules` asserts the neutral NixOS subject's units,
mounts, image tree, artifact constructors, and prewarm binding;
`nixtest-sandbox-loader` asserts the script sources, guest install block, and
archive/digest binding; and `nixtest-sandbox-pin` asserts the pure lock-edge
resolution, wrapper identity, prewarm walk, and manifest. The owner-scoped
`nixtest-eval-sandbox-pin` app evaluates the fixed wrapper negative locks
outside the sandbox so their named messages stay observable. The synthetic
area subjects never import root; the real-guest `fabro-sandbox-tests`,
`fabro-sandbox-pinned`, and verify process suite remain the root runtime gate.

## CI planning

See the [CI runner reduction handoffs](ci-linux-handoffs/README.md) for the
proposed Linux-only jobs and native-check splits.

`scripts/ci-plan.py` runs in the `dispatch` job. It collects the changed paths
once with `git diff --name-only -z --no-renames` against the PR merge base (or
`before..after` for a push) and emits `nix-mode=off|scoped|full` with a bounded
JSON plan. `scope-matrix` first validates the complete area inventory through
`scripts/flake-scope.py matrix`, then filters the validated rows and selects
root checks and dedicated lanes. A malformed manifest, missing lock, pin
mismatch, or invalid inventory fails planning even when that area would have
been filtered out.

| Event or change | Nix mode |
| --- | --- |
| Ordinary PR | scoped to direct areas, their reverse-DAG consumers, and matching root selectors |
| PR touches `flake.nix`, `flake.lock`, `flake/**`, `overlays/**`, `.github/**`, `configurations/**`, `home-manager/**`, planner policy, or an unclassified path | full |
| PR changes only `.kiro/` with a nonempty diff | off |
| Stack entry at position 3 or later, before the tip | off |
| Tip of a stack with at least four entries | full |
| Push to `main` | full, or off when the nonempty push diff is only `.kiro/` |
| Weekly schedule | off |

Labeled and unlabeled PR reruns keep the same coverage as other PR runs. The
`Override: PR Size Check` label changes only the size gate. Stack position and
size must be integers with `1 <= position <= size`; missing or invalid stack
metadata falls back to full. Before relying on the mid-stack skip, confirm the
repository's stack integration actually populates
`github.event.pull_request.stack.position` and `.size`; otherwise every
indicated stack falls through the invalid-metadata fallback and runs full.

### Adding an ownership rule

1. Add the exact live selector name to `.github/ci-root-checks.json` with an
   `owner`, a `lane`, and either `triggers` or a `reason`.
2. Use `lane: root` with `triggers` and a `system` (`aarch64-darwin` or
   `aarch64-linux`) for a scoped root build, `lane: excluded` with a `reason`
   for a deliberate filter, or a dedicated lane such as `lima-config` when a
   separate runner setup is required.
3. Add path globs to `fullTriggers` only when any change there must run the
   whole suite; keep area-local files out of that list.
4. Add or extend a regression in `tests/ci-workflow/ci.test.py`. The Darwin
   `flake-check` and Linux `flake-check-linux` jobs evaluate live names only
   for their own target and fail by name when the inventory drifts, without
   forcing unrelated derivations.

### Reading the plan summary

The Actions summary from `Plan jobs` logs the mode, reason, direct owners,
reverse-DAG dependents, selected areas, area row count, per-target root
selectors, and dedicated lanes. `scope-matrix` publishes `matrix`,
`area-checks`, `root-mode`, `root-selectors` (Darwin),
`root-selectors-linux`, `root-darwin`, `root-linux`, `lima-config`, and
`fly-shell`; the consumer jobs gate on those outputs. A valid scoped plan may
have zero area rows (for example a Fly fixture or Lima-only root edit) and may
have root selectors for only one target. `Required result` rejects a failed,
skipped, cancelled, missing, or incomplete planned job; a skipped job is
accepted only when the plan explicitly omitted it.

The Dependabot auto-merge job lives in `.github/workflows/auto-merge.yml`. It
never checks out pull request code, so it cannot publish a competing
`Required result` for the same head.

The inventory's `linuxIgnored` map names Linux outputs that are covered
elsewhere or outside the current build gate, such as the `fly-app-*` checks
built by `fly-shell` and `litellm-db-init` and `postgres-scratch`. Those names
are validated as live on Linux but are not scheduled by the Linux root job.

### Dependency hash verification

Some packages fetch a dependency closure through one fixed-output derivation
with a single declared aggregate hash: `npmDepsHash` for `buildNpmPackage` and
`vendorHash` for `buildGoModule`. A lockfile edit that leaves that hash stale
can still evaluate because Nix reuses an existing store path. Pull requests
#837 (npm lock update without a new `npmDepsHash`) and #751 (Go dependency
update without a new `vendorHash`) both merged that way and needed repairs.

`.github/ci-lockfile-hashes.json` is the reviewed mapping. Each entry names the
watched lockfile paths, the owning package, the area flake, the dependency
output (`npmDeps` or `goModules`), and the Nix file and field that hold the
hash. `scripts/ci-plan.py dispatch` selects entries from the complete changed
path list before the plan payload is bounded and publishes
`lockfile-hashes` and `lockfile-hashes-triggers` independently of `nix-mode`,
labels, or the pull request author. An uncomputable diff selects every mapped
package; an empty selection skips the job.

The `lockfile-hashes` job runs on `macos-latest` for native `aarch64-darwin`,
checks out the tested merge commit with read-only permissions, and rebuilds
only the dependency output. The build expression overrides the fixed-output
derivation's `name` with a per-run suffix so Nix cannot reuse an existing store
path; the builder, inputs, and declared hash are unchanged. A mismatch fails
the job, and `Required result` reports the triggering path, the owning Nix file
and field, and Nix's expected and obtained hash.

To refresh a hash after an intentional lockfile change:

1. Run the verifier for the affected package and keep the failing output:
   `python3 scripts/ci-plan.py verify-lockfile-hashes --packages '["pi-lens"]'
   --triggers '{"pi-lens":["flakes/pi/pkgs/pi-lens/package-lock.json"]}'
   --run-id manual`.
2. Copy the `got: sha256-...` value from Nix's fixed-output mismatch into the
   mapped `hashFile` and `hashField`.
3. Repeat the verifier until it succeeds. A `go.sum` edit that leaves the
   vendor closure unchanged keeps the same hash and passes without an update.

Not every lockfile has a separate aggregate hash. Root and area `flake.lock`
files already carry input `narHash` values and remain covered by the existing
flake pin checks. Packages built with `importNpmLock` and the registry-only
`cargoLock.lockFile` consumers in this repository have no separate aggregate
hash to refresh. A new hash-backed lockfile must be registered in
`.github/ci-lockfile-hashes.json` in the same pull request that introduces it.

The root inventory is the source of truth for both scoped and full plans.
`flake-check` builds its Darwin selector list on macOS, and
`flake-check-linux` builds its `aarch64-linux` list on `ubuntu-24.04-arm`.
The Linux job runs the same live-name inventory check for its target, so a
selector moved to Linux cannot remain silently on macOS. Pushes still run the
main-only full Darwin derivation materialization and
`nix flake check --no-build` in `flake-check`.

The scoped planner is rolled back by forcing eligible PRs back to full mode
while keeping the same `Required result` check and failure propagation. Live
Actions evidence for a Nixvim-only PR, a full-fallback PR, and a failed matrix
child is a named blocker (`ci-rollout-evidence`) until a pushed PR records it.
The observed default-branch ruleset (26275800) still lists the legacy checks
instead of `Required result`; `ci-required-result-ruleset` records that operator
step, and the ruleset must name `Required result` before the scoped gate is
relied on.

### Area execution policy

`.github/ci-area-policy.json` is the reviewed CI execution policy on top of the
area inventory. The `area.json` manifests and the full check inventory still
describe every supported system and check; the policy only controls which
standalone rows run.

- `areas.<area>.systems.<system>.run: false` omits that system's row. It
  requires a `coverage` destination or a `reason`.
- `areas.<area>.checks.<system>.<check>.run: false` removes a check from the
  row. It also requires a `coverage` destination or a `reason`. With
  `triggers`, the check stays in full plans and in scoped plans whose changed
  paths match a trigger; otherwise it is omitted and the plan summary records
  why.
- Every area, system, and check is validated against the complete inventory
  before any row is filtered. Unknown names, omitted systems without coverage,
  and rows with no scheduled checks fail planning even for unselected areas.

The SDD area keeps its `aarch64-darwin` declaration and checks, but the policy
omits the standalone Darwin row because the root `kiro-spec`,
`kiro-spec-corpus`, and `kiro-spec-wiring` checks cover the Mac package and
host/image installation.

The Fabro area keeps its Darwin declaration and checks, but the policy omits
its standalone Darwin row because the identically named root selectors cover
the legacy composed Darwin checks, `nixtest-fabro-service` Darwin routing is
deferred to `nixtest-ci-cutover`, and the `aarch64-linux` area row runs all
three suites natively.

The Fabro VM area keeps its Darwin declaration and all nine checks, but the
policy omits its standalone Darwin row because root `fabro-vm-guest-eval`
compares the real guest to the Mac host's Lima mount tags, root
`fabro-sandbox-pinned` and `fabro-sandbox-tests` cover the sandbox integration,
root `iii-packages` covers the Darwin metadata, and the `aarch64-linux` area row
runs all nine checks natively. Darwin routing for the three `nixtest-sandbox-*`
checks is deferred to `nixtest-ci-cutover`.

The LiteLLM area keeps its Darwin declaration and checks, but the policy omits
its standalone Darwin row because root `litellm-routing`,
`litellm-affinity-bridge`, and `litellm-service` cover the composed Darwin
service, while the `aarch64-linux` area row runs all five checks natively,
including the Home Manager launchd and Keychain fixture and the real Linux
package provenance check.

The Home Base area keeps its Darwin declaration and all eight selectors, but the
policy omits its standalone Darwin row because root `git-clone-isolation-host`
and `personal-tailscale-service` cover the personal-host wiring, while the
`aarch64-linux` area row runs the portable Git suite and the shell and Tailscale
render fixtures natively. Darwin routing for the expanded `nixtest-tailscale-serve`
and new `nixtest-git-clone-isolation` checks is deferred to
`nixtest-ci-cutover`.

The Nixvim area keeps its Darwin declaration and all four checks, but the
policy omits its standalone Darwin row because root `nixvim-config`,
`nixvim-integration`, `nixvim-smoke`, and `nixvim-textobjects-keymaps` test the
deployed Mac configuration, while the `aarch64-linux` area row runs the
standalone Home Manager fixture natively.

The Packages area keeps its Darwin declaration and check, but the policy omits
its standalone Darwin row because the `aarch64-linux` `overlay-metadata` check
evaluates the `aarch64-darwin` package set for the `mas` re-export identity, the
`gh-stack` 0.1.1 pin, and the `graphite-cli` fixup override without building a
Darwin closure.

The Pi area keeps its Darwin declaration and checks, but the policy omits its
standalone Darwin row because the `aarch64-linux` `pi-module-fixture` evaluates
the `aarch64-darwin` package set and asserts `csharp-ls` is absent. The module
test keeps the Linux `csharp-ls` inclusion assertion, Keychain text, and package
provenance. Darwin routing for the migrated `nixtest-module-render` check is
deferred to `nixtest-ci-cutover`, so the row stays omitted.

Mixed suites use per-check dispositions. The OpenCode area keeps its native
nono selectors on Darwin, routes the portable selectors to the `aarch64-linux`
row, and leaves the package smoke on Darwin only when an OpenCode package,
patch, Bun/codesigning path, or relevant pin changes and in full plans. An
unrelated portable edit therefore runs no OpenCode Darwin row.

The MCP area routes the portable package metadata and grep-app and ast-grep
renderers to the `aarch64-linux` row, including the `nixtest-packages` and
`nixtest-module-render` contract checks. The Darwin signer, gh-stack, and SOPS
bridge fixtures and the `nixtest-sops-bridge` check stay for changes to their
implementation, fixtures, or shared dependencies, and the GitHub server keeps
a Darwin binary proof for package, build-input, and pin changes. All native
proofs remain in full plans.

The Builders area routes `builder-roles-fixture` to the `aarch64-linux` row.
The Linux `lima-vm-fixture` keeps the platform rejection and Linux-safe
assertions. The Darwin positive launchd, YAML, and native VZ cases stay for
Lima source, fixture, and shared pin changes and full plans; the separate
non-root `lima-config` check still validates the personal host's rendered
configuration.

The SQLite backup area routes the standalone `sqlite-backup-cli` smoke to the
`aarch64-linux` row. The Darwin `sqlite-backup-tests` pipeline, launchd render,
and real Litestream smoke stay for pipeline, module, script, fixture, shared
pin, and full-plan changes. The exact Litestream derivation pin remains a
Darwin check.

The macOS desktop area routes the host-free `deskflow-render` and
`hammerspoon-keybindings` fixtures to the `aarch64-linux` row. The Hammerspoon
bundle, annotations, semantic suites, and desktop host wiring stay for native
input, fixture, shared pin, host, and full-plan changes. A keybindings-only test
edit therefore runs no desktop Darwin row.

### Known builder blockers

- `x86_64-darwin` is evaluate-only: there is no Intel builder and no
  x86_64-darwin CI lane, so those checks are never built or reported as passed.
  The `agentmemory`, `fabro`, `home-base`, `litellm`, `macos-desktop`, `mcp`,
  `nixvim`, `opencode`, `packages`, `pi`, `sdd`, and `sqlite-backup`
  manifests keep their x86_64-darwin system declarations, while `builders`,
  `fabro-vm`, and `fly` declare no x86 lane.
- On x86_64-darwin, `nix flake check --all-systems --no-build` is not a stable
  green lane: this verification pass failed evaluation for `nixvim` and
  `packages` (earlier passes also observed `macos-desktop` and `sqlite-backup`
  failures where the closure was unavailable), and the new `home-base`
  `nixtest-tailscale-serve` and `nixtest-git-clone-isolation` checks and the
  new `macos-desktop` `nixtest-hammerspoon-keybindings` check, along with the
  new `mcp` `nixtest-packages`, `nixtest-module-render`, and
  `nixtest-sops-bridge` checks, fail evaluation because the shared nixpkgs pin
  26.11 dropped x86_64-darwin. The new `agentmemory`, `fabro`, and `pi`
  Nixtest checks fail the same way. No x86 lane exists, so these are named
  blockers, never passes; re-check on Intel before relying on any x86
  evaluation result.
- `aarch64-linux` area checks require the native `ubuntu-24.04-arm` runner or a
  reachable `linux-builder`; root selector checks still have no separate native
  ARM Linux build lane. Fly's `aarch64-linux` area checks are built only on that
  native target; its aarch64-darwin deploy package and generator check run on
  the macOS root flake-check job.
- `sdd`'s standalone `aarch64-darwin` row is omitted by
  `.github/ci-area-policy.json`; the root `kiro-spec`, `kiro-spec-corpus`, and
  `kiro-spec-wiring` checks cover the Mac package and host/image installation.
  The area still declares Darwin and keeps both checks in the inventory.
- `fabro`'s standalone `aarch64-darwin` row is omitted by
  `.github/ci-area-policy.json`; the identically named root selectors cover the
  legacy composed Darwin checks, while `nixtest-fabro-service` Darwin routing is
  deferred to `nixtest-ci-cutover`; the `aarch64-linux` area row runs all three
  suites natively, including the negative Keychain reference case.
- `fabro-vm`'s standalone `aarch64-darwin` row is omitted by
  `.github/ci-area-policy.json`; root `fabro-vm-guest-eval`,
  `fabro-sandbox-pinned`, `fabro-sandbox-tests`, and `iii-packages` cover the
  real Darwin guest and sandbox integration, and the `aarch64-linux` area row
  runs all nine checks natively; the `nixtest-sandbox-*` Darwin routing is
  deferred to `nixtest-ci-cutover`.
- `litellm`'s standalone `aarch64-darwin` row is omitted by
  `.github/ci-area-policy.json`; root `litellm-routing`,
  `litellm-affinity-bridge`, and `litellm-service` cover the composed Darwin
  service, and the `aarch64-linux` area row runs all five checks natively.
- `home-base`'s standalone `aarch64-darwin` row is omitted by
  `.github/ci-area-policy.json`; root `git-clone-isolation-host` and
  `personal-tailscale-service` cover the personal-host wiring, the
  `aarch64-linux` area row runs all eight portable fixtures natively, and
  Darwin routing for the expanded `nixtest-tailscale-serve` and new
  `nixtest-git-clone-isolation` checks is deferred to `nixtest-ci-cutover`.
- `nixvim`'s standalone `aarch64-darwin` row is omitted by
  `.github/ci-area-policy.json`; root `nixvim-config`, `nixvim-integration`,
  `nixvim-smoke`, and `nixvim-textobjects-keymaps` still test the deployed Mac
  configuration, and the `aarch64-linux` area row runs all four fixtures
  natively.
- `packages`'s standalone `aarch64-darwin` row is omitted by
  `.github/ci-area-policy.json`; the `aarch64-linux` `overlay-metadata` check
  evaluates the `aarch64-darwin` package set for the `mas` re-export identity,
  the `gh-stack` pin, and the `graphite-cli` fixup override. Evaluation is not
  a Darwin binary build.
- `pi`'s standalone `aarch64-darwin` row is omitted by
  `.github/ci-area-policy.json`; the `aarch64-linux` `pi-module-fixture`
  evaluates the `aarch64-darwin` package set and asserts `csharp-ls` is absent,
  while the Linux checks keep the module render, Keychain text, and package
  provenance. Darwin routing for the migrated `nixtest-module-render` check is
  deferred to `nixtest-ci-cutover`.
- `agentmemory-opencode-matrix` is not a pass: the sandboxed check hits the
  nested evaluator/daemon limitation, and AgentMemory 0.9.29 with `iii-sdk`
  0.26.0 fails at `registerTrigger` (package drvPath identical at HEAD).
- `fly-app-deploy` is blocked in the sandboxed flake check by the
  `recursive-nix-sandbox` limitation; the native ARM Linux shell lane runs its
  runtime suites (27/27). The engine matrix keeps `native-arm-linux-runner` as a
  named blocker until that shell is exercised in CI.
- The repository-side validation pass could not reach `mac-builder` and
  initially treated native `aarch64-linux` as blocked; the operator later
  recorded the full engine/evaluator matrix as PASS on 2026-12-01 (see
  "Evaluator matrix"). The named blockers above remain specific to the
  repository-side checks, not the engine gate.

### Representative host and root consumers

The baseline inventory records the personal host
(`darwinConfigurations.Brandons-MacBook-Pro`), the Fabro guest
(`nixosConfigurations.fabro-vm`), both builders
(`darwinConfigurations.mac-builder` and `nixosConfigurations.linux-builder`),
and the Fly root selectors (`fly-app-generator`, `fly-app-image`,
`fly-app-module`, `fly-app-deploy`, `deploy-moodist`), plus the guest-derived
`fabro-vm-image` and `fabro-sandbox-*` package selectors. The Fly deploy host
and image target are distinct: `packages.aarch64-darwin.fly-app-deploy` and
`checks.aarch64-darwin.fly-app-generator` run natively, while derivation-backed
images remain `aarch64-linux` artifacts. Resolve them with:

```sh
nix eval --raw --no-write-lock-file 'path:.#darwinConfigurations.Brandons-MacBook-Pro.config.system.build.toplevel.drvPath'
nix eval --raw --no-write-lock-file 'path:.#nixosConfigurations.fabro-vm.config.system.build.toplevel.drvPath'
nix eval --raw --no-write-lock-file 'path:.#darwinConfigurations.mac-builder.config.system.build.toplevel.drvPath'
nix eval --raw --no-write-lock-file 'path:.#nixosConfigurations.linux-builder.config.system.build.toplevel.drvPath'
nix eval --raw --no-write-lock-file 'path:.#checks.aarch64-darwin.fly-app-generator.drvPath'
nix eval --raw --no-write-lock-file 'path:.#packages.aarch64-darwin.fly-app-deploy.drvPath'
nix eval --raw --no-write-lock-file 'path:.#apps.aarch64-darwin.deploy-moodist.program'
nix eval --raw --no-write-lock-file 'path:.#checks.aarch64-linux.fly-app-generator.drvPath'
nix eval --raw --no-write-lock-file 'path:.#checks.aarch64-linux.fly-app-deploy.drvPath'
nix eval --raw --no-write-lock-file 'path:.#apps.aarch64-linux.deploy-moodist.program'
nix eval --raw --no-write-lock-file 'path:.#packages.aarch64-linux.fabro-vm-image.drvPath'
```

An existing-image Fly deployment such as `deploy-moodist` needs no Linux build
on the Darwin host. Realising a derivation-backed image from a Darwin-only
runner still needs the configured ARM Linux builder (or another
`aarch64-linux` target); the guest artifacts keep the same Linux build
requirement and the native builds remain the named blockers above.

### AgentMemory matrix status

`.#checks.aarch64-darwin.agentmemory-opencode-matrix` is not a pass: the
sandboxed check hits the nested evaluator/daemon limitation, and AgentMemory
0.9.29 with `iii-sdk` 0.26.0 fails at `registerTrigger` (package drvPath
identical at HEAD). A working daemon alone would not make the matrix pass;
repairing the runtime is outside this task.

## Engine rollout

Status: activated and verified on 2026-12-01. The activation, recovery
rehearsal, daemon/client/store checks, and evaluator matrix below are
operator-provided PASS evidence; no raw logs are committed to the repository.

### Release evidence

- Official release tag <https://github.com/NixOS/nix/releases/tag/2.36.0>,
  tagged 2026-11-19 (tag commit `8890719`); newest non-prerelease official Nix
  release for this slice. Notes: <https://nix.dev/manual/nix/2.36/release-notes/rl-2.36>.
- The official installer served 2.36.0 during research
  (<https://nixos.org/nix/install>). On 2026-11-27 the download page still
  advertised 2.35.6; the page lags the tag and is not the release source.
- The pinned `nixpkgs` (`nixpkgs-26.05-darwin`) evaluates `nix` 2.34.9+1 and
  `nixpkgs-unstable` evaluates `nix` 2.34.9; neither exposes
  `nixVersions.nix_2_36`, and neither whole input is bumped.

### Pin

| Item | Value |
| --- | --- |
| Flake input | `nix-stock` (`flake = false`) |
| Source | `github:NixOS/nixpkgs/630d015caca0160317b7ec234497983429359f04` |
| Package attr | `nixVersions.nix_2_36` |
| Package name / version | `nix-2.36.0` / `2.36.0` |
| Consumer | `configurations/personal/default.nix` (`nix.package`) only |

`flake = false` keeps the source out of the common-darwin registry
(`lib.isType "flake"` filter) and `/etc/nix/path`; the evaluated registry alias
list is unchanged. `mac-builder` still evaluates `nix-2.34.9+1` and the Fabro
guest `nix-2.34.9`.

`tests/fly-app/fixture/flake.lock` carries the new edge under its `repo` input.
The targeted `nix flake lock --update-input repo` also aligned its stale `repo`
subtree pins with the root lock: every root input identity now matches the root
`flake.lock`, while the fixture's own `nixpkgs` edge is unchanged. A stock 2.36
evaluation of `.#checks.aarch64-linux.fly-app-generator` from the fixture
directory succeeds without rewriting the lock.

### Candidate build

```sh
nix build --no-link --print-out-paths \
  'github:NixOS/nixpkgs/630d015caca0160317b7ec234497983429359f04#nixVersions.nix_2_36'
```

The pinned derivation substitutes from `cache.nixos.org`; exit 0. Outputs
`/nix/store/5rklqichbwfvzjvd389xq3p6gi4wj6s9-nix-2.36.0` and `...-man`;
`.../bin/nix --version` reports `nix (Nix) 2.36.0`.

### Settings and engine comparison

```sh
nix eval --json --no-write-lock-file 'path:.#darwinConfigurations.Brandons-MacBook-Pro.config.nix.package.name'
nix eval --raw --no-write-lock-file 'path:.#darwinConfigurations.Brandons-MacBook-Pro.config.nix.package.version'
nix build --no-link 'path:.#checks.aarch64-darwin.flake-layout-baseline'
```

The evaluations return `nix-2.36.0` and `2.36.0`. The baseline check records
the live host package name/version, `packageIsLix = false`,
`packageMatchesPinnedSource = true` (host `drvPath` equals the pinned
`nixVersions.nix_2_36` derivation), the pinned source name/version/attr, and
the lock rev; it re-asserts every captured selector, alias, and Nix setting
against `tests/flake-layout/baseline.json`.

Observed: `flake-layout baseline aarch64-darwin: PASS`, `engine=10`, no
failures; `hostWiring`, selectors, CI facts, and all other pins are unchanged.
A stock 2.36 `nix flake metadata --json --no-update-lock-file
--no-write-lock-file path:.` returns effective locks identical to the stored
`flake.lock` and does not rewrite it.

### Evaluator probe

```sh
python3 tests/flake-layout/evaluator_probe.py --nix /nix/store/5rklqichbwfvzjvd389xq3p6gi4wj6s9-nix-2.36.0/bin/nix --json
```

All six cases pass (clean root/area capture, stale root/area lock, truncated
capture, tracked edit). The probe exits 2 with the named blocker
`native-arm-linux-runner`: native evidence requires the unavailable
`ubuntu-24.04-arm` shell.

### Operator activation

Completed 2026-12-01 (operator-provided PASS). The operator runs the normal
nix-darwin switch from the reviewed checkout after the gate evidence:

```sh
sudo darwin-rebuild switch --flake '/Users/brandonmcnama/repos/github.com/DWSR/nix-config#Brandons-MacBook-Pro'
```

Preserve the current generation, pre-slice source/lock, and a consistent
store/profile and daemon checkpoint first. Do not run an upstream installer and
do not delete or recreate the live store.

### Store recovery rehearsal

Performed 2026-12-01 (operator-provided PASS) on a disposable store:

1. Record `nix --version`, `nix store info --store daemon --json`,
   `sudo nix-env --list-generations -p /nix/var/nix/profiles/system`, copies of
   `/etc/nix/nix.conf`, `nix registry list`, and `flake.nix`/`flake.lock`; take
   a consistent checkpoint of the store database and profile (for example a
   filesystem snapshot of `/nix`), not a live SQLite database alone.
2. Restore the checkpoint, not a fresh store: mount the saved `/nix`
   filesystem snapshot at `$TMP/nix` (or copy the snapshot contents there),
   leaving the live `/nix` untouched. Do not initialize an empty store
   database; `--init` creates a new store and `nix copy` only copies paths, so
   neither restores the saved profile/generation state.
3. Reopen that restored store with the pre-switch (old-engine) binary, for
   example `$OLD_NIX --store "local?root=$TMP" path-info
   /nix/store/<known-good-path>` and `nix-env --list-generations -p
   "$TMP/nix/var/nix/profiles/system"`. Verify a known profile, generation,
   and store path; a matching primary schema number alone is not evidence.
   Keep the live store untouched, and if the old engine cannot reopen the
   checkpoint, restore it instead of switching or rolling back.

### Daemon and client checks

Recorded 2026-12-01 (operator-provided PASS):

```sh
nix --version
nix store info --store daemon --json
nix path-info /nix/store/<known-good-path>
nix build --no-link --impure --expr 'derivation { name = "engine-smoke"; system = builtins.currentSystem; builder = "/bin/sh"; args = [ "-c" "echo ok > $out" ]; }'
```

Client and daemon reported 2.36.0; the store read returned the existing path;
the small trusted build succeeded. Trust, substituters, build-user, sandbox,
and builder settings match the baseline capture.

### Evaluator matrix

Passes require a run with the target's own client; unavailable targets are
named blockers.

All rows are operator-provided PASS evidence recorded 2026-12-01.

| Target | Evidence | Status |
| --- | --- | --- |
| Personal Mac | Activated stock Nix 2.36.0; client/daemon, store read, small build, and probe pass | PASS (operator-provided) |
| Installed builder CLI (`mac-builder`) | Relative-input/lock probe pass with the target's own client | PASS (operator-provided) |
| Installed guest CLI (`fabro-vm`) | Relative-input/lock probe pass with the target's own client | PASS (operator-provided) |
| Fabro sandbox CLI | Prewarmed sandbox relative-graph probe pass | PASS (operator-provided) |
| CI image | CI lane ran the locked evaluation | PASS (operator-provided) |
| Native ARM Linux runner | `evaluator_probe.py` 6/6, native `aarch64-linux` | PASS (operator-provided; also reproduced on `linux-builder`) |

### Rollback

Restore the last compatible source and lock first; switch with the old engine:

```sh
git revert <engine-slice-commit>
sudo darwin-rebuild switch --flake '/Users/brandonmcnama/repos/github.com/DWSR/nix-config#Brandons-MacBook-Pro'
```

Use a generation rollback only after proving the old engine can reopen the
store (or restoring the matching checkpoint), then
`sudo darwin-rebuild --list-generations` and `sudo darwin-rebuild --rollback`.
Do not delete or recreate the live store as a migration step.
