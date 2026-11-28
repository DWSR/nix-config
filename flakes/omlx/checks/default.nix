{
  pkgs,
  home-manager,
  system,
}:
let
  inherit (pkgs) lib;

  # The Home Manager fixture supplies a neutral `pkgs.omlx` value: the module
  # defaults to the package set's `omlx`, and the render assertions are about
  # the launchd contract, not building the MLX application on every system.
  # The Darwin artifact check below still inspects the real overlay output.
  fixturePackage = pkgs.runCommand "omlx-fixture" { } ''
    mkdir -p "$out/bin"
    printf '#!/bin/sh\nexit 0\n' >"$out/bin/omlx"
    chmod +x "$out/bin/omlx"
  '';

  fixturePkgs = pkgs.extend (_final: _prev: { omlx = fixturePackage; });

  mkFixture =
    extraModule:
    home-manager.lib.homeManagerConfiguration {
      pkgs = fixturePkgs;
      modules = [
        ../modules/omlx.nix
        (_: {
          home.username = "omlx-test";
          home.homeDirectory = "/Users/omlx-test";
          home.stateVersion = "26.05";
        })
        extraModule
      ];
    };

  renderAgent =
    hm:
    let
      inherit (hm) config;
    in
    {
      hasAgent = config.launchd.agents ? omlx;
      agent = config.launchd.agents.omlx or null;
      activation = config.home.activation.omlxLogDir or null;
    };

  defaultConfig = mkFixture (_: {
    home.omlx.enable = true;
  });
  customConfig = mkFixture (_: {
    home.omlx.enable = true;
    home.omlx.host = "0.0.0.0";
    home.omlx.port = 9000;
    home.omlx.extraArgs = [
      "--verbose"
      "--model"
      "example"
    ];
  });
  disabledConfig = mkFixture (_: { });

  render = pkgs.writeText "omlx-service-render.json" (
    builtins.toJSON {
      default = renderAgent defaultConfig;
      custom = renderAgent customConfig;
      disabled = renderAgent disabledConfig;
    }
  );

  package = pkgs.omlx;
  dependencyNames = builtins.attrNames (package.passthru.dependencies or { });
in
{
  omlx-service =
    pkgs.runCommand "omlx-service"
      {
        nativeBuildInputs = [ pkgs.nodejs ];
        OMLX_SERVICE_RENDER = render;
        OMLX_FIXTURE_PACKAGE = "${fixturePackage}";
      }
      ''
        export HOME=$(mktemp -d)
        node --test ${../tests/omlx-service}/
        touch "$out"
      '';
}
// lib.optionalAttrs (system == "aarch64-darwin") {
  # The real package only evaluates on the native Apple-silicon package set
  # (MLX has no Linux build and no x86_64-darwin wheel), so the artifact
  # contract stays a Darwin-gated area proof and is not re-exported at root.
  omlx-package =
    assert lib.assertMsg (
      package.pname == "omlx"
    ) "omlx-package: pkgs.omlx must be the omlx application package";
    assert lib.assertMsg (
      package.NIX_MAIN_PROGRAM == "omlx"
    ) "omlx-package: pkgs.omlx must expose the omlx main program";
    assert lib.assertMsg (lib.all (name: builtins.elem name dependencyNames) [
      "mlx"
      "mlx-lm"
      "mlx-vlm"
    ]) "omlx-package: the pinned oMLX dependency set must include mlx, mlx-lm, and mlx-vlm";
    pkgs.runCommand "omlx-package" { OMLX_PACKAGE_DRV_PATH = package.drvPath; } ''
      printf '%s\n' "$OMLX_PACKAGE_DRV_PATH" > "$out"
    '';
}
