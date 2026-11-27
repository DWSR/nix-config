{
  system,
  nixpkgs,
}:
let
  pkgs = import nixpkgs {
    inherit system;
    config.allowUnfree = true;
    overlays = [ (import ../overlays/hammerspoon.nix) ];
  };
  inherit (pkgs) lib;

  # The renderer tests evaluate the area-local renderer against the area's
  # fixtures. They receive the locked nixpkgs source explicitly instead of
  # resolving the root flake, so the check runs from the area tree alone.
  keybindings =
    pkgs.runCommand "hammerspoon-keybindings"
      {
        nativeBuildInputs = [
          pkgs.nix
          pkgs.nodejs
          pkgs.lua5_4
        ];
        NIXPKGS_PATH = nixpkgs.outPath;
        # The Darwin build sandbox has no daemon socket; evaluation only reads
        # the already-present store, so use Nix's read-only local store.
        MACOS_DESKTOP_NIX_STORE = if pkgs.stdenv.hostPlatform.isDarwin then "local?read-only=true" else "";
      }
      ''
        export HOME=$(mktemp -d)
        export NIX_CONFIG="experimental-features = nix-command flakes"
        cp -R ${../.} source
        chmod -R u+w source
        cd source
        node --test tests/hammerspoon-keybindings/
        touch $out
      '';

  darwinChecks = lib.optionalAttrs pkgs.stdenv.hostPlatform.isDarwin {
    hammerspoon-package = pkgs.runCommand "hammerspoon-package" { } ''
      test -x ${pkgs.hammerspoon}/Applications/Hammerspoon.app/Contents/MacOS/Hammerspoon
      test -f ${pkgs.hammerspoon}/Applications/Hammerspoon.app/Contents/Resources/docs.json
      touch $out
    '';

    hammerspoon-annotations = pkgs.runCommand "hammerspoon-annotations" { } ''
      test -s ${pkgs.hammerspoonHsAnnotations}/hs.hotkey.lua
      grep -q -- '---@class hs.hotkey' ${pkgs.hammerspoonHsAnnotations}/hs.hotkey.lua
      touch $out
    '';
  };
in
{
  hammerspoon-keybindings = keybindings;

  deskflow-render = import ../tests/deskflow/render.test.nix {
    inherit pkgs;
  };
}
// darwinChecks
