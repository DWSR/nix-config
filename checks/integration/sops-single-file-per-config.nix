{
  pkgs,
  lib,
  self,
}:
let
  mkHost = kind: name: system: {
    inherit kind name;
    inherit (system) config;
  };

  hosts =
    lib.mapAttrsToList (name: system: mkHost "nixos" name system) self.nixosConfigurations
    ++ lib.mapAttrsToList (name: system: mkHost "darwin" name system) self.darwinConfigurations;

  filesFor =
    config:
    let
      sops = config.sops or { };
      secrets = sops.secrets or { };
      references = [
        (sops.defaultSopsFile or null)
      ]
      ++ lib.mapAttrsToList (_: secret: secret.sopsFile or null) secrets;
    in
    lib.unique (
      map (file: builtins.baseNameOf (toString file)) (lib.filter (file: file != null) references)
    );

  inventory = map (host: {
    inherit (host) kind name;
    files = filesFor host.config;
  }) hosts;
  multipleFiles = lib.filter (host: builtins.length host.files > 1) inventory;
  formatHost = host: "${host.kind}.${host.name}: ${lib.concatStringsSep ", " host.files}";

  fixtureFiles = filesFor {
    sops.defaultSopsFile = ../../secrets/Brandons-MacBook-Pro.yaml;
    sops.secrets.second-file.sopsFile = builtins.toFile "sops-single-file-second.yaml" "";
  };
in
assert lib.assertMsg (multipleFiles == [ ]) (
  "sops-single-file-per-config: configurations may reference at most one SOPS file: "
  + lib.concatStringsSep "; " (map formatHost multipleFiles)
);
assert lib.assertMsg (
  builtins.length fixtureFiles == 2
) "sops-single-file-per-config: the second-file fixture must be detected";
pkgs.runCommand "sops-single-file-per-config" { } ''
  touch "$out"
''
