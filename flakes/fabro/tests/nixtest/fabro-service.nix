{
  pkgs,
  nixpkgs,
  homeManager,
  system,
  ...
}:
let
  inherit (pkgs) lib;

  # Neutral fixture package: the contract is the launchd/PATH/settings
  # rendering, and upstream publishes no x86_64-darwin release artifact, so
  # the fixture uses a neutral package instead of the real overlay package.
  fixturePkgs = import nixpkgs {
    inherit system;
    overlays = [
      (_final: prev: {
        fabro = prev.runCommand "fabro-fixture" { } ''
          mkdir -p "$out/bin"
          printf '#!/bin/sh\nexit 0\n' >"$out/bin/fabro"
          chmod +x "$out/bin/fabro"
        '';
      })
    ];
  };

  baseModule = {
    home.username = "fabro-test";
    home.homeDirectory = "/Users" + "/fabro-test";
    home.stateVersion = "26.05";
    manual.manpages.enable = false;
  };

  mkFixture =
    extraModule:
    homeManager.lib.homeManagerConfiguration {
      pkgs = fixturePkgs;
      modules = [
        ../../modules/fabro.nix
        baseModule
        extraModule
      ];
    };

  summarize =
    hm:
    let
      cfg = hm.config;
      agent = cfg.launchd.agents.fabro or null;
      wrapper = cfg.programs.fabro._wrapper;
      settingsPath = cfg.programs.fabro._settingsFile;
    in
    {
      hasAgent = cfg.launchd.agents ? fabro;
      agent =
        if agent == null then
          null
        else
          {
            inherit (agent) enable;
            config = {
              Label = agent.config.Label;
              ProgramArguments = map toString agent.config.ProgramArguments;
              RunAtLoad = agent.config.RunAtLoad;
              KeepAlive = agent.config.KeepAlive;
              EnvironmentVariables = agent.config.EnvironmentVariables;
              StandardOutPath = agent.config.StandardOutPath;
              StandardErrorPath = agent.config.StandardErrorPath;
            };
          };
      activation = cfg.home.activation.fabroState or null;
      sessionVariables = {
        FABRO_HOME = cfg.home.sessionVariables.FABRO_HOME or null;
        FABRO_STORAGE_DIR = cfg.home.sessionVariables.FABRO_STORAGE_DIR or null;
      };
      inherit wrapper;
      wrapperText =
        if wrapper == null then null else builtins.readFile "${wrapper}/bin/fabro-launchd-wrapper";
      inherit settingsPath;
      settingsText = if settingsPath == null then null else builtins.readFile settingsPath;
    };

  render = {
    default = summarize (mkFixture {
      programs.fabro.enable = true;
    });
    custom = summarize (mkFixture {
      programs.fabro.enable = true;
      programs.fabro.bind = "127.0.0.1:32276";
      programs.fabro.extraArgs = [
        "--max-concurrent-runs"
        "2"
      ];
      programs.fabro.storageDir = "/Users" + "/fabro-test/.local/share/fabro-alt";
    });
    webDisabled = summarize (mkFixture {
      programs.fabro.enable = true;
      programs.fabro.web = false;
    });
    webEnabled = summarize (mkFixture {
      programs.fabro.enable = true;
      programs.fabro.bind = "127.0.0.1:32276";
    });
    settingsDeclared = summarize (mkFixture {
      programs.fabro.enable = true;
      programs.fabro.settings = {
        _version = 1;
        server.web.url = "http://127.0.0.1:32276";
      };
    });
    keychainSecrets = summarize (mkFixture {
      programs.fabro.enable = true;
      programs.fabro.bind = "127.0.0.1:32276";
      programs.fabro.keychainSecrets = {
        SESSION_SECRET = "fabro-session-secret";
        FABRO_DEV_TOKEN = "fabro-dev-token";
      };
    });
    keychainSecretSingle = summarize (mkFixture {
      programs.fabro.enable = true;
      programs.fabro.keychainSecrets.SESSION_SECRET = "fabro-session-secret";
    });
    disabled = summarize (mkFixture { });
    tomlSettings = summarize (mkFixture {
      programs.fabro.enable = true;
      programs.fabro.settings = {
        _version = 1;
        server.scheduler.max_concurrent_runs = 2;
      };
    });
  };

  lines = text: lib.splitString "\n" text;

  anyLine = text: pattern: lib.any (line: builtins.match pattern line != null) (lines text);

  countLines = text: pattern: lib.count (line: builtins.match pattern line != null) (lines text);

  defaultPath = lib.splitString ":" render.default.agent.config.EnvironmentVariables.PATH;

  defaultArgs = render.default.agent.config.ProgramArguments;

  customArgs = render.custom.agent.config.ProgramArguments;

  webDisabledArgs = render.webDisabled.agent.config.ProgramArguments;

  webEnabledArgs = render.webEnabled.agent.config.ProgramArguments;

  keychainArgs = render.keychainSecrets.agent.config.ProgramArguments;

  keychainSingleArgs = render.keychainSecretSingle.agent.config.ProgramArguments;
in
{
  suites."fabro/fabro-service".tests = [
    {
      name = "default configuration registers the launchd agent on fabro defaults";
      type = "assertions";
      assertions = {
        "the default configuration registers the fabro launchd agent" =
          render.default.hasAgent && render.default.agent.enable;
        "the launchd label is dev.dwsr.fabro" = render.default.agent.config.Label == "dev.dwsr.fabro";
        "the agent runs the fabro binary with server start --foreground" =
          builtins.match ".*/bin/fabro" (builtins.head defaultArgs) != null
          &&
            lib.drop 1 defaultArgs == [
              "server"
              "start"
              "--foreground"
            ];
        "the agent starts at load and stays alive" =
          render.default.agent.config.RunAtLoad && render.default.agent.config.KeepAlive;
        "the agent exports the fabro home and storage directories" =
          render.default.agent.config.EnvironmentVariables.FABRO_HOME
          == "/Users/fabro-test/.local/state/fabro"
          &&
            render.default.agent.config.EnvironmentVariables.FABRO_STORAGE_DIR
            == "/Users/fabro-test/.local/share/fabro";
        "the agent logs to stdout with upgrade checks and telemetry off" =
          render.default.agent.config.EnvironmentVariables.FABRO_LOG_DESTINATION == "stdout"
          && render.default.agent.config.EnvironmentVariables.FABRO_NO_UPGRADE_CHECK == "true"
          && render.default.agent.config.EnvironmentVariables.FABRO_TELEMETRY == "off";
        "the agent has no FABRO_CONFIG override" =
          !(render.default.agent.config.EnvironmentVariables ? FABRO_CONFIG);
        "the service PATH has seven components ending in the fixed system directories" =
          builtins.length defaultPath == 7
          &&
            lib.sublist (builtins.length defaultPath - 5) 5 defaultPath == [
              "/usr/local/bin"
              "/usr/bin"
              "/bin"
              "/usr/sbin"
              "/sbin"
            ];
        "the service PATH starts with the package bin and the home-manager path" =
          builtins.match ".*/bin" (builtins.elemAt defaultPath 0) != null
          && builtins.match ".*home-manager-path.*/bin" (builtins.elemAt defaultPath 1) != null;
        "the agent logs into the fabro log directory" =
          render.default.agent.config.StandardOutPath == "/Users/fabro-test/Library/Logs/fabro/fabro.log"
          &&
            render.default.agent.config.StandardErrorPath
            == "/Users/fabro-test/Library/Logs/fabro/fabro.error.log";
      };
    }
    {
      name = "service PATH finds nix git and the user home packages";
      type = "assertions";
      assertions = {
        "the service PATH contains a nix git" = lib.any (
          entry: builtins.match ".*-git-[0-9].*/bin" entry != null
        ) defaultPath;
        "the service PATH contains the home-manager package path" = lib.any (
          entry: builtins.match ".*home-manager-path.*/bin" entry != null
        ) defaultPath;
        "the fixed system PATH tail ends at /sbin" = lib.last defaultPath == "/sbin";
      };
    }
    {
      name = "home-manager switch places the package on the user PATH";
      type = "unit";
      expected = {
        FABRO_HOME = "/Users/fabro-test/.local/state/fabro";
        FABRO_STORAGE_DIR = "/Users/fabro-test/.local/share/fabro";
      };
      actual = render.default.sessionVariables;
    }
    {
      name = "custom configuration reflects bind and extra arguments";
      type = "assertions";
      assertions = {
        "the custom configuration keeps the launchd agent" = render.custom.hasAgent;
        "the agent runs the fabro binary" =
          builtins.match ".*/bin/fabro" (builtins.head customArgs) != null;
        "the bind and extra arguments follow the foreground command" =
          lib.drop 1 customArgs == [
            "server"
            "start"
            "--foreground"
            "--bind"
            "127.0.0.1:32276"
            "--max-concurrent-runs"
            "2"
          ];
        "the custom storage directory replaces the default" =
          render.custom.agent.config.EnvironmentVariables.FABRO_STORAGE_DIR
          == "/Users/fabro-test/.local/share/fabro-alt";
      };
    }
    {
      name = "disabling web appends --no-web for a headless service";
      type = "assertions";
      assertions = {
        "the headless service keeps the launchd agent" = render.webDisabled.hasAgent;
        "the headless service appends --no-web" =
          lib.drop 1 webDisabledArgs == [
            "server"
            "start"
            "--foreground"
            "--no-web"
          ];
      };
    }
    {
      name = "enabled web passes neither --web nor --no-web";
      type = "assertions";
      assertions = {
        "the agent arguments omit both web flags" =
          !(lib.elem "--web" webEnabledArgs) && !(lib.elem "--no-web" webEnabledArgs);
        "the bind arguments remain in place" =
          lib.sublist 1 5 webEnabledArgs == [
            "server"
            "start"
            "--foreground"
            "--bind"
            "127.0.0.1:32276"
          ];
      };
    }
    {
      name = "declared settings are installed into FABRO_HOME at activation";
      type = "assertions";
      assertions = {
        "declared settings register the writeBoundary activation" =
          render.settingsDeclared.activation != null
          && render.settingsDeclared.activation.after == [ "writeBoundary" ];
        "the activation creates the state data and log directories" =
          anyLine render.settingsDeclared.activation.data " *run mkdir -p .*\\.local/state/fabro .*\\.local/share/fabro .*Library/Logs/fabro";
        "the activation installs the generated TOML at the pinned settings path" =
          anyLine render.settingsDeclared.activation.data " *run install -Dm600 -T .*fabro-settings\\.toml.*\\.local/state/fabro/settings\\.toml";
        "the agent has no FABRO_CONFIG override" =
          !(render.settingsDeclared.agent.config.EnvironmentVariables ? FABRO_CONFIG);
      };
    }
    {
      name = "undeclared settings leave the wizard-owned settings.toml alone";
      type = "assertions";
      assertions = {
        "the undeclared configuration still registers the activation" = render.default.activation != null;
        "the activation does not mention settings.toml" =
          !(lib.hasInfix "settings.toml" render.default.activation.data);
      };
    }
    {
      name = "settings render as TOML at the pinned target path";
      type = "assertions";
      assertions = {
        "the declared settings produce a settings file" = render.tomlSettings.settingsPath != null;
        "the settings file renders the scheduler value as TOML" =
          anyLine render.tomlSettings.settingsText " *max_concurrent_runs = 2";
      };
    }
    {
      name = "prompt-free wrapper passes through when no keychain secrets are declared";
      type = "assertions";
      assertions = {
        "the wrapper is absent without keychain secrets" = render.webEnabled.wrapper == null;
        "the agent runs the fabro binary directly" =
          builtins.match ".*/bin/fabro" (builtins.head webEnabledArgs) != null;
      };
    }
    {
      name = "keychainSecrets route the agent through a keychain-resolving wrapper";
      type = "assertions";
      assertions = {
        "the agent executes only the keychain wrapper" =
          builtins.length keychainArgs == 1
          && builtins.match ".*/bin/fabro-launchd-wrapper" (builtins.head keychainArgs) != null;
        "the wrapper renders for the declared keychain secrets" = render.keychainSecrets.wrapper != null;
        "the wrapper resolves both declared keychain entries" =
          anyLine render.keychainSecrets.wrapperText " *if ! SESSION_SECRET=.* -s mcpproxy -a fabro-session-secret.*"
          && anyLine render.keychainSecrets.wrapperText " *if ! FABRO_DEV_TOKEN=.* -s mcpproxy -a fabro-dev-token.*";
        "the wrapper exports the resolved secrets" =
          anyLine render.keychainSecrets.wrapperText " *export SESSION_SECRET"
          && anyLine render.keychainSecrets.wrapperText " *export FABRO_DEV_TOKEN";
        "the wrapper aborts once per missing secret" =
          countLines render.keychainSecrets.wrapperText " *exit 1" == 2;
        "the wrapper execs fabro with the configured server flags" =
          anyLine render.keychainSecrets.wrapperText " *exec .*/bin/fabro server start --foreground --bind 127\\.0\\.0\\.1:32276.*";
      };
    }
    {
      name = "declared keychain secrets never land in the launchd plist";
      type = "unit";
      expected = {
        SESSION_SECRET = null;
      };
      actual = {
        SESSION_SECRET =
          render.keychainSecretSingle.agent.config.EnvironmentVariables.SESSION_SECRET or null;
      };
    }
    {
      name = "undeclared-home contexts skip the keychainSecrets cross-assertion";
      type = "assertions";
      assertions = {
        "the wrapper still renders without a home.mcp declaration" =
          render.keychainSecretSingle.hasAgent
          && builtins.match ".*/bin/fabro-launchd-wrapper" (builtins.head keychainSingleArgs) != null;
      };
    }
    {
      name = "disabled configuration registers no launchd agent";
      type = "unit";
      expected = {
        hasAgent = false;
        agent = null;
        activation = null;
      };
      actual = {
        inherit (render.disabled) hasAgent agent activation;
      };
    }
  ];
}
