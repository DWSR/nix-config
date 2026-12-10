{
  description = "Headless audiomxd workaround for affected Apple Silicon Macs";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/24fa04fa841017cb27eb4c30b116ab36c6bc399d";
    upstream = {
      url = "github:je4yfc/macos-audiomxd-governor-bugfix";
      flake = false;
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      upstream,
    }:
    let
      system = "aarch64-darwin";
      pkgs = nixpkgs.legacyPackages.${system};
      governor = self.packages.${system}.default;
    in
    {
      packages.${system}.default = pkgs.stdenvNoCC.mkDerivation {
        pname = "audiomxd-governor";
        version = "unstable-2026-08-17";
        src = upstream;
        patches = [ ./governor.patch ];
        dontBuild = true;
        installPhase = ''
          runHook preInstall
          install -Dm755 daemons/audiomxd-governor.py "$out/bin/audiomxd-governor"
          substituteInPlace "$out/bin/audiomxd-governor" \
            --replace-fail '#!/usr/bin/env python3' '#!${pkgs.python3.interpreter}'
          runHook postInstall
        '';
        meta = {
          mainProgram = "audiomxd-governor";
          license = nixpkgs.lib.licenses.unlicense;
          platforms = [ system ];
        };
      };

      darwinModules.default = {
        launchd.daemons.audiomxd-governor.serviceConfig = {
          Label = "com.macfixes.audiomxd-governor";
          ProgramArguments = [ (nixpkgs.lib.getExe governor) ];
          RunAtLoad = true;
          # A clean exit on a fixed macOS release must not cause a restart loop.
          KeepAlive.SuccessfulExit = false;
        };
      };

      checks.${system}.audiomxd-governor = pkgs.runCommand "audiomxd-governor-test" { } ''
        ${pkgs.python3.interpreter} ${./test.py} ${nixpkgs.lib.getExe governor}
        touch "$out"
      '';
    };
}
