# Focused conformance gate for the root Nixtest contract adapter
# (spec nixtest-foundation, task 1.2; Requirements 1.1-1.4, 2.1, 4.1, 4.2).
# The driver evaluates the adapter through nested `nix eval` only, so the
# check stays offline and never starts a nested build. Darwin evaluates
# against the existing store read-only while Linux uses its ordinary store.
{
  pkgs,
  nixtest,
  system ? pkgs.stdenv.hostPlatform.system,
}:
let
  adapter = import ./lib/nixtest.nix { inherit pkgs nixtest; };
  conformanceDir = ../tests/nixtest-migration/conformance;
in
pkgs.runCommand "nixtest-conformance"
  {
    nativeBuildInputs = [
      pkgs.nix
      pkgs.python3
    ];
    NIX_BIN = "${pkgs.nix}/bin/nix";
    NIXPKGS_PATH = "${pkgs.path}";
    NIXTEST_LIB_PATH = nixtest.outPath;
    NIXTEST_SOURCE_PATH = nixtest.sourceInfo.outPath;
    ADAPTER_PATH = "${./lib/nixtest.nix}";
    RUNNER = "${adapter.mkRunner { selector = "conformance/runner"; }}";
    SYSTEM = system;
    NIX_TEST_STORE = if pkgs.stdenv.hostPlatform.isDarwin then "local?read-only=true" else "";
  }
  ''
    export HOME=$(mktemp -d)
    export NIX_CONFIG="experimental-features = nix-command flakes"
    python3 ${conformanceDir}/conformance.test.py
    touch $out
  ''
