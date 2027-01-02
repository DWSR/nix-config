# Typed root contribution contracts for the dendritic layout.
#
# Feature modules contribute deferred lower-level modules keyed by class and
# declared host, and export-origin contributions keyed by output category.
# Only the publisher assigns published flake outputs or perSystem values.
{ lib, ... }:
let
  inherit (lib) mkOption types;

  featureClass = mkOption {
    type = types.attrsOf types.deferredModule;
    default = { };
    description = "Deferred lower-level modules contributed by host name.";
  };

  perSystemRaw = mkOption {
    type = types.lazyAttrsOf (types.lazyAttrsOf types.raw);
    default = { };
  };

  globalRaw = mkOption {
    type = types.lazyAttrsOf types.raw;
    default = { };
  };
in
{
  options.repo = {
    features = mkOption {
      type = types.attrsOf (
        types.submodule {
          options = {
            darwin = featureClass;
            nixos = featureClass;
            home = featureClass;
          };
        }
      );
      default = { };
      description = "Feature-owned lower-level module contributions.";
    };

    exports = mkOption {
      type = types.attrsOf (
        types.submodule {
          options = {
            checks = perSystemRaw;
            apps = perSystemRaw;
            devShells = perSystemRaw;
            packages = perSystemRaw;
            formatter = globalRaw;
            overlays = globalRaw;
            lib = globalRaw;
            nixosConfigurations = globalRaw;
            darwinConfigurations = globalRaw;
            sopsSyncConfigurations = globalRaw;
          };
        }
      );
      default = { };
      description = "Named export origins; the publisher merges and publishes these.";
    };

    publish = mkOption {
      type = types.raw;
      readOnly = true;
      description = "Merged owner-checked public selectors.";
    };
  };
}
