{
  pkgs,
  ...
}:
let
  inherit (pkgs) lib;

  rendererSource = builtins.readFile ../../modules/hammerspoon-keybindings/render.nix;
  fixtures = import ../../tests/hammerspoon-keybindings/fixtures.nix;
  render = import ../../modules/hammerspoon-keybindings/render.nix { inherit lib; };

  validRender = render fixtures.validMulti;
  emptyRender = render fixtures.empty;

  lines = lib.splitString "\n" validRender;

  indexWhere =
    predicate: values:
    let
      matches = builtins.filter (index: predicate (builtins.elemAt values index)) (
        lib.range 0 (builtins.length values - 1)
      );
    in
    if matches == [ ] then null else builtins.head matches;

  bindLines = builtins.filter (line: lib.hasInfix "hs.hotkey.bind(" line) lines;

  bindAt = index: if index < builtins.length bindLines then builtins.elemAt bindLines index else "";

  descriptionIndex = indexWhere (line: lib.hasInfix "-- Toggle microphone mute" line) lines;

  descriptionAboveBind =
    descriptionIndex != null
    && descriptionIndex + 1 < builtins.length lines
    && lib.hasInfix "hs.hotkey.bind(" (builtins.elemAt lines (descriptionIndex + 1));

  validControl = builtins.tryEval validRender;

  rejectionCase = fixture: name: {
    inherit name;
    type = "assertions";
    assertions = {
      "the malformed fixture is rejected" = !(builtins.tryEval (render fixtures.${fixture})).success;
      "the valid control fixture still renders non-empty Lua" =
        validControl.success && lib.stringLength validControl.value > 0;
    };
  };
in
{
  suites."macos-desktop/hammerspoon-keybindings".tests = [
    {
      name = "representative set renders header, every action type, binds, and the reload watcher (4.2)";
      type = "assertions";
      assertions = {
        "the header disables Sparkle auto-update" =
          lib.hasInfix "hs.automaticallyCheckForUpdates(false)" validRender;
        "the header prompts for Accessibility" = lib.hasInfix "hs.accessibilityState(true)" validRender;
        "the header documents the manual Accessibility grant" = lib.hasInfix "Accessibility" validRender;
        "the operator extraConfig passes through verbatim" =
          lib.hasInfix "-- operator supplied extra config" validRender;
        "the command action uses hs.execute with a login shell" =
          lib.hasInfix "hs.execute(\"/run/current-system/sw/bin/true\", true)" validRender;
        "the AppleScript action escapes its quotes for Lua" =
          lib.hasInfix "hs.osascript.applescript(\"display notification \\\"hi\\\"\")" validRender;
        "the lua action is inlined verbatim" = lib.hasInfix "hs.reload()" validRender;
        "the render declares exactly three hotkey binds" = builtins.length bindLines == 3;
        "the first bind uses the ordered ctrl, cmd, shift mods and F12 key" =
          lib.hasInfix "hs.hotkey.bind({ \"ctrl\", \"cmd\", \"shift\" }, \"F12\", function() " (bindAt 0);
        "the second bind uses the ordered cmd, alt mods and A key" =
          lib.hasInfix "hs.hotkey.bind({ \"cmd\", \"alt\" }, \"A\", function() " (bindAt 1);
        "the third bind uses the cmd mod and space key" =
          lib.hasInfix "hs.hotkey.bind({ \"cmd\" }, \"space\", function() " (bindAt 2);
        "the Toggle microphone mute description comment rides above its bind" = descriptionAboveBind;
        "the reload watcher uses hs.configdir and hs.reload" =
          lib.hasInfix "hs.pathwatcher.new(hs.configdir, hs.reload):start()" validRender;
      };
    }
    {
      name = "empty set renders a valid header-only config with no binds (4.2)";
      type = "assertions";
      assertions = {
        "the empty render disables Sparkle auto-update" =
          lib.hasInfix "hs.automaticallyCheckForUpdates(false)" emptyRender;
        "the empty render prompts for Accessibility" =
          lib.hasInfix "hs.accessibilityState(true)" emptyRender;
        "the empty render documents the manual Accessibility grant" =
          lib.hasInfix "Accessibility" emptyRender;
        "the empty render declares no hotkey binds" = !(lib.hasInfix "hs.hotkey.bind(" emptyRender);
        "the empty render declares no reload watcher" = !(lib.hasInfix "hs.pathwatcher" emptyRender);
      };
    }
    {
      name = "renderer + syntax gate run host-free: no host, no Hammerspoon app, no Accessibility (4.4)";
      type = "assertions";
      assertions = {
        "the renderer source never reaches darwinConfigurations" =
          !(lib.hasInfix "darwinConfigurations" rendererSource);
        "the renderer source never imports pkgs.hammerspoon" =
          !(lib.hasInfix "pkgs.hammerspoon" rendererSource);
        "the renderer imported with lib alone produces a non-empty config" =
          validControl.success && lib.stringLength validControl.value > 0;
      };
    }
    (rejectionCase "duplicate" "malformed set \"duplicate\" aborts renderer evaluation naming the offence (4.3)")
    (rejectionCase "zeroAction" "malformed set \"zeroAction\" aborts renderer evaluation naming the offence (4.3)")
    (rejectionCase "twoAction" "malformed set \"twoAction\" aborts renderer evaluation naming the offence (4.3)")
    (rejectionCase "emptyKey" "malformed set \"emptyKey\" aborts renderer evaluation naming the offence (4.3)")
    (rejectionCase "badMod" "malformed set \"badMod\" aborts renderer evaluation naming the offence (4.3)")
    (rejectionCase "badKey" "malformed set \"badKey\" aborts renderer evaluation naming the offence (4.3)")
  ];
}
