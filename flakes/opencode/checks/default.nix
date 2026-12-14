{
  pkgs,
  nixpkgs,
  home-manager,
  system,
  root,
  agentAssets,
  ...
}:
let
  inherit (pkgs) lib;

  nonoFixtures = import ../lib/nono-fixtures.nix { inherit pkgs; };

  # Neutral packages so the fixture never needs a real OpenCode/nono build.
  opencodeFixture = pkgs.runCommand "opencode-fixture" { } ''
    mkdir -p "$out/bin"
    printf '#!/bin/sh\nexit 0\n' >"$out/bin/opencode"
    chmod +x "$out/bin/opencode"
  '';
  nonoFixture = pkgs.stdenvNoCC.mkDerivation {
    pname = "nono-fixture";
    version = "9.9.9";
    dontUnpack = true;
    installPhase = ''
      mkdir -p "$out/bin"
      printf '#!/bin/sh\nexit 0\n' >"$out/bin/nono"
      chmod +x "$out/bin/nono"
    '';
  };

  rtkStub = pkgs.writeShellApplication {
    name = "rtk";
    text = ''
      case "''${1:-}" in
        --version) printf 'rtk 0.40.0\n' ;;
        *) printf 'fixture rtk\n' ;;
      esac
    '';
  };

  fakeCostReport = pkgs.writeShellApplication {
    name = "opencode-cost-report";
    text = ''
      out=""
      while [ "$#" -gt 0 ]; do
        if [ "$1" = "--output" ]; then
          out="$2"
          shift 2
        elif [ "$1" = "--format" ]; then
          shift 2
        else
          shift
        fi
      done
      if [ -n "''${RTK_VALIDATE_TEST_FIXTURE:-}" ] && [ -n "$out" ]; then
        cp "''${RTK_VALIDATE_TEST_FIXTURE}" "$out"
      else
        printf 'fake opencode-cost-report\n'
      fi
    '';
  };

  fakeRtkSmoke = pkgs.writeShellApplication {
    name = "rtk-opencode-smoke-test";
    text = ''
      printf '[smoke-test-ok] fake smoke pass\n' >&2
    '';
  };

  rtkSmokeTest = pkgs.callPackage ../scripts/rtk-opencode-smoke-test.nix {
    rtk = rtkStub;
  };
  rtkValidate = pkgs.callPackage ../scripts/rtk-opencode-validate.nix {
    rtk = rtkStub;
    opencode-cost-report = fakeCostReport;
    rtk-opencode-smoke-test = fakeRtkSmoke;
  };

  agentsCcSdd = ./fixtures/agents-cc-sdd.md;
  kiroOrchestrator = ./fixtures/kiro-orchestrator.md;

  interfaceModule =
    { lib, ... }:
    {
      options.programs.agentmemory = {
        enable = lib.mkOption {
          type = lib.types.bool;
          default = false;
        };
        bearerReference = lib.mkOption {
          type = lib.types.str;
          default = "fixture-bearer";
        };
        restPort = lib.mkOption {
          type = lib.types.port;
          default = 3111;
        };
      };

      config.home.opencode.agentAssets = agentAssets;
    };

  mkHome =
    extraModule:
    home-manager.lib.homeManagerConfiguration {
      pkgs = import nixpkgs {
        inherit system;
        config.allowUnfree = true;
      };
      modules = [
        ../modules/opencode.nix
        ../modules/opencode-nono.nix
        "${home-manager}/modules/programs/opencode.nix"
        interfaceModule
        {
          home.username = "opencode-fixture";
          home.homeDirectory = "/Users/opencode-fixture";
          home.stateVersion = "26.05";
          manual.manpages.enable = false;

          home.opencode = {
            package = opencodeFixture;
            enableCaveman = true;
            inherit agentsCcSdd;
            kiroSpecOrchestrator = kiroOrchestrator;
          };

          programs.opencode-nono = {
            enable = true;
            defaultState = "audit";
            package = nonoFixture;
            profiles.opencode-managed.filesystem.readFile = [ "$HOME/.CFUserTextEncoding" ];
            profiles.opencode-audit.filesystem.readFile = [ "$HOME/.CFUserTextEncoding" ];
            profiles.opencode-review.filesystem.readFile = [ "$HOME/.CFUserTextEncoding" ];
          };
        }
        extraModule
      ];
    };

  summarize =
    hm:
    let
      inherit (hm) config;
      nono = config.programs.opencode-nono;
      files = config.xdg.configFile;
      profileText = name: files."nono/profiles/${name}.json".text;
    in
    {
      profileTexts = {
        "opencode-managed" = profileText nono.managedProfile;
        "opencode-audit" = profileText nono.auditProfile;
        "opencode-review" = profileText nono.reviewProfile;
      };
      metadataText = files."opencode/opencode-nono/metadata.json".text;
      guideText = files."opencode/opencode-nono/README.md".text;
      nonoPackageName = nono.package.name;
      launcherPackageName = config.programs.opencode.package.name;
      nonoInHomePackages = builtins.elem nono.package config.home.packages;
      assertions = map (a: { inherit (a) assertion message; }) config.assertions;
      permission = config.programs.opencode.settings.permission or null;
      mcp = config.programs.opencode.settings.mcp or null;
    };

  enabled = mkHome { };
  overridden = mkHome {
    programs.opencode-nono.package = lib.mkForce pkgs.hello;
  };
  disabled = mkHome {
    programs.opencode-nono.enable = lib.mkForce false;
  };
  # The area fixture cannot force the peer assertion false: Home Manager
  # evaluates the assertion list while building `config`. Root's real-host
  # check supplies the forced-off projection instead.
  peer = enabled;

  render = {
    hosts.personal = summarize enabled;
    overridden = {
      metadataText = overridden.config.xdg.configFile."opencode/opencode-nono/metadata.json".text;
      packageName = overridden.config.programs.opencode-nono.package.name;
      packageVersion = overridden.config.programs.opencode-nono.package.version;
    };
    disabledSettings = {
      permission = disabled.config.programs.opencode.settings.permission or null;
      mcp = disabled.config.programs.opencode.settings.mcp or null;
    };
    peerAssertions = map (a: { inherit (a) assertion message; }) peer.config.assertions;
  };
  renderJson = pkgs.writeText "opencode-nono-render.json" (builtins.toJSON render);

  profilesDir = pkgs.runCommand "opencode-nono-profiles" { } ''
    mkdir -p "$out"
    ln -s ${
      pkgs.writeText "opencode-managed.json" render.hosts.personal.profileTexts."opencode-managed"
    } "$out/opencode-managed.json"
    ln -s ${
      pkgs.writeText "opencode-audit.json" render.hosts.personal.profileTexts."opencode-audit"
    } "$out/opencode-audit.json"
    ln -s ${
      pkgs.writeText "opencode-review.json" render.hosts.personal.profileTexts."opencode-review"
    } "$out/opencode-review.json"
  '';

  mkRtkHome =
    extraModule:
    home-manager.lib.homeManagerConfiguration {
      pkgs = import nixpkgs {
        inherit system;
        config.allowUnfree = true;
      };
      modules = [
        ../modules/opencode.nix
        ../modules/opencode-rtk.nix
        "${home-manager}/modules/programs/opencode.nix"
        interfaceModule
        {
          home.username = "opencode-fixture";
          home.homeDirectory = "/Users/opencode-fixture";
          home.stateVersion = "26.05";
          manual.manpages.enable = false;

          home.opencode = {
            package = opencodeFixture;
            enableCaveman = true;
            inherit agentsCcSdd;
            kiroSpecOrchestrator = kiroOrchestrator;
          };

          programs.opencode-rtk = {
            enable = true;
            package = pkgs.rtk;
          };
        }
        extraModule
      ];
    };

  summarizeRtk =
    hm:
    let
      inherit (hm) config;
      rtk = config.programs.opencode-rtk;
      files = config.xdg.configFile;
      metadataFile = files.${rtk.metadataPath};
      rtkWrappers = builtins.filter (
        snippet: builtins.match ".*opencode_rtk_default.*" snippet != null
      ) config.home.opencode.wrapperCommands;
    in
    {
      enabled = rtk.enable;
      inherit (rtk) defaultEnabled usageTag;
      packageName = rtk.package.pname or rtk.package.name;
      pluginFilePresent = builtins.hasAttr "opencode/plugins/rtk.ts" files;
      pluginSource = toString files."opencode/plugins/rtk.ts".source;
      metadataTextPresent = metadataFile ? text;
      metadata = builtins.fromJSON metadataFile.text;
      operatorGuidePresent = builtins.hasAttr "opencode/rtk/README.md" files;
      operatorGuideText = files."opencode/rtk/README.md".text;
      packageInHomePackages = builtins.elem rtk.package config.home.packages;
      smokeTestPackageName = rtk.smokeTestPackage.name;
      smokeTestPackageInHomePackages = builtins.elem rtk.smokeTestPackage config.home.packages;
      rtkWrapperCount = builtins.length rtkWrappers;
      rtkWrapper = builtins.head rtkWrappers;
    };

  rtkEnabled = mkRtkHome { };
  rtkDefaultDisabled = mkRtkHome {
    programs.opencode-rtk.defaultEnabled = lib.mkForce false;
  };
  rtkRender = {
    enabled = summarizeRtk rtkEnabled;
    defaultDisabled = summarizeRtk rtkDefaultDisabled;
  };
  rtkRenderJson = pkgs.writeText "opencode-rtk-render.json" (builtins.toJSON rtkRender);
  rtkMetadataJson = pkgs.writeText "opencode-rtk-metadata.json" (
    builtins.toJSON rtkRender.enabled.metadata
  );

  webSystem = nixpkgs.lib.nixosSystem {
    system = "aarch64-linux";
    modules = [
      ../modules/opencode-web.nix
      {
        system.stateVersion = "26.05";
        fabro.opencode = {
          enable = true;
          package = opencodeFixture;
          home = "/var/lib/opencode";
          port = 4096;
          userName = "Fixture User";
          userEmail = "fixture@example.invalid";
          environmentFile = "/run/secrets/opencode-env";
          signingKeyFile = "/run/secrets/opencode-signing-key";
          litellmBaseURL = "http://127.0.0.1:4000/v1";
          litellmCatalog = {
            defaultModel = "fixture-model";
            models.fixture-model = {
              name = "Fixture Model";
            };
          };
          sddAgentsMd = "Fixture SDD guest rules.";
          agentPrompts.fixture-agent = ./fixtures/agent.md;
          skills = [
            {
              name = "fixture-skill";
              source = ./fixtures/skill;
            }
          ];
          lspPackages = [ ];
        };
      }
    ];
  };
  web = webSystem.config;
  webService = web.systemd.services.opencode;
  webCfg = web.fabro.opencode;

  stripContext =
    value:
    if builtins.isString value then
      builtins.unsafeDiscardStringContext value
    else if builtins.isList value then
      map stripContext value
    else if builtins.isAttrs value then
      lib.mapAttrs (_: stripContext) value
    else
      value;

  webReport = stripContext {
    inherit (webService)
      wantedBy
      after
      wants
      environment
      serviceConfig
      ;
    pathNames = map (package: package.name or "") webService.path;
    inherit (webCfg) settings;
    configFileNames = builtins.attrNames webCfg.configFiles;
  };

  webReportJson = pkgs.writeText "opencode-web-render.json" (builtins.toJSON webReport);

  # The service must keep the guest's systemd/config contract. Every
  # assertion names the field it guards so a regression fails evaluation.
  webContract =
    assert lib.assertMsg (builtins.elem "multi-user.target" webService.wantedBy)
      "opencode-web-fixture: the service must be wanted by multi-user.target";
    assert lib.assertMsg (
      webService.after == [ "litellm.service" ] && webService.wants == [ "litellm.service" ]
    ) "opencode-web-fixture: the service must soft-require litellm.service";
    assert lib.assertMsg (
      webService.environment.HOME == "/var/lib/opencode"
    ) "opencode-web-fixture: HOME must stay /var/lib/opencode";
    assert lib.assertMsg (
      webService.environment.OPENCODE_EXPERIMENTAL_LSP_TOOL == "true"
      && webService.environment.OPENCODE_DISABLE_LSP_DOWNLOAD == "true"
      && webService.environment.OPENCODE_DISABLE_CLAUDE_CODE_SKILLS == "true"
    ) "opencode-web-fixture: the OpenCode runtime flags must match the guest";
    assert lib.assertMsg (
      webService.serviceConfig.DynamicUser == true
    ) "opencode-web-fixture: the service must run as a DynamicUser";
    assert lib.assertMsg (
      webService.serviceConfig.StateDirectory == [
        "opencode"
        "opencode/workspace"
      ]
    ) "opencode-web-fixture: StateDirectory must own /var/lib/opencode and its workspace";
    assert lib.assertMsg (
      webService.serviceConfig.WorkingDirectory == "/var/lib/opencode/workspace"
    ) "opencode-web-fixture: the workspace must be the service cwd";
    assert lib.assertMsg (
      webService.serviceConfig.EnvironmentFile == "/run/secrets/opencode-env"
    ) "opencode-web-fixture: the service must consume the configured environment file";
    assert lib.assertMsg (
      webService.serviceConfig.LoadCredential == "opencode-signing-key:/run/secrets/opencode-signing-key"
    ) "opencode-web-fixture: the signing key must load as the opencode-signing-key credential";
    assert lib.assertMsg (builtins.any
      (line: lib.hasInfix (builtins.unsafeDiscardStringContext "${webCfg.configTree}") line)
      webService.serviceConfig.ExecStartPre
    ) "opencode-web-fixture: ExecStartPre must copy the rendered config tree";
    assert lib.assertMsg (
      webService.serviceConfig.ExecStart
      == "${opencodeFixture}/bin/opencode serve --hostname 127.0.0.1 --port 4096"
    ) "opencode-web-fixture: ExecStart must run the configured package on the loopback port";
    assert lib.assertMsg (
      webService.serviceConfig.Restart == "on-failure" && webService.serviceConfig.RestartSec == 5
    ) "opencode-web-fixture: restart policy must stay on-failure/5s";
    assert lib.assertMsg (
      webService.serviceConfig.NoNewPrivileges == true
      && webService.serviceConfig.PrivateTmp == true
      && webService.serviceConfig.ProtectSystem == "strict"
      && webService.serviceConfig.ProtectHome == true
      && webService.serviceConfig.ReadWritePaths == [ "/var/lib/opencode" ]
    ) "opencode-web-fixture: the service hardening must match the guest";
    assert lib.assertMsg (
      webCfg.settings.model == "opencode-litellm/fixture-model"
    ) "opencode-web-fixture: the LiteLLM provider model must come from the catalog projection";
    assert lib.assertMsg (
      webCfg.settings.provider.opencode-litellm.options.baseURL == "http://127.0.0.1:4000/v1"
    ) "opencode-web-fixture: the provider base URL must be the loopback gateway";
    assert lib.assertMsg
      (
        builtins.attrNames webCfg.configFiles == [
          "opencode/AGENTS.md"
          "opencode/agents/fixture-agent.md"
          "opencode/opencode.json"
          "opencode/skills/fixture-skill"
        ]
      )
      "opencode-web-fixture: the config tree must contain settings, instructions, the agent prompt, and the skill";
    true;
in
{
  session-compaction-tests =
    pkgs.runCommand "session-compaction-tests"
      {
        nativeBuildInputs = [ pkgs.nodejs_22 ];
      }
      ''
        export HOME=$(mktemp -d)
        test -d ${root}/tests/session-compaction
        node --experimental-strip-types --test ${root}/tests/session-compaction/*.test.ts ${root}/tests/session-compaction/integration/*.test.ts
        touch $out
      '';

  subagent-context-budget-tests =
    pkgs.runCommand "subagent-context-budget-tests"
      {
        nativeBuildInputs = [ pkgs.nodejs ];
      }
      ''
        export HOME=$(mktemp -d)
        test -d ${root}/tests/subagent-context-budget
        node --test ${root}/tests/subagent-context-budget/
        touch $out
      '';

  opencode-turn-timestamps-tests =
    pkgs.runCommand "opencode-turn-timestamps-tests"
      {
        nativeBuildInputs = [ pkgs.nodejs ];
      }
      ''
        export HOME=$(mktemp -d)
        node --test ${root}/tests/opencode-turn-timestamps/patch-contract.test.js
        touch $out
      '';

  opencode-web-fixture =
    assert webContract;
    pkgs.runCommand "opencode-web-fixture"
      {
        nativeBuildInputs = [ pkgs.python3 ];
        report = webReportJson;
      }
      ''
        python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); assert d["serviceConfig"]["DynamicUser"]; assert d["wantedBy"] == ["multi-user.target"]' "$report"
        printf '%s\n' "$report" > "$out"
      '';

  opencode-cost-diagnosis-tests =
    pkgs.runCommand "opencode-cost-diagnosis-tests"
      {
        nativeBuildInputs = [ pkgs.nodejs_22 ];
        NODE_PATH = "${pkgs.opencode-cost-diagnosis-deps}/lib/node_modules";
      }
      ''
        export HOME=$(mktemp -d)
        cp -R ${root} source
        chmod -R u+w source
        cd source
        node --test tests/opencode-cost-diagnosis/
        touch $out
      '';

  opencode-nono-audit-tests =
    pkgs.runCommand "opencode-nono-audit-tests"
      {
        nativeBuildInputs = [ pkgs.nodejs_22 ];
        NODE_PATH = "${pkgs.opencode-cost-diagnosis-deps}/lib/node_modules";
      }
      ''
        export HOME=$(mktemp -d)
        cp -R ${root} source
        chmod -R u+w source
        cd source
        node --test tests/opencode-nono-audit/
        touch $out
      '';

  opencode-nono-audit-validate-check =
    let
      cli = pkgs.callPackage ../scripts/opencode-nono-audit.nix { };
    in
    pkgs.runCommand "opencode-nono-audit-validate-check" { } ''
      export HOME=$(mktemp -d)
      export XDG_CACHE_HOME="$HOME/.cache"
      export XDG_CONFIG_HOME="$HOME/.config"
      export XDG_DATA_HOME="$HOME/.local/share"
      export XDG_STATE_HOME="$HOME/.local/state"

      ${cli}/bin/opencode-nono-audit --help > help.txt
      test -s help.txt

      ${cli}/bin/opencode-nono-audit --version > version.txt
      read -r version < version.txt
      test "$version" = "0.0.0"
      touch $out
    '';

  rtk-opencode-fixture =
    pkgs.runCommand "rtk-opencode-fixture"
      {
        nativeBuildInputs = [ pkgs.nodejs ];
        OPENCODE_RTK_RENDER_JSON = rtkRenderJson;
        OPENCODE_RTK_RENDER_METADATA = rtkMetadataJson;
        OPENCODE_RTK_SMOKE_BIN = "${rtkSmokeTest}/bin/rtk-opencode-smoke-test";
        OPENCODE_RTK_VALIDATE_BIN = "${rtkValidate}/bin/rtk-opencode-validate";
      }
      ''
        export HOME=$(mktemp -d)
        node --experimental-strip-types --test ${root}/tests/rtk-opencode/*.test.js ${root}/tests/rtk-opencode/*.test.ts
        touch $out
      '';

  rtk-opencode-validate-check = pkgs.runCommand "rtk-opencode-validate-check" { } ''
    ${rtkValidate}/bin/rtk-opencode-validate --help > help.txt
    test -s help.txt
    ${rtkValidate}/bin/rtk-opencode-validate --version > /dev/null
    touch $out
  '';
}
// lib.optionalAttrs (system != "x86_64-darwin") {
  # Upstream's packed nixpkgs dropped x86_64-darwin support, so this package
  # proof stays absent on the x86 evaluate-only system.
  opencode-turn-timestamps-package = pkgs.runCommand "opencode-turn-timestamps-package" { } ''
    export HOME=$(mktemp -d)
    export XDG_CACHE_HOME="$HOME/.cache"
    export XDG_CONFIG_HOME="$HOME/.config"
    export XDG_DATA_HOME="$HOME/.local/share"
    ${pkgs.opencode-pinned}/bin/opencode --version > version.txt
    test -s version.txt
    touch $out
  '';
}
// lib.optionalAttrs (system == "aarch64-darwin") {
  # fenix's pinned rust toolchain does not evaluate on the other systems.
  opencode-nono-fixture =
    pkgs.runCommand "opencode-nono-fixture"
      {
        nativeBuildInputs = [
          pkgs.nix
          pkgs.nodejs
        ];
        OPENCODE_NONO_RENDER = renderJson;
        OPENCODE_NONO_PROFILES_DIR = profilesDir;
        OPENCODE_NONO_LAUNCHERS = nonoFixtures.launchersJson;
        OPENCODE_NONO_VALIDATE_BIN = nonoFixtures.validateBin;
        OPENCODE_NONO_REAL_LAUNCHER = nonoFixtures.realLauncherBin;
      }
      ''
        export HOME=$(mktemp -d)
        export NIX_CONFIG="experimental-features = nix-command flakes"
        node --test ${root}/tests/opencode-nono/
        touch $out
      '';

  opencode-nono-validate-check =
    let
      validate = pkgs.callPackage ../scripts/opencode-nono-validate.nix { };
    in
    pkgs.runCommand "opencode-nono-validate-check" { } ''
      export HOME=$(mktemp -d)
      export XDG_CONFIG_HOME="$HOME/.config"
      export XDG_CACHE_HOME="$HOME/.cache"
      export XDG_DATA_HOME="$HOME/.local/share"
      export XDG_STATE_HOME="$HOME/.local/state"

      ${validate}/bin/opencode-nono-validate --help 2> help.txt
      test -s help.txt
      ${validate}/bin/opencode-nono-validate --version 2> /dev/null
      touch $out
    '';
}
