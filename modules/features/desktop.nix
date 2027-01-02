{
  inputs,
  self,
  ...
}:
let
  inherit (inputs) nixpkgs;
  compat = import ../../flake/compat.nix;
  systems = [
    "aarch64-darwin"
    "aarch64-linux"
  ];
  forAllSystems = nixpkgs.lib.genAttrs systems;
  pkgsFor =
    system:
    import nixpkgs {
      inherit system;
      config.allowUnfree = true;
      overlays = [
        self.overlays.unstable-packages
        self.overlays.custom-packages
      ];
    };
in
{
  config.repo.exports.desktop = {
    checks = forAllSystems (
      system:
      let
        pkgs = pkgsFor system;
        desktopIntegration = import ../../checks/integration/desktop.nix {
          inherit pkgs;
          renderHammerspoon = inputs.area-macos-desktop.lib.renderHammerspoon {
            inherit (pkgs) lib;
          };
        };
        deskflowIntegration = import ../../checks/integration/deskflow.nix {
          inherit pkgs;
        };
        nixvimTests =
          if system == "aarch64-darwin" then
            let
              hmConfig = self.darwinConfigurations."Brandons-MacBook-Pro".config.home-manager.users.brandonmcnama;
              nvimPackage = hmConfig.programs.nixvim.build.package;
              testDir = ../../flakes/nixvim/tests;
            in
            {
              # Tier 1: Smoke test — does nvim start without errors?
              nixvim-smoke = hmConfig.programs.nixvim.build.test;

              # Nix-level regression guard for the nvim-treesitter-textobjects
              # main-branch migration. A runtime keymap-existence test is not
              # viable here — this config's `programs.nixvim.keymaps` do not
              # register under `nvim --headless` — so assert at eval time that
              # the textobject keymaps are declared in `programs.nixvim.keymaps`
              # on both hosts. A regression to the inert
              # `plugins.treesitter-textobjects.settings.{select,move}` form
              # drops these entries (they land on a different option) and fails
              # this check.
              nixvim-textobjects-keymaps =
                let
                  expectedKeys = [
                    "af"
                    "if"
                    "ac"
                    "ic"
                    "aa"
                    "ia"
                    "]m"
                    "]]"
                    "[m"
                    "[["
                  ];
                  checkHost =
                    hostName:
                    let
                      keymaps =
                        self.darwinConfigurations.${hostName}.config.home-manager.users.brandonmcnama.programs.nixvim.keymaps;
                      missing = builtins.filter (key: !(builtins.any (k: (k.key or null) == key) keymaps)) expectedKeys;
                    in
                    pkgs.lib.assertMsg (missing == [ ])
                      "treesitter-textobjects keymaps missing from programs.nixvim.keymaps on ${hostName}: ${pkgs.lib.concatStringsSep " " missing}. The main-branch keymap API regressed (likely back to the inert plugins.treesitter-textobjects.settings.{select,move} form).";
                in
                assert checkHost "Brandons-MacBook-Pro";
                pkgs.runCommand "nixvim-textobjects-keymaps" { } ''
                  printf 'treesitter-textobjects keymaps declared on the personal host\n' > $out
                '';

              # Tier 2: Config assertions — plugins, keybindings, settings, LSP config
              nixvim-config =
                pkgs.runCommand "nixvim-config"
                  {
                    nativeBuildInputs = [ nvimPackage ];
                  }
                  ''
                    export HOME=$(mktemp -d)
                    nvim --headless -c "luafile ${testDir}/run-tier2.lua" 2>&1
                    touch $out
                  '';

              # Tier 3: Integration tests — LSP attachment, format-on-save, diagnostics
              nixvim-integration =
                pkgs.runCommand "nixvim-integration"
                  {
                    nativeBuildInputs = [
                      nvimPackage
                      pkgs.git
                      pkgs.nixd
                      pkgs.lua-language-server
                      pkgs.bash-language-server
                      pkgs.nixfmt
                      pkgs.shfmt
                      pkgs.stylua
                    ];
                  }
                  ''
                    export HOME=$(mktemp -d)
                    mkdir -p $HOME/test && cd $HOME/test
                    git init -q
                    git config user.email "test@test.com"
                    git config user.name "test"
                    cp -r ${testDir}/fixtures/* .
                    git add . && git commit -q -m "init"
                    nvim --headless -c "luafile ${testDir}/run-tier3.lua" 2>&1
                    touch $out
                  '';
            }
          else
            { };
        hammerspoonChecks = pkgs.lib.optionalAttrs (system == "aarch64-darwin") (
          let
            mkSemanticCheck = inputs.area-macos-desktop.lib.mkHammerspoonSemanticCheck {
              inherit pkgs;
              inherit (pkgs) lib;
            };
            areaChecks = inputs.area-macos-desktop.checks.${system};
            deskflowProcessSnapshot = inputs.area-macos-desktop.lib.mkDeskflowProcessSnapshot pkgs;
            timezoneMenubarTimezones = [
              {
                label = "Toronto";
                timeZone = "America/Toronto";
              }
              {
                label = "UTC";
                timeZone = "Etc/UTC";
              }
              {
                label = "Vancouver";
                timeZone = "America/Vancouver";
              }
            ];
            renderDeskflowWatchdog = inputs.area-macos-desktop.lib.renderDeskflowWatchdog {
              trustedSnapshotHelper = deskflowProcessSnapshot;
            };
            watchdogIntegration = import ../../checks/integration/watchdog.nix {
              inherit pkgs;
            };
          in
          {
            # The fixture-only suites moved to the area; these published
            # names alias the area checks in the root pin context and keep
            # their original aarch64-darwin gate.
            inherit (areaChecks)
              hammerspoon-package
              hammerspoon-deskflow-watchdog-tests
              hammerspoon-deskflow-watchdog-render
              hammerspoon-deskflow-watchdog-semantic
              hammerspoon-config-semantic
              hammerspoon-config-semantic-rejects-bogus
              hammerspoon-caffeinate-semantic
              hammerspoon-brightness-ac-semantic
              hammerspoon-timezone-menubar-tests
              hammerspoon-timezone-menubar-semantic
              ;

            # Live mic-mute semantic check — design "Components and Interfaces →
            # Verification → #### Verification" `hammerspoon-mic-mute-semantic`
            # bullet. Feeds the personal host `home.hammerspoon` cfg (now
            # carrying the ⌃⌘⇧F12 binding + the mic-mute.lua extraConfig) through
            # the framework's real `mkSemanticCheck` gate. Building it proves the
            # mic-mute Lua references only existing `hs` symbols (Req 6.1);
            # aarch64-gated and host-free, with no Hammerspoon install, run, or
            # Accessibility grant (Req 6.3). The fixture-only checks live in
            # the area.
            hammerspoon-mic-mute-semantic = mkSemanticCheck {
              inherit
                (self.darwinConfigurations."Brandons-MacBook-Pro".config.home-manager.users.brandonmcnama.home.hammerspoon
                )
                keybindings
                extraConfig
                reloadOnConfigChange
                ;
            };

            # Hammerspoon base and consumer host assertions live in the root
            # integration helper; the real personal host declaration is the
            # explicit subject and the selectors keep their aarch64-darwin
            # gate.
            hammerspoon-host-wiring = desktopIntegration.mkHammerspoonHostWiring {
              hostName = "Brandons-MacBook-Pro";
              personalHost = self.darwinConfigurations."Brandons-MacBook-Pro".config;
            };

            hammerspoon-mic-mute-wiring = desktopIntegration.mkHammerspoonMicMuteWiring {
              hostName = "Brandons-MacBook-Pro";
              personalHost = self.darwinConfigurations."Brandons-MacBook-Pro".config;
            };

            hammerspoon-caffeinate-wiring = desktopIntegration.mkHammerspoonCaffeinateWiring {
              hostName = "Brandons-MacBook-Pro";
              personalHost = self.darwinConfigurations."Brandons-MacBook-Pro".config;
            };

            hammerspoon-timezone-menubar-wiring = desktopIntegration.mkHammerspoonTimezoneMenubarWiring {
              hostName = "Brandons-MacBook-Pro";
              personalHost = self.darwinConfigurations."Brandons-MacBook-Pro".config;
              expectedTimezones = timezoneMenubarTimezones;
            };

            hammerspoon-deskflow-watchdog-wiring = watchdogIntegration.mkHammerspoonDeskflowWatchdogWiring {
              definitionSource = inputs.area-macos-desktop.homeManagerModules.hammerspoon-deskflow-watchdog;
              inherit
                deskflowProcessSnapshot
                renderDeskflowWatchdog
                self
                ;
            };
          }
        );
        deskflowChecks = pkgs.lib.optionalAttrs (system == "aarch64-darwin") {
          deskflow-render = inputs.area-macos-desktop.checks.${system}.deskflow-render;

          deskflow-host-wiring = deskflowIntegration.mkDeskflowHostWiring {
            hostName = "Brandons-MacBook-Pro";
            personalHost =
              (self.darwinConfigurations."Brandons-MacBook-Pro".extendModules {
                modules = [
                  {
                    home-manager.users.brandonmcnama.home.deskflow.enable = pkgs.lib.mkForce true;
                  }
                ];
              }).config;
            expectedRole = "server";
          };
        };
      in
      nixvimTests
      // hammerspoonChecks
      // deskflowChecks
      // (compat.reExport {
        origin = "macos-desktop";
        names = [ "hammerspoon-keybindings" ];
        source = inputs.area-macos-desktop.checks.${system};
      })
    );
  };

  config.repo.features.desktop = {
    darwin."Brandons-MacBook-Pro" = { };
    darwin."mac-builder" = {
      imports = [
        inputs.area-audiomxd-governor.darwinModules.default
      ];
    };
    home."Brandons-MacBook-Pro" = {
      imports = [
        inputs.area-macos-desktop.homeManagerModules.deskflow
        inputs.area-macos-desktop.homeManagerModules.hammerspoon
        inputs.area-macos-desktop.homeManagerModules.hammerspoon-brightness-ac
        inputs.area-macos-desktop.homeManagerModules.hammerspoon-caffeinate
        inputs.area-macos-desktop.homeManagerModules.hammerspoon-deskflow-watchdog
        inputs.area-macos-desktop.homeManagerModules.hammerspoon-mic-mute
        inputs.area-macos-desktop.homeManagerModules.hammerspoon-timezone-menubar
        inputs.area-nixvim.homeManagerModules.nixvim
        inputs.area-rex.homeManagerModules.default
        ../../home-manager/common/ghostty.nix
      ];

      home.hammerspoon = {
        enable = true;
        maximizeBrightnessOnAc.enable = true;
        timezoneMenubar = {
          enable = true;
          timezones = [
            {
              label = "Toronto";
              timeZone = "America/Toronto";
            }
            {
              label = "UTC";
              timeZone = "Etc/UTC";
            }
            {
              label = "Vancouver";
              timeZone = "America/Vancouver";
            }
          ];
        };
      };

      programs.rex = {
        enable = true;
        app.enable = true;
      };
    };
  };
}
