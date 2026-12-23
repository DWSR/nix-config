{
  pkgs,
  lib ? pkgs.lib,
  linuxHostName ? "linux-builder.tuxedo-musical.ts.net",
}:
let
  tools = pkgs.callPackage ./linux-builder-live-validate/package.nix { };
in
pkgs.writeShellApplication {
  name = "fabro-darwin-machines";
  runtimeInputs = [ tools ];
  text = ''
    case "''${1:-}" in
      --help|-h) exec ${tools}/bin/fabro-darwin-machines "$@" ;;
      *) exec ${tools}/bin/fabro-darwin-machines \
        --expected-linux-host-name ${lib.escapeShellArg linuxHostName} "$@" ;;
    esac
  '';
}
