# flake-layout checks

`baseline_check.py` compares a live selector inventory with the committed
`baseline.json`. The inventory also records the personal host's `engine` block:
stock Nix package name/version, whether it matches the pinned `nix-stock`
derivation, and the locked source rev. `evaluator_probe.py` exercises relative
flake locks with a disposable **stock Nix** evaluator, not the host's Lix.

## Compatibility merger

`compat.test.py` evaluates `flake/compat.nix` with a disposable local store and
a temporary copy of the file, so it needs no nixpkgs source, build, or network.
It proves name discovery does not force values, duplicate selectors name every
claiming origin, missing expected selectors fail by name, published re-exports
stay lazy, and `registryInputs` withholds the reserved `area-*` namespace while
keeping incumbent non-area flake inputs.

The root check composition uses `composeRoot`, which makes the incumbent
inline block the named `legacy` origin and checks it against every area origin.
A duplicate fails with the selector and both origins; root-shaped fixtures in
`compat.test.py` exercise that merge. The same suite pins the thin-root split:
`flake.nix` is at most 1,000 lines, evaluates through `flake-parts` `mkFlake`,
imports the explicit `modules/` entry, and contains no output assembly. Feature
modules contribute named export origins (`repo.exports.<origin>`) and deferred
host fragments (`repo.features.<feature>.<class>.<host>`); only
`modules/publish.nix` assigns published `flake.*` selectors through the checked
merger. Root composition does not pass `expected`: `flake-layout-baseline` is
the missing-published-output gate, so a removed root selector still fails by
name through the inventory comparison. The derivation-identity fixture proves
`reExport` and `composeRoot` select the same `drvPath` as the source set. The
`flake-layout-baseline` check runs this suite with the baseline inventory check.

```sh
python3 tests/flake-layout/compat.test.py
python3 tests/flake-layout/compat.test.py --nix "$STOCK_NIX" \
  --compat flake/compat.nix --flake modules/publish.nix --root-flake flake.nix
```

## Evaluator probe

Build or obtain stock Nix from the nixpkgs revision pinned in `flake.lock`:

```sh
REV="$(python3 -c 'import json; print(json.load(open("flake.lock"))["nodes"]["nixpkgs"]["locked"]["rev"])')"
STOCK_NIX="$(nix build --no-link --print-out-paths "github:NixOS/nixpkgs/$REV#nix")/bin/nix"
python3 tests/flake-layout/evaluator_probe.py --nix "$STOCK_NIX"
```

The probe rejects Lix and stock Nix older than 2.26. It creates a temporary
Git fixture programmatically, locks it with the supplied binary, and runs every
Nix command against a temporary store, HOME, and configuration. After the
binary is available, no network access is needed.

Cases are reported as `PASS` or `FAIL`:

- `clean-capture-root` and `clean-capture-area` compare
  `nix flake metadata --json --no-update-lock-file --no-write-lock-file`
  effective locks with the stored graphs for `path:./flakes/a` and
  `path:../b`.
- `stale-lock-root` and `stale-lock-area` require the probe to detect an
  out-of-date graph without rewriting the lock.
- `truncated-capture-rejected` addresses `path:<source>/flakes/a` and requires
  the missing sibling to fail evaluation.
- `tracked-source-edit` changes a tracked file in a clean Git checkout and
  requires the evaluated value to change without a lock rewrite.

Native evidence is separate. The pilot runner is `ubuntu-24.04-arm`
(`aarch64-linux`); its native shell must run the probe with the same stock Nix
binary. Run it there for a pass; on any other platform the report is `BLOCKED`
and exits 2 even when every evaluator case passes. A blocked run is never a
pass.

```sh
python3 tests/flake-layout/evaluator_probe.py --nix "$STOCK_NIX" --json
python3 tests/flake-layout/evaluator_probe.py --nix "$STOCK_NIX" --report probe.json
python3 tests/flake-layout/evaluator_probe.py --nix "$STOCK_NIX" --keep
```

Exit codes: `0` pass, `1` failed case, `2` blocked by a missing stock binary,
an unsupported evaluator, or an unavailable native ARM Linux runner.

Offline unit tests for the probe's pure logic and its blocker gates:

```sh
python3 tests/flake-layout/evaluator_probe.test.py
```
