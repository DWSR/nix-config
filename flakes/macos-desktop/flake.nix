{
  description = "Hammerspoon packaging, keybinding and Deskflow renderers, and the macOS desktop modules";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-26.11";
    home-manager = {
      url = "github:nix-community/home-manager/release-26.11";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # Test-only Nixtest runner source (spec nixtest-area-contracts, task 2.5).
    # Keep this standalone pin at the same immutable revision and `dir=lib`
    # as the root pin; the composed root edge follows the root `nixtest`.
    nixtest.url = "gitlab:TECHNOFAB/nixtest/c4ab29d7964ac1fabca4960aad12fe8c71242077?dir=lib";
    # Shared Nixtest evaluator harness (flakes/nixtest-support). Local input so
    # the area stays evaluable without the root repository.
    nixtest-support = {
      url = "path:../nixtest-support";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      nixpkgs,
      home-manager,
      nixtest,
      nixtest-support,
      ...
    }:
    let
      systems = [
        "aarch64-darwin"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;

      overlays.hammerspoon = import ./overlays/hammerspoon.nix;

      evaluatorApps = forAllSystems (
        system:
        let
          pkgs = import nixpkgs { inherit system; };
        in
        {
          nixtest-eval-hammerspoon-keybindings = {
            type = "app";
            program = "${import ./scripts/nixtest-eval-hammerspoon-keybindings.nix {
              inherit pkgs nixpkgs;
              areaRoot = ./.;
              companionPackage = nixtest-support.packages.${system}.nixtest-companion;
            }}";
          };
        }
      );
    in
    {
      inherit overlays;

      apps = evaluatorApps;

      homeManagerModules = {
        deskflow = ./modules/deskflow;
        hammerspoon = ./modules/hammerspoon-keybindings;
        hammerspoon-brightness-ac = ./modules/hammerspoon-brightness-ac;
        hammerspoon-caffeinate = ./modules/hammerspoon-caffeinate;
        hammerspoon-deskflow-watchdog = ./modules/hammerspoon-deskflow-watchdog;
        hammerspoon-mic-mute = ./modules/hammerspoon-mic-mute;
        hammerspoon-timezone-menubar = ./modules/hammerspoon-timezone-menubar;
      };

      lib = {
        deskflowFixtures = ./tests/deskflow/fixtures.nix;
        hammerspoonFixtures = ./tests/hammerspoon-keybindings/fixtures.nix;
        mkDeskflowProcessSnapshot =
          pkgs: pkgs.callPackage ./modules/hammerspoon-deskflow-watchdog/process-snapshot.nix { };
        mkHammerspoonSemanticCheck = import ./modules/hammerspoon-keybindings/semantic-check.nix;
        renderDeskflow = import ./modules/deskflow/render.nix;
        renderDeskflowWatchdog = import ./modules/hammerspoon-deskflow-watchdog/render.nix;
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
        let
          pkgs = import nixpkgs { inherit system; };
        in
        import ./checks/default.nix {
          inherit system nixpkgs home-manager;
        }
        // {
          nixtest-hammerspoon-keybindings = import ./checks/nixtest-hammerspoon-keybindings.nix {
            inherit
              pkgs
              nixpkgs
              nixtest
              nixtest-support
              ;
          };
        }
      );
    };
}
