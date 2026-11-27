# flake-layout checks

`baseline_check.py` compares a live selector inventory with the committed
`baseline.json`. The inventory also records the personal host's `engine` block:
stock Nix package name/version, whether it matches the pinned `nix-stock`
derivation, and the locked source rev. `evaluator_probe.py` exercises relative
flake locks with a disposable **stock Nix** evaluator, not the host's Lix.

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
