#!/usr/bin/env bash
set -euo pipefail
if [[ "$(uname -s)" != "Linux" || "$(uname -m)" != "aarch64" ]]; then
  echo "::error::the Fly runtime lane requires native aarch64-linux"
  exit 1
fi
export FLY_APP_FIXTURE_NIXPKGS
FLY_APP_FIXTURE_NIXPKGS="$(
  nix eval --raw --impure \
    --expr '(builtins.getFlake (toString ./.)).inputs.nixpkgs.outPath'
)"
export FLY_APP_DEPLOY_SCRIPT="$PWD/flakes/fly/scripts/fly-app-deploy.nix"
export FLY_APP_PUBLISH_SCRIPT="$PWD/flakes/fly/scripts/fly-app-publish.nix"
export FLY_APP_RECONCILE_SCRIPT="$PWD/flakes/fly/scripts/fly-app-reconcile.nix"
export FLY_APP_DEPLOY_NIX="$FLY_APP_DEPLOY_SCRIPT"
export FLY_APP_PUBLISH_NIX="$FLY_APP_PUBLISH_SCRIPT"
export FLY_APP_RECONCILE_NIX="$FLY_APP_RECONCILE_SCRIPT"
nix build --no-link 'path:.?dir=flakes/fly#packages.aarch64-linux.fly-app-deploy'
# The migrated Fly Nix contract stays a Darwin root selector: the planner
# routes `nixtest-root-fly-source` to the root job, and this lane does not
# build it because the root check forces the pinned `nixtest` gitlab input,
# which nix on aarch64-linux crashes while unpacking. The contract is
# text-only, so the Darwin build covers it. Exercise the root generator and
# every real deploy-* app program, not only the stub harness, so fly-apps/
# changes cover production declarations.
nix eval --json --impure --expr '
  let
    flake = builtins.getFlake (toString ./.);
    apps = flake.apps.aarch64-linux;
  in {
    generator = flake.checks.aarch64-linux.fly-app-generator.drvPath;
    programs = builtins.map (name: (builtins.getAttr name apps).program)
      (builtins.filter (name: builtins.match "deploy-.*" name != null)
        (builtins.attrNames apps));
  }' >/dev/null
# shellcheck disable=SC2016
nix shell --impure --expr '
  let
    flake = builtins.getFlake (toString ./.);
    pkgs = import flake.inputs.nixpkgs { system = builtins.currentSystem; };
  in
  [ pkgs.nodejs pkgs.python3 ]
' --command bash -euo pipefail -c '
  # Independent suites; measured locally at ~202s serial vs ~80s concurrent
  # (node deploy is the longest single-suite wall at ~79s).
  pids=()
  node --test tests/fly-app/deploy.test.js &
  pids+=("$!")
  python3 tests/fly-app/publish.test.py &
  pids+=("$!")
  python3 tests/fly-app/reconcile.test.py &
  pids+=("$!")
  python3 tests/fly-app/deploy-credentials.test.py &
  pids+=("$!")
  python3 tests/fly-app/sops-secrets.test.py &
  pids+=("$!")
  status=0
  for pid in "${pids[@]}"; do
    wait "$pid" || status=1
  done
  exit "$status"
'
