{
  pkgs,
  home-manager,
  system,
  nixpkgs,
  overlay,
  upstreamVersion,
}:
let
  inherit (pkgs) lib;

  package = pkgs.agentmemory;
  engine = pkgs.iii-engine;
  obsidian = pkgs.obsidian-importer-deps;

  linuxGateRejected =
    !(builtins.tryEval (
      builtins.seq
        (import nixpkgs {
          system = "aarch64-linux";
          config.allowUnfree = true;
          overlays = [ overlay ];
        }).iii-engine
        true
    )).success;

  packageMetadata = pkgs.writeText "agentmemory-package-metadata.json" (
    builtins.toJSON {
      packages = {
        inherit (package)
          pname
          version
          sourceRevision
          iiiVersion
          iiiRevision
          ;
        inherit upstreamVersion;
        patches = map (patch: builtins.baseNameOf (toString patch)) package.patches;
        npmDepsName = package.npmDeps.name;
        npmConfigHookName = package.npmConfigHook.name;
        nativeBuildInputs = map (input: input.name or "") package.nativeBuildInputs;
      };
      engine = {
        inherit (engine)
          pname
          version
          sourceRevision
          system
          ;
        platforms = lib.sort (a: b: a < b) (engine.meta.platforms or [ ]);
        sourceUrl = builtins.head engine.src.urls;
        inherit linuxGateRejected;
      };
      obsidian = {
        inherit (obsidian) pname version;
        sourceDirectory = builtins.baseNameOf (toString obsidian.src);
      };
    }
  );

  fixturePackage = pkgs.runCommand "agentmemory-fixture" { } ''
    mkdir -p "$out/bin" "$out/lib/node_modules/@agentmemory/agentmemory/plugin/opencode"
    printf '#!/bin/sh\nexit 0\n' > "$out/bin/agentmemory"
    chmod +x "$out/bin/agentmemory"
    printf 'export const AgentmemoryCapturePlugin = {};\n' > "$out/lib/node_modules/@agentmemory/agentmemory/plugin/opencode/agentmemory-capture.ts"
  '';

  mkFixture =
    enable:
    home-manager.lib.homeManagerConfiguration {
      pkgs = pkgs.extend (_final: _prev: { agentmemory = fixturePackage; });
      modules = [
        ../modules/agentmemory.nix
        {
          home.username = "agentmemory-fixture";
          home.homeDirectory = "/Users/agentmemory-fixture";
          home.stateVersion = "26.05";
          programs.agentmemory = lib.mkIf enable {
            enable = true;
            dataDir = "/tmp/agentmemory-fixture/data";
            runtimeDir = "/tmp/agentmemory-fixture/runtime";
            logDir = "/tmp/agentmemory-fixture/logs";
            restPort = 35111;
            streamPort = 35112;
            viewerPort = 35113;
            enginePort = 61134;
            bm25MaxEntries = 1234;
            bm25PersistMaxEntries = 567;
            bearerReference = "fixture-bearer";
          };
        }
      ];
    };

  summarize =
    config:
    let
      cfg = config.programs.agentmemory;
      settingsPath = "${cfg.runtimeDir}/.env";
      pluginPath = "opencode/plugins/agentmemory-capture.ts";
      agent = config.launchd.agents.agentmemory or null;
      reaper = config.launchd.agents.agentmemory-session-reaper or null;
    in
    {
      inherit (cfg) enable;
      packages = map (candidate: candidate.name or "") config.home.packages;
      inherit settingsPath;
      settings = config.home.file.${settingsPath}.text or null;
      launchd = lib.mapNullable (a: {
        label = a.config.Label;
        programArguments = map toString a.config.ProgramArguments;
        runAtLoad = a.config.RunAtLoad;
        keepAlive = a.config.KeepAlive;
        workingDirectory = toString a.config.WorkingDirectory;
        environment = a.config.EnvironmentVariables;
      }) agent;
      pluginSource = lib.mapNullable (file: toString file.source) (
        config.xdg.configFile.${pluginPath} or null
      );
      reaperLabel = lib.mapNullable (r: r.config.Label) reaper;
      reaperProgramArguments = lib.mapNullable (r: map toString r.config.ProgramArguments) reaper;
    };

  moduleRender = pkgs.writeText "agentmemory-module-render.json" (
    builtins.toJSON {
      enabled = summarize (mkFixture true).config;
      disabled = summarize (mkFixture false).config;
    }
  );

  importer = pkgs.callPackage ../scripts/agentmemory-import-obsidian.nix {
    bearerReference = "fixture-bearer";
    restEndpoint = "http://127.0.0.1:3111";
    keychainPath = null;
  };
in
{
  agentmemory-package-fixture =
    pkgs.runCommand "agentmemory-package-fixture"
      {
        nativeBuildInputs = [ pkgs.nodejs ];
        AGENTMEMORY_AREA_ROOT = ../.;
        AGENTMEMORY_AREA_SYSTEM = system;
        AGENTMEMORY_PACKAGE_METADATA = packageMetadata;
      }
      ''
        node --test ${../tests/package-contract.test.js}
        touch "$out"
      '';

  agentmemory-module-fixture =
    pkgs.runCommand "agentmemory-module-fixture"
      {
        nativeBuildInputs = [ pkgs.nodejs ];
        AGENTMEMORY_MODULE_RENDER = moduleRender;
      }
      ''
        node --test ${../tests/module-render.test.js}
        touch "$out"
      '';

  agentmemory-importer-fixture =
    pkgs.runCommand "agentmemory-importer-fixture"
      {
        nativeBuildInputs = with pkgs; [
          coreutils
          gnugrep
          python3
        ];
        importer = "${importer}/bin/agentmemory-import-obsidian";
      }
      ''
        export HOME=$(mktemp -d)
        work="$HOME/work"
        mkdir -p "$work/vault/memories"
        printf '# Note\n\nBody\n' > "$work/vault/memories/note.md"

        "$importer" --help > "$work/help.txt"
        grep -q 'Usage: agentmemory-import-obsidian' "$work/help.txt" && grep -q -- '--dry-run' "$work/help.txt"

        printf '#!/bin/sh\necho invoked >> "$SECURITY_LOG"\nexit 1\n' > "$work/security"
        chmod +x "$work/security"
        export SECURITY_LOG="$work/security.log"
        export AGENTMEMORY_IMPORT_SECURITY_BIN="$work/security"

        "$importer" "$work/vault" --dry-run > "$work/report.json"
        test ! -e "$SECURITY_LOG"
        python3 -c 'import json, sys; report = json.load(open(sys.argv[1])); assert report["dryRun"] is True; assert report["counts"] == {"discovered": 1, "eligible": 1, "imported": 0, "alreadyPresent": 0, "skipped": 0, "failed": 0}; assert report["batches"] == {"submitted": 0, "succeeded": 0, "failed": 0}' "$work/report.json"

        grep -q 'find-generic-password -s mcpproxy -a fixture-bearer' "$importer" && grep -q 'obsidian-importer-deps' "$importer" && grep -q 'agentmemory-import-obsidian.ts' "$importer"
        touch "$out"
      '';
}
