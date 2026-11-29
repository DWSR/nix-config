# Rules fixture: the exported sandbox module's units, container mounts,
# installed tools, image option tree, and shared artifact constructors,
# instantiated with neutral values (no VM host, secrets, or credentials).
{ pkgs, nixpkgs }:
let
  fixture = import ./lib/sandbox-fixture.nix { inherit pkgs nixpkgs; };
in
pkgs.runCommand "sandbox-rules-fixture"
  {
    nativeBuildInputs = [ pkgs.nodejs ];
    SANDBOX_REPORT = fixture.report;
    SANDBOX_AREA_ROOT = ../.;
  }
  ''
    cp -R ${../tests/sandbox} tests
    chmod -R u+w tests
    node --test tests/rules.test.js
    touch $out
  ''
