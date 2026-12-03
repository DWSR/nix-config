# Native check: reject direct SOPS-path references in evaluated NixOS units.
#
# The real `nixosConfigurations` and a small evaluated fixture are projected
# to the metadata-only inventory first; this derivation only runs the Python
# scanner, its fixture tests, and the exact baseline comparison. No credential
# path, generated script, unit derivation, or runtime config is dereferenced
# while building the check.
{
  pkgs,
  lib,
  nixpkgs,
  nixosConfigurations,
  sopsModule,
  fixtureSystem ? "aarch64-linux",
}:
let
  inventory = import ./inventory.nix { inherit lib; } nixosConfigurations;

  fixture = nixpkgs.lib.nixosSystem {
    system = fixtureSystem;
    modules = [
      sopsModule
      ../../../tests/systemd-credentials/fixture
    ];
  };

  fixtureInventory = import ./inventory.nix { inherit lib; } {
    inherit fixture;
  };
in
pkgs.runCommand "no-direct-sops-unit-paths"
  {
    nativeBuildInputs = [ pkgs.python3 ];
    realInventory = pkgs.writeText "systemd-credentials-inventory.json" (builtins.toJSON inventory);
    fixtureInventoryJson = pkgs.writeText "systemd-credentials-fixture-inventory.json" (
      builtins.toJSON fixtureInventory
    );
  }
  ''
    cp -R ${../../../tests/systemd-credentials} tests
    chmod -R u+w tests
    export PYTHONDONTWRITEBYTECODE=1
    python3 tests/scanner_test.py
    python3 tests/check.py \
      --inventory "$realInventory" \
      --baseline tests/baseline.json
    python3 tests/check.py \
      --inventory "$fixtureInventoryJson" \
      --baseline tests/fixtures/evaluated-baseline.json
    touch "$out"
  ''
