# Root desktop integration checks: Hammerspoon base and consumer host
# assertions. Each function takes the actual deployed personal host
# configuration explicitly; `flake.nix` keeps the selector names and the
# aarch64-darwin gate.
{ pkgs }:
let
  inherit (pkgs) lib;
  renderHammerspoon = import ../../home-manager/common/hammerspoon-keybindings/render.nix {
    inherit lib;
  };
in
{
  mkHammerspoonHostWiring =
    { hostName, personalHost }:
    let
      hm = personalHost.home-manager.users.brandonmcnama;
      hasPackage = builtins.any (
        p:
        (p.pname or p.name or "") == "hammerspoon" || builtins.match "hammerspoon.*" (p.name or "") != null
      ) hm.home.packages;
      initSource = hm.xdg.configFile."hammerspoon/init.lua".source;
      sourceName = initSource.name or "";
      mjConfigFile = hm.targets.darwin.defaults."org.hammerspoon.Hammerspoon".MJConfigFile;
      expectedMjConfigFile = "${hm.xdg.configHome}/hammerspoon/init.lua";
      dotHammerspoonFiles = builtins.filter (n: builtins.match "\\.hammerspoon($|/.*)" n != null) (
        builtins.attrNames hm.home.file
      );
      agent = hm.launchd.agents.hammerspoon;
      agentRunsAtLoad = agent.enable && agent.config.RunAtLoad;
      agentTarget = builtins.head agent.config.ProgramArguments;
      # Per-user install: no /Applications/Nix Apps path, so the agent must
      # target the package's store-path binary.
      agentTargetsStorePackage =
        lib.hasPrefix "${builtins.storeDir}/" agentTarget
        && lib.hasSuffix "/Applications/Hammerspoon.app/Contents/MacOS/Hammerspoon" agentTarget;
      hostReport = "${hostName}: home.packages has hammerspoon=${lib.boolToString hasPackage}; init.lua source=${sourceName}; MJConfigFile=${mjConfigFile}; ~/.hammerspoon home.file entries=${toString (builtins.length dotHammerspoonFiles)}; launchd agent enable=${lib.boolToString agent.enable} RunAtLoad=${lib.boolToString agent.config.RunAtLoad} target=${agentTarget}";
    in
    assert lib.assertMsg hasPackage
      "hammerspoon host-wiring: home.packages on ${hostName} does not contain the hammerspoon package (Req 1.2).";
    assert lib.assertMsg (sourceName == "hammerspoon-init.lua")
      "hammerspoon host-wiring: xdg.configFile.\"hammerspoon/init.lua\".source on ${hostName} is not the syntax-gate output (expected derivation name \"hammerspoon-init.lua\", got \"${sourceName}\") (Req 3.4/6.1).";
    assert lib.assertMsg (mjConfigFile == expectedMjConfigFile)
      "hammerspoon host-wiring: MJConfigFile default on ${hostName} is \"${mjConfigFile}\", expected \"${expectedMjConfigFile}\" (Req 6.2).";
    assert lib.assertMsg (dotHammerspoonFiles == [ ])
      "hammerspoon host-wiring: ${hostName} declares home.file under ~/.hammerspoon: [ ${lib.concatStringsSep " " dotHammerspoonFiles} ] (Req 6.3).";
    assert lib.assertMsg agentRunsAtLoad
      "hammerspoon host-wiring: launchd.agents.hammerspoon on ${hostName} must be enabled with RunAtLoad=true (Req 1.7).";
    assert lib.assertMsg agentTargetsStorePackage
      "hammerspoon host-wiring: launchd.agents.hammerspoon on ${hostName} must target the per-user store-path Hammerspoon binary, got \"${agentTarget}\" (Req 1.7).";
    pkgs.runCommand "hammerspoon-host-wiring"
      {
        inherit hostReport;
      }
      ''
        printf '%s\n' "$hostReport" > $out
      '';

  mkHammerspoonMicMuteWiring =
    { hostName, personalHost }:
    let
      hm = personalHost.home-manager.users.brandonmcnama;
      # Order-insensitive modifier set: sort both sides so
      # [ "ctrl" "cmd" "shift" ] matches {cmd,ctrl,shift}.
      expectedModSet = lib.sort (x: y: x < y) [
        "cmd"
        "ctrl"
        "shift"
      ];
      isMicBinding =
        b:
        lib.sort (x: y: x < y) b.mods == expectedModSet
        && b.key == "F12"
        && b.action.lua != null
        && lib.hasInfix "micMuteToggle" b.action.lua;
      micBindings = builtins.filter isMicBinding hm.home.hammerspoon.keybindings;
      micBindingCount = builtins.length micBindings;
      micBindingExactlyOne = micBindingCount == 1;
      earsPresent = builtins.elem "ears" personalHost.homebrew.casks;
      earsAbsent = !earsPresent;
      hostReport = "${hostName}: mic-mute Cmd+Ctrl+Shift+F12 lua bindings=${toString micBindingCount}; ears cask present=${lib.boolToString earsPresent}";
    in
    assert lib.assertMsg micBindingExactlyOne
      "hammerspoon mic-mute wiring: ${hostName} must declare exactly one Cmd+Ctrl+Shift+F12 lua binding calling micMuteToggle, found ${toString micBindingCount} (Req 6.2/5.4).";
    assert lib.assertMsg earsAbsent
      "hammerspoon mic-mute wiring: ${hostName} still lists the \"ears\" cask in homebrew.casks (Req 5.1/5.4).";
    pkgs.runCommand "hammerspoon-mic-mute-wiring"
      {
        inherit hostReport;
      }
      ''
        printf '%s\n' "$hostReport" > $out
      '';

  mkHammerspoonCaffeinateWiring =
    { hostName, personalHost }:
    let
      hm = personalHost.home-manager.users.brandonmcnama;
      sentinel = "-- hammerspoon-caffeinate: menu-bar toggle";
      rendered = renderHammerspoon {
        inherit (hm.home.hammerspoon) keybindings extraConfig reloadOnConfigChange;
      };
      sentinelPresent = lib.hasInfix sentinel rendered;
      caffeineCaskPresent = builtins.elem "domzilla-caffeine" personalHost.homebrew.casks;
      hostReport = "${hostName}: caffeinate sentinel present=${lib.boolToString sentinelPresent}; domzilla-caffeine cask present=${lib.boolToString caffeineCaskPresent}";
    in
    assert lib.assertMsg sentinelPresent
      "hammerspoon caffeinate wiring: ${hostName} rendered home.hammerspoon config is missing the caffeinate sentinel '${sentinel}' (Req 7.2).";
    assert lib.assertMsg (!caffeineCaskPresent)
      "hammerspoon caffeinate wiring: ${hostName} still lists the \"domzilla-caffeine\" cask in homebrew.casks (Req 6.1/7.3).";
    pkgs.runCommand "hammerspoon-caffeinate-wiring"
      {
        inherit hostReport;
      }
      ''
        printf '%s\n' "$hostReport" > $out
      '';

  mkHammerspoonTimezoneMenubarWiring =
    {
      hostName,
      personalHost,
      expectedTimezones,
    }:
    let
      hm = personalHost.home-manager.users.brandonmcnama;
      sentinel = "-- hammerspoon-timezone-menubar: compact world clocks";
      timezoneMenubar = hm.home.hammerspoon.timezoneMenubar;
      rendered = renderHammerspoon {
        inherit (hm.home.hammerspoon) keybindings extraConfig reloadOnConfigChange;
      };
      configured = timezoneMenubar.enable && timezoneMenubar.timezones == expectedTimezones;
      sentinelPresent = lib.hasInfix sentinel rendered;
      hostReport = "${hostName}: configured=${lib.boolToString configured}; sentinel present=${lib.boolToString sentinelPresent}";
      clockerPresent = builtins.hasAttr "Clocker" personalHost.homebrew.masApps;
      clockerReport = "${hostName}: Clocker present=${lib.boolToString clockerPresent}";
    in
    assert lib.assertMsg configured
      "hammerspoon timezone menubar wiring: ${hostName} does not enable the expected Toronto, UTC, and Vancouver timezones.";
    assert lib.assertMsg sentinelPresent
      "hammerspoon timezone menubar wiring: ${hostName} rendered config is missing the timezone menubar sentinel.";
    assert lib.assertMsg (
      !clockerPresent
    ) "hammerspoon timezone menubar wiring: Brandons-MacBook-Pro still installs Clocker.";
    pkgs.runCommand "hammerspoon-timezone-menubar-wiring"
      {
        inherit hostReport clockerReport;
      }
      ''
        printf '%s\n' "$hostReport" > "$out"
        printf '%s\n' "$clockerReport" >> "$out"
      '';
}
