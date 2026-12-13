{
  pkgs,
  lib,
  self,
}:
let
  inventory = import ./sops-store-closure/inventory.nix { inherit lib; };

  mkHost = kind: name: config: {
    inherit kind name config;
  };

  # Every instantiated host is scanned. The red/green negative-control pair this
  # check used to build needed a Darwin host with no Home Manager users: the
  # inventory only reads `system.activationScripts.postActivation.text` for such
  # a host, because Home Manager's merged activation text legitimately carries
  # store paths. The only host of that shape was mac-builder, so the pair goes
  # with it; the scanner's ciphertext detection stays covered by the
  # `scanner_test.py` unit suite that this check runs.
  realHosts =
    lib.mapAttrsToList (name: config: mkHost "nixos" name config) self.nixosConfigurations
    ++ lib.mapAttrsToList (name: config: mkHost "darwin" name config) self.darwinConfigurations;

  realInventory = inventory.mkInventory { hosts = realHosts; };
in
pkgs.runCommand "sops-store-closure"
  {
    nativeBuildInputs = [ pkgs.python3 ];
    realInventory = pkgs.writeText "sops-store-closure-real.json" (builtins.toJSON realInventory);
  }
  ''
    cp -R ${../../tests/sops-store-closure} tests
    chmod -R u+w tests
    export PYTHONDONTWRITEBYTECODE=1
    python3 tests/scanner_test.py
    python3 tests/check.py \
      --inventory "$realInventory" \
      --expect pass
    touch "$out"
  ''
