{
  description = "Hammerspoon packaging, keybinding and Deskflow renderers, and the macOS desktop modules";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/57f1c8965649ce5bcac5118a0d2e41f1fbdc56e5";
  };

  outputs =
    { nixpkgs, ... }:
    let
      systems = [
        "aarch64-darwin"
        "x86_64-darwin"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;

      overlays.hammerspoon = import ./overlays/hammerspoon.nix;
    in
    {
      inherit overlays;

      homeManagerModules = {
        deskflow = ./modules/deskflow;
        hammerspoon = ./modules/hammerspoon-keybindings;
      };

      lib = {
        deskflowFixtures = ./tests/deskflow/fixtures.nix;
        hammerspoonFixtures = ./tests/hammerspoon-keybindings/fixtures.nix;
        mkHammerspoonSemanticCheck = import ./modules/hammerspoon-keybindings/semantic-check.nix;
        renderDeskflow = import ./modules/deskflow/render.nix;
        renderHammerspoon = import ./modules/hammerspoon-keybindings/render.nix;
      };

      packages = forAllSystems (
        system:
        let
          pkgs = import nixpkgs {
            inherit system;
            config.allowUnfree = true;
            overlays = [ overlays.hammerspoon ];
          };
        in
        {
          inherit (pkgs) hammerspoon hammerspoonHsAnnotations;
        }
      );

      checks = forAllSystems (
        system:
        import ./checks/default.nix {
          inherit system nixpkgs;
        }
      );
    };
}
