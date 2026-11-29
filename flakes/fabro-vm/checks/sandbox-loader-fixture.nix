# Loader fixture: the exported image/loader/keep/reconciler/smoke scripts and
# the shared verify constructor, driven against a neutral image fixture with
# faked host tools (no podman, Fabro API, or switched guest).
{ pkgs, nixpkgs }:
let
  fixture = import ./lib/sandbox-fixture.nix { inherit pkgs nixpkgs; };
  verify = import ./lib/sandbox-verify-fixture.nix { inherit pkgs; };
in
pkgs.runCommand "sandbox-loader-fixture"
  {
    nativeBuildInputs = [ pkgs.nodejs ];
    SANDBOX_REPORT = fixture.report;
    SANDBOX_AREA_ROOT = ../.;
    SANDBOX_VERIFY_BIN = "${verify}/bin/fabro-sandbox-verify";
  }
  ''
    cp -R ${../tests/sandbox} tests
    chmod -R u+w tests
    node --test tests/loader.test.js
    touch $out
  ''
