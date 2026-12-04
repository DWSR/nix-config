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

  linuxBuilderSecretStore = ../../secrets/remote-builder.linux-builder.yaml;
  macBuilderSecretStore = ../../secrets/remote-builder.mac-builder.yaml;

  preStartWith = value: ''
    secret_file=${lib.escapeShellArg value}
    if [ ! -s "$secret_file" ]; then
      echo "fixture: required encrypted SOPS store is missing or empty at $secret_file" >&2
      exit 1
    fi
    if [ ! -s /var/lib/sops-nix/key.txt ]; then
      echo "fixture: required SOPS age key is missing at /var/lib/sops-nix/key.txt" >&2
      exit 1
    fi
  '';

  linuxBuilderRed = self.nixosConfigurations.linux-builder.extendModules {
    modules = [
      {
        systemd.services.sops-install-secrets.preStart = lib.mkForce (
          preStartWith (toString linuxBuilderSecretStore)
        );
      }
    ];
  };
  linuxBuilderGreen = self.nixosConfigurations.linux-builder.extendModules {
    modules = [
      {
        systemd.services.sops-install-secrets.preStart = lib.mkForce (
          preStartWith "${linuxBuilderSecretStore}"
        );
      }
    ];
  };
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
  nixosRedInventory = inventory.mkInventory {
    hosts = [ (mkHost "nixos" "linux-builder-toString" linuxBuilderRed) ];
  };
  nixosGreenInventory = inventory.mkInventory {
    hosts = [ (mkHost "nixos" "linux-builder-fixed" linuxBuilderGreen) ];
  };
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
    nixosRedInventory = inventoryFile "nixos-red" nixosRedInventory;
    nixosGreenInventory = inventoryFile "nixos-green" nixosGreenInventory;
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
      --inventory "$nixosRedInventory" \
      --expect fail \
      --host linux-builder-toString \
      --field systemd.services.sops-install-secrets.preStart \
      --kind ciphertext \
      --path-suffix /secrets/remote-builder.linux-builder.yaml
    python3 tests/check.py \
      --inventory "$nixosGreenInventory" \
      --expect pass
    python3 tests/check.py \
      --inventory "$darwinRedInventory" \
      --expect fail \
      --host mac-builder-without-context \
      --field system.activationScripts.postActivation.text \
      --kind ciphertext \
      --path-suffix remote-builder.mac-builder.yaml
    python3 tests/check.py \
      --inventory "$darwinGreenInventory" \
      --expect pass
    touch "$out"
  ''
