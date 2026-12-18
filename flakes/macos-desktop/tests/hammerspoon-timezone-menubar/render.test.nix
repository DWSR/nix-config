{ pkgs }:
let
  render = import ../../modules/hammerspoon-timezone-menubar/render.nix;
  rendered = render [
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
  escaped = render [
    {
      label = ''Quote " and slash \\'';
      timeZone = "Etc/UTC";
    }
  ];
  renderedFile = pkgs.writeText "hammerspoon-timezone-menubar.lua" rendered;
  escapedFile = pkgs.writeText "hammerspoon-timezone-menubar-escaped.lua" escaped;
in
pkgs.runCommand "hammerspoon-timezone-menubar-render-test"
  {
    nativeBuildInputs = [ pkgs.lua5_4 ];
  }
  ''
    luac -p ${renderedFile}
    luac -p ${escapedFile}
    lua ${./runtime.test.lua} ${./fake-hs.lua} ${renderedFile}
    lua ${./escaping.test.lua} ${./fake-hs.lua} ${escapedFile}
    touch "$out"
  ''
