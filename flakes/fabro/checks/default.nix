{
  pkgs,
  nixpkgs,
  home-manager,
  system,
  root,
}:
let
  reconcile = pkgs.callPackage ../scripts/fabro-tailscale-reconcile.nix { };

  # The check renders the Home Manager fixture at evaluation time (like the
  # omlx service check) so the sandbox never needs a reachable Nix daemon for
  # the positive assertions. The negative assertion below still invokes a
  # read-only nested evaluator, which fails before instantiating derivations.

  # Neutral fixture package: the module contract is the launchd/PATH/settings
  # rendering, and upstream has no x86_64-darwin release artifact, so the
  # fixture must evaluate on the evaluate-only Intel system too.
  fixturePackage = pkgs.runCommand "fabro-fixture" { } ''
    mkdir -p "$out/bin"
    printf '#!/bin/sh\nexit 0\n' >"$out/bin/fabro"
    chmod +x "$out/bin/fabro"
  '';
  fixturePkgs = import nixpkgs {
    inherit system;
    overlays = [ (_final: _prev: { fabro = fixturePackage; }) ];
  };
  mkFixture =
    extraModule:
    home-manager.lib.homeManagerConfiguration {
      pkgs = fixturePkgs;
      modules = [
        ../modules/fabro.nix
        {
          home.username = "fabro-test";
          home.homeDirectory = "/Users" + "/fabro-test";
          home.stateVersion = "26.05";
          manual.manpages.enable = false;
        }
        extraModule
      ];
    };
  renderConfig =
    hm:
    let
      cfg = hm.config;
    in
    {
      hasAgent = cfg.launchd.agents ? fabro;
      agent = cfg.launchd.agents.fabro or null;
      activation = cfg.home.activation.fabroState or null;
      sessionVariables = cfg.home.sessionVariables or { };
      wrapper = cfg.programs.fabro._wrapper;
      settingsPath = cfg.programs.fabro._settingsFile;
    };
  render = {
    default = renderConfig (mkFixture {
      programs.fabro.enable = true;
    });
    custom = renderConfig (mkFixture {
      programs.fabro.enable = true;
      programs.fabro.bind = "127.0.0.1:32276";
      programs.fabro.extraArgs = [
        "--max-concurrent-runs"
        "2"
      ];
      programs.fabro.storageDir = "/Users" + "/fabro-test/.local/share/fabro-alt";
    });
    webDisabled = renderConfig (mkFixture {
      programs.fabro.enable = true;
      programs.fabro.web = false;
    });
    webEnabled = renderConfig (mkFixture {
      programs.fabro.enable = true;
      programs.fabro.bind = "127.0.0.1:32276";
    });
    settingsDeclared = renderConfig (mkFixture {
      programs.fabro.enable = true;
      programs.fabro.settings = {
        _version = 1;
        server.web.url = "http://127.0.0.1:32276";
      };
    });
    keychainSecrets = renderConfig (mkFixture {
      programs.fabro.enable = true;
      programs.fabro.bind = "127.0.0.1:32276";
      programs.fabro.keychainSecrets = {
        SESSION_SECRET = "fabro-session-secret";
        FABRO_DEV_TOKEN = "fabro-dev-token";
      };
    });
    keychainSecretSingle = renderConfig (mkFixture {
      programs.fabro.enable = true;
      programs.fabro.keychainSecrets = {
        SESSION_SECRET = "fabro-session-secret";
      };
    });
    disabled = renderConfig (mkFixture { });
    tomlSettings = renderConfig (mkFixture {
      programs.fabro.enable = true;
      programs.fabro.settings = {
        _version = 1;
        server.scheduler.max_concurrent_runs = 2;
      };
    });
  };
  renderJson = pkgs.writeText "fabro-service-render.json" (builtins.toJSON render);
in
{
  fabro-service =
    pkgs.runCommand "fabro-service"
      {
        nativeBuildInputs = [
          pkgs.nix
          pkgs.nodejs
        ];
        FABRO_ROOT = root;
        NIXPKGS_PATH = nixpkgs.outPath;
        HOME_MANAGER_PATH = home-manager.outPath;
        FABRO_SERVICE_RENDER = renderJson;
        # The negative assertion needs a store it can write to when evaluation
        # creates a helper path before the module assertion fires. The sandbox
        # has no daemon or store database, so use a temporary chroot store and
        # expose the fixture sources through it.
      }
      ''
        export HOME=$(mktemp -d)
        export FABRO_NIX_STORE="local?root=$HOME/nix-store"
        for path in "$NIXPKGS_PATH" "$HOME_MANAGER_PATH" "$FABRO_ROOT"; do
          nix-store --store "$FABRO_NIX_STORE" --add "$path" >/dev/null
        done
        export NIX_CONFIG="experimental-features = nix-command flakes"
        node --test ${root}/tests/fabro-service/
        touch $out
      '';

  fabro-tailscale-reconcile =
    pkgs.runCommand "fabro-tailscale-reconcile"
      {
        nativeBuildInputs = [ pkgs.nodejs ];
        RECONCILE_EXECUTABLE = "${reconcile}/bin/fabro-tailscale-reconcile";
      }
      ''
        set -eu
        export HOME=$(mktemp -d)
        node --test ${root}/tests/fabro-tailscale/
        touch $out
      '';
}
