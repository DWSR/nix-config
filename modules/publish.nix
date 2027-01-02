# Single root selector publisher. Every public selector is claimed by a named
# export origin; duplicate claims fail with the selector and both origins.
{
  config,
  inputs,
  lib,
  ...
}:
let
  inherit (builtins)
    attrNames
    concatMap
    hasAttr
    listToAttrs
    mapAttrs
    ;

  compat = import ../flake/compat.nix;
  inherit (inputs) nixpkgs;

  # Existing published systems keep their selectors; flake-parts is still
  # configured with the explicit system set in modules/default.nix.
  systems = [
    "aarch64-darwin"
    "aarch64-linux"
  ];
  forAllSystems = nixpkgs.lib.genAttrs systems;

  exports = config.repo.exports;
  origins = attrNames exports;

  named = origin: category: exports.${origin}.${category};

  mergeGlobal =
    category:
    let
      claims = listToAttrs (
        concatMap (
          origin:
          if hasAttr category exports.${origin} then
            [
              {
                name = origin;
                value = named origin category;
              }
            ]
          else
            [ ]
        ) origins
      );
    in
    compat.merge claims;

  mergePerSystem =
    category: system:
    let
      claims = listToAttrs (
        concatMap (
          origin:
          let
            value = named origin category;
          in
          if hasAttr system value then
            [
              {
                name = origin;
                value = value.${system};
              }
            ]
          else
            [ ]
        ) origins
      );
    in
    compat.merge claims;

  published = {
    checks = forAllSystems (system: mergePerSystem "checks" system);
    apps = forAllSystems (system: mergePerSystem "apps" system);
    devShells = forAllSystems (system: mergePerSystem "devShells" system);
    packages = forAllSystems (system: mergePerSystem "packages" system);
    formatter = mergeGlobal "formatter";
    overlays = mergeGlobal "overlays";
    lib = mergeGlobal "lib";
    nixosConfigurations = mergeGlobal "nixosConfigurations";
    darwinConfigurations = mergeGlobal "darwinConfigurations";
    sopsSyncConfigurations = mergeGlobal "sopsSyncConfigurations";
  };
in
{
  options.repo.publish = lib.mkOption {
    readOnly = true;
    default = published;
  };

  config = {
    flake = mapAttrs (_: value: value) published;
  };
}
