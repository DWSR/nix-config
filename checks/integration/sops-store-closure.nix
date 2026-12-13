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

  realHosts =
    lib.mapAttrsToList (name: config: mkHost "nixos" name config) self.nixosConfigurations
    ++ lib.mapAttrsToList (name: config: mkHost "darwin" name config) self.darwinConfigurations;

  macBuilderSecretStore = ../../secrets/mac-builder.yaml;

  macBuilderActivation = withContext: manifest: ''
    ${manifest}
    echo "unrelated contextual reference: ${pkgs.hello}"
    test -s ${
      if withContext then
        "${macBuilderSecretStore}"
      else
        builtins.unsafeDiscardStringContext "${macBuilderSecretStore}"
    }
  '';
  macBuilderRed = self.darwinConfigurations.mac-builder.extendModules {
    modules = [
      ({ config, ... }: {
        system.activationScripts.postActivation.text = lib.mkForce (
          macBuilderActivation false config.system.build.sops-nix-manifest
        );
      })
    ];
  };
  macBuilderGreen = self.darwinConfigurations.mac-builder.extendModules {
    modules = [
      ({ config, ... }: {
        system.activationScripts.postActivation.text = lib.mkForce (
          macBuilderActivation true config.system.build.sops-nix-manifest
        );
      })
    ];
  };
  realInventory = inventory.mkInventory { hosts = realHosts; };
  darwinRedInventory = inventory.mkInventory {
    hosts = [ (mkHost "darwin" "mac-builder-without-context" macBuilderRed) ];
  };
  darwinGreenInventory = inventory.mkInventory {
    hosts = [ (mkHost "darwin" "mac-builder-with-context" macBuilderGreen) ];
  };

  inventoryFile =
    name: value: pkgs.writeText "sops-store-closure-${name}.json" (builtins.toJSON value);
in
pkgs.runCommand "sops-store-closure"
  {
    nativeBuildInputs = [ pkgs.python3 ];
    realInventory = inventoryFile "real" realInventory;
    darwinRedInventory = inventoryFile "darwin-red" darwinRedInventory;
    darwinGreenInventory = inventoryFile "darwin-green" darwinGreenInventory;
  }
  ''
    cp -R ${../../tests/sops-store-closure} tests
    chmod -R u+w tests
    export PYTHONDONTWRITEBYTECODE=1
    python3 tests/scanner_test.py
    python3 tests/check.py \
      --inventory "$realInventory" \
      --expect pass
    python3 tests/check.py \
      --inventory "$darwinRedInventory" \
      --expect fail \
      --host mac-builder-without-context \
      --field system.activationScripts.postActivation.text \
      --kind ciphertext \
      --path-suffix mac-builder.yaml
    python3 tests/check.py \
      --inventory "$darwinGreenInventory" \
      --expect pass
    touch "$out"
  ''
