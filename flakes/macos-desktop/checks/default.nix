{
  system,
  nixpkgs,
  home-manager,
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

  # The fixture-only Hammerspoon suites run with the area's local fixtures and
  # keep their original aarch64-darwin gate. Root delegates to these checks;
  # the real-host semantic/wiring selectors stay at root.
  fixtureChecks = lib.optionalAttrs (system == "aarch64-darwin") (
    let
      hsFixtures = import ../tests/hammerspoon-keybindings/fixtures.nix;
      mkSemanticCheck = import ../modules/hammerspoon-keybindings/semantic-check.nix {
        inherit pkgs lib;
      };
      renderHammerspoon = import ../modules/hammerspoon-keybindings/render.nix {
        inherit lib;
      };
      deskflowProcessSnapshot =
        pkgs.callPackage ../modules/hammerspoon-deskflow-watchdog/process-snapshot.nix
          { };
      deskflowWatchdogRenderTest = import ../tests/hammerspoon-deskflow-watchdog/render.test.nix {
        inherit pkgs;
      };
      deskflowWatchdogModuleTest = import ../tests/hammerspoon-deskflow-watchdog/module.test.nix {
        inherit pkgs home-manager;
      };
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
      timezoneMenubarContribution = import ../modules/hammerspoon-timezone-menubar/render.nix timezoneMenubarTimezones;
      timezoneMenubarRenderTest = import ../tests/hammerspoon-timezone-menubar/render.test.nix {
        inherit pkgs;
      };
      timezoneMenubarModuleTest = import ../tests/hammerspoon-timezone-menubar/module.test.nix {
        inherit pkgs home-manager;
      };
      renderDeskflowWatchdog = import ../modules/hammerspoon-deskflow-watchdog/render.nix {
        trustedSnapshotHelper = deskflowProcessSnapshot;
      };
      deskflowWatchdogServerContribution = renderDeskflowWatchdog {
        role = "server";
        snapshotCommand = "${deskflowProcessSnapshot}/bin/deskflow-process-snapshot";
      };
      deskflowWatchdogSemanticConfig = {
        keybindings = [ ];
        extraConfig = deskflowWatchdogServerContribution;
        reloadOnConfigChange = true;
      };
      deskflowWatchdogSemantic = mkSemanticCheck deskflowWatchdogSemanticConfig;
      deskflowWatchdogBogusApi = "deskflowWatchdogBogusApi";
      deskflowWatchdogBogusInit = pkgs.writeText "hammerspoon-deskflow-watchdog-bogus.lua" (
        renderHammerspoon (
          deskflowWatchdogSemanticConfig
          // {
            extraConfig = deskflowWatchdogServerContribution + ''
              hs.${deskflowWatchdogBogusApi}.start()
            '';
          }
        )
      );
      # The negative check re-runs the SAME lua-language-server gate as
      # mkSemanticCheck on the bogus fixture. semantic-check.nix keeps its
      # `.luarc.json` internal, so the keys are mirrored here: annotations
      # as workspace.library, `hs` deliberately NOT a declared global (so
      # member-checking stays on), undefined-field/global forced to Error,
      # checkThirdParty=false to stay offline.
      bogusInit = pkgs.writeText "hammerspoon-init-bogus.lua" (renderHammerspoon hsFixtures.bogus);
      negativeLuarc = pkgs.writeText "hammerspoon-luarc-negative.json" (
        builtins.toJSON {
          runtime.version = "Lua 5.4";
          workspace = {
            library = [ "${pkgs.hammerspoonHsAnnotations}" ];
            checkThirdParty = false;
          };
          diagnostics.severity = {
            "undefined-field" = "Error";
            "undefined-global" = "Error";
          };
        }
      );
    in
    {
      hammerspoon-deskflow-watchdog-tests =
        pkgs.runCommand "hammerspoon-deskflow-watchdog-tests"
          {
            nativeBuildInputs = [ pkgs.lua5_4 ];
            processSnapshot = deskflowProcessSnapshot;
          }
          ''
            test -x "$processSnapshot/bin/deskflow-process-snapshot"
            lua ${../.}/tests/hammerspoon-deskflow-watchdog/fixtures.test.lua
            lua ${../.}/tests/hammerspoon-deskflow-watchdog/model.test.lua
            lua ${../.}/tests/hammerspoon-deskflow-watchdog/fake-hs.test.lua
            lua ${../.}/tests/hammerspoon-deskflow-watchdog/runtime.test.lua
            touch "$out"
          '';

      hammerspoon-deskflow-watchdog-render =
        pkgs.runCommand "hammerspoon-deskflow-watchdog-render"
          {
            moduleTest = deskflowWatchdogModuleTest;
            renderTest = deskflowWatchdogRenderTest;
          }
          ''
            test -e "$moduleTest"
            test -e "$renderTest"
            touch "$out"
          '';

      hammerspoon-deskflow-watchdog-semantic =
        pkgs.runCommand "hammerspoon-deskflow-watchdog-semantic"
          {
            nativeBuildInputs = [ pkgs.lua-language-server ];
            positiveSemantic = deskflowWatchdogSemantic;
          }
          ''
            set -eu

            test -e "$positiveSemantic"

            export HOME="$(mktemp -d)"
            export XDG_CACHE_HOME="$(mktemp -d)"

            work="$(mktemp -d)"
            mkdir -p "$work/ws" "$work/log" "$work/meta"
            cp ${deskflowWatchdogBogusInit} "$work/ws/init.lua"
            cp ${negativeLuarc} "$work/ws/.luarc.json"

            status=0
            diagnostics="$(lua-language-server --check "$work/ws" \
              --configpath "$work/ws/.luarc.json" \
              --logpath "$work/log" \
              --metapath "$work/meta" \
              --checklevel=Error 2>&1)" || status=$?

            printf '%s\n' "$diagnostics"

            if [ "$status" -eq 0 ]; then
              echo "Deskflow watchdog semantic negative check FAILED: lua-language-server accepted hs.${deskflowWatchdogBogusApi}." >&2
              exit 1
            fi

            if ! printf '%s' "$diagnostics" | grep -qF 'Undefined field `${deskflowWatchdogBogusApi}`.' \
              || ! printf '%s' "$diagnostics" | grep -qF '(undefined-field)'; then
              echo "Deskflow watchdog semantic negative check FAILED: expected undefined-field diagnostic for '${deskflowWatchdogBogusApi}':" >&2
              printf '%s\n' "$diagnostics" >&2
              exit 1
            fi

            touch "$out"
          '';

      hammerspoon-config-semantic = mkSemanticCheck hsFixtures.validMulti;

      hammerspoon-config-semantic-rejects-bogus =
        pkgs.runCommand "hammerspoon-config-semantic-rejects-bogus"
          {
            nativeBuildInputs = [ pkgs.lua-language-server ];
          }
          ''
            set -eu

            # Redirect every writable path LuaLS touches into build-temp:
            # the store install dir is read-only. mktemp honours $TMPDIR,
            # so no /tmp literal is used (mirrors semantic-check.nix).
            export HOME="$(mktemp -d)"
            export XDG_CACHE_HOME="$(mktemp -d)"

            work="$(mktemp -d)"
            mkdir -p "$work/ws" "$work/log" "$work/meta"
            cp ${bogusInit} "$work/ws/init.lua"
            cp ${negativeLuarc} "$work/ws/.luarc.json"

            # Same invocation the gate uses; capture its exit + output
            # instead of letting a non-zero exit abort the build.
            status=0
            diagnostics="$(lua-language-server --check "$work/ws" \
              --configpath "$work/ws/.luarc.json" \
              --logpath "$work/log" \
              --metapath "$work/meta" \
              --checklevel=Error 2>&1)" || status=$?

            printf '%s\n' "$diagnostics"

            if [ "$status" -eq 0 ]; then
              echo "NEGATIVE semantic check FAILED: lua-language-server accepted the nonexistent hs symbol (exit 0); the bogus fixture was NOT rejected." >&2
              exit 1
            fi

            if ! printf '%s' "$diagnostics" | grep -qF 'bogusModule'; then
              echo "NEGATIVE semantic check FAILED: bogus fixture rejected (exit $status) but the diagnostic did not name 'bogusModule':" >&2
              printf '%s\n' "$diagnostics" >&2
              exit 1
            fi

            echo "NEGATIVE semantic check PASSED: nonexistent hs symbol rejected (exit $status; undefined-field naming bogusModule)."
            touch "$out"
          '';

      hammerspoon-caffeinate-semantic = mkSemanticCheck {
        keybindings = [ ];
        extraConfig = builtins.readFile ../modules/hammerspoon-caffeinate/caffeinate.lua;
        reloadOnConfigChange = true;
      };

      hammerspoon-brightness-ac-semantic = mkSemanticCheck {
        keybindings = [ ];
        extraConfig = builtins.readFile ../modules/hammerspoon-brightness-ac/brightness-ac.lua;
        reloadOnConfigChange = true;
      };

      hammerspoon-timezone-menubar-tests =
        pkgs.runCommand "hammerspoon-timezone-menubar-tests"
          {
            moduleTest = timezoneMenubarModuleTest;
            renderTest = timezoneMenubarRenderTest;
          }
          ''
            test -e "$moduleTest"
            test -e "$renderTest"
            touch "$out"
          '';

      hammerspoon-timezone-menubar-semantic = mkSemanticCheck {
        keybindings = [ ];
        extraConfig = timezoneMenubarContribution;
        reloadOnConfigChange = true;
      };
    }
  );
in
{
  hammerspoon-keybindings = keybindings;

  deskflow-render = import ../tests/deskflow/render.test.nix {
    inherit pkgs;
  };
}
// darwinChecks
// fixtureChecks
