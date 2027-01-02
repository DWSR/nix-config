# Explicit host constructors and per-host feature selections.
#
# A host is built only from the feature groups selected for it. Selecting a
# feature that declares no contribution for that class/host fails with both
# names instead of silently omitting configuration.
{
  config,
  inputs,
  self,
  ...
}:
let
  inherit (inputs) nixpkgs;

  selections = {
    darwin = {
      "Brandons-MacBook-Pro" = [
        "host-base"
        "builders"
        "desktop"
        "agents"
        "services"
        "fabro"
      ];
      "mac-builder" = [
        "host-base"
        "builders"
        "desktop"
      ];
    };
    nixos = {
      Talos = [
        "host-base"
        "fabro"
        "services"
      ];
      hephaestus = [
        "host-base"
        "builders"
      ];
      installer = [ "host-base" ];
      "installer-aarch64" = [ "host-base" ];
      "linux-builder" = [
        "host-base"
        "builders"
      ];
      "fabro-vm" = [
        "host-base"
        "fabro"
        "services"
      ];
    };
    home = {
      "Brandons-MacBook-Pro" = [
        "host-base"
        "builders"
        "desktop"
        "agents"
        "services"
        "fabro"
      ];
    };
  };

  names = builtins.concatStringsSep ", ";

  selectedFeatures =
    class: host:
    let
      selected = selections.${class}.${host} or [ ];
      missing = builtins.filter (
        feature: !(nixpkgs.lib.hasAttrByPath [ feature class host ] config.repo.features)
      ) selected;
    in
    if missing != [ ] then
      throw "dendritic repository: selected feature(s) [ ${names missing} ] do not define ${class} contributions for host ${host}"
    else
      map (feature: config.repo.features.${feature}.${class}.${host}) selected;

  darwinFeatures = host: selectedFeatures "darwin" host;
  nixosFeatures = host: selectedFeatures "nixos" host;
  homeFeatures = host: selectedFeatures "home" host;

  username = "brandonmcnama";
in
{
  config.repo.exports.hosts = {
    nixosConfigurations = {
      Talos = nixpkgs.lib.nixosSystem {
        specialArgs = {
          inherit inputs;
          outputs = self;
        };
        modules = [ ../configurations/talos ] ++ nixosFeatures "Talos";
      };
      hephaestus = nixpkgs.lib.nixosSystem {
        specialArgs = {
          inherit inputs;
          outputs = self;
        };
        modules = [ ../configurations/hephaestus ] ++ nixosFeatures "hephaestus";
      };
      installer = nixpkgs.lib.nixosSystem {
        specialArgs = {
          inherit inputs;
          outputs = self;
        };
        modules = [
          ../configurations/installer
          { nixpkgs.hostPlatform = "x86_64-linux"; }
        ]
        ++ nixosFeatures "installer";
      };
      "installer-aarch64" = nixpkgs.lib.nixosSystem {
        specialArgs = {
          inherit inputs;
          outputs = self;
        };
        modules = [
          ../configurations/installer
          { nixpkgs.hostPlatform = "aarch64-linux"; }
        ]
        ++ nixosFeatures "installer-aarch64";
      };
    };

    darwinConfigurations = {
      "Brandons-MacBook-Pro" = inputs.darwin.lib.darwinSystem {
        specialArgs = {
          inherit inputs;
          outputs = self;
          inherit username;
          sopsNix = inputs.area-mcp.lib.sopsNix;
        };
        modules = [
          ../configurations/personal
          {
            home-manager.users.${username} = {
              imports = [
                ../configurations/personal/home-manager
              ]
              ++ homeFeatures "Brandons-MacBook-Pro";
            };
          }
        ]
        ++ darwinFeatures "Brandons-MacBook-Pro";
      };
    };

    sopsSyncConfigurations = import ../flake/sops-sync-configurations.nix {
      inherit self;
      inherit (nixpkgs) lib;
    };
  };
}
