# Root composition entry: host, app, package, and check assembly for the
# flake. `flake.nix` keeps the static input graph and delegates here (spec
# flake-repository-layout, task 47). Relative paths are from `flake/`.
{
  self,
  nixpkgs,
  inputs,
}:
let
  inherit (self) outputs;

  # aarch64-linux is the fabro Lima guest/sandbox host. Its devShell
  # supplies prek and the pinned fabro CLI (for `fabro validate`), and
  # its check set is the platform-agnostic one; the Darwin-host checks
  # are gated out below. The darwin systems remain first because every
  # host configuration lives there.
  systems = [
    "aarch64-darwin"
    "aarch64-linux"
  ];

  # Systems with a pinned upstream fabro release artifact
  # (flakes/fabro/overlays/fabro.nix): the dev shell CLI and `fabro validate` check.
  fabroSystems = [
    "aarch64-darwin"
    "aarch64-linux"
  ];

  # macOS systems: hosts, Home Manager modules, and checks that depend on
  # Darwin-only packages or the personal host configuration.
  darwinSystems = [
    "aarch64-darwin"
  ];

  forAllSystems = nixpkgs.lib.genAttrs systems;

  compat = import ./compat.nix;

  treefmtEval = forAllSystems (
    system:
    inputs.treefmt-nix.lib.evalModule nixpkgs.legacyPackages.${system} {
      projectRootFile = "flake.nix";
      programs.nixfmt.enable = true;
    }
  );

in
{
  formatter = forAllSystems (system: treefmtEval.${system}.config.build.wrapper);

  # Public, reusable Fly app surface for consumer flakes (spec
  # nix-module-for-fly-io-app): the declaration module, the named-app
  # generator, and the derivation-image helper, re-exported from the Fly
  # area. The Linux deployment runtime is exported separately as
  # `packages.<system>.fly-app-deploy`, so a consumer passes the module's
  # token-free app specifications to one `deploy-<app>` command per app
  # without importing repository sources.
  lib = {
    inherit (inputs.area-fly.lib) flyAppModule mkFlyAppImage mkFlyApps;
  };

  apps = forAllSystems (
    system:
    let
      # App-local CLI bindings that still import repository scripts use
      # this package set. Some depend on unfree tools (`_1password-cli`,
      # ...), so flake-app context opts in explicitly; the
      # darwinConfigurations do the same through their `nixpkgs.config`
      # block. Custom overlays are applied so the area overlay packages
      # (consumed by the Home Manager modules and script wrappers) stay
      # reachable from app bindings.
      pkgs = import nixpkgs {
        inherit system;
        config.allowUnfree = true;
        overlays = [ outputs.overlays.custom-packages ];
      };
      mcpPackages = inputs.area-mcp.packages.${system};

      # Fly app declarations build images for the Fly target, so evaluate
      # derivation-backed images against an x86_64-linux package set with
      # the pinned snapshotter overlay. Deploy commands remain host-native.
      flyImagePkgs = import nixpkgs {
        system = "x86_64-linux";
        config.allowUnfree = true;
        overlays = [
          inputs.nix-snapshotter.overlays.default
          outputs.overlays.custom-packages
        ];
      };

      # Test-only root Nixtest case registry (spec nixtest-root-contracts,
      # task 1). Only the companion app is published here; selecting or
      # listing it does not evaluate another family's host modules or probe.
      rootNixtest = import ../checks/lib/nixtest-root.nix {
        inherit pkgs;
        adapter = inputs.area-nixtest-support.lib.adapter {
          inherit pkgs;
          inherit (inputs) nixtest;
        };
        companionPackage = inputs.area-nixtest-support.packages.${system}.nixtest-companion;
        inherit (import ../tests/nixtest-migration/root/families.nix) cases companions;
      };
      rootLitellmCatalog = import ../checks/lib/nixtest-root-litellm-catalog.nix {
        inherit pkgs;
      };
      rootLitellmService = import ../checks/lib/nixtest-root-litellm-service.nix {
        inherit pkgs;
      };
      rootGitMcpSigning = import ../checks/lib/nixtest-root-git-mcp-signing.nix {
        inherit pkgs;
      };
    in
    {
      nixtest-eval-root-registration = {
        type = "app";
        program = "${rootNixtest.apps.registration}";
      };
      nixtest-eval-root-litellm-catalog = {
        type = "app";
        program = "${rootLitellmCatalog}";
      };
      nixtest-eval-root-litellm-service = {
        type = "app";
        program = "${rootLitellmService}";
      };
      nixtest-eval-root-git-mcp-signing = {
        type = "app";
        program = "${rootGitMcpSigning}";
      };
      git-cache-clone = {
        type = "app";
        program = "${inputs.area-home-base.packages.${system}.git-cache-clone}/bin/git-cache-clone";
      };
      git-clone-isolation = {
        type = "app";
        program = "${inputs.area-home-base.packages.${system}.git-cache-clone}/bin/git-cache-clone";
      };
      sync-sops-nix-from-1password = {
        type = "app";
        program = "${
          self.packages.${system}.sync-sops-nix-from-1password
        }/bin/sync-sops-nix-from-1password";
      };
      mcp-verify-secrets = {
        type = "app";
        program = "${mcpPackages.mcp-verify-secrets}/bin/mcp-verify-secrets";
      };
      git-mcp-secure-enclave-acceptance = {
        type = "app";
        program = "${mcpPackages.git-mcp-secure-enclave-acceptance}/bin/git-mcp-secure-enclave-acceptance";
      };
    }
    # Declared Fly apps (spec nix-module-for-fly-io-app): each entry in
    # `fly-apps/` becomes a `deploy-<name>` flake app backed by the
    # deployment runtime for the caller's ARM host. The app specification
    # and launcher use this host-native package set; derivation-backed
    # images target x86_64-linux for Fly Machines.
    // pkgs.lib.optionalAttrs (system == "aarch64-linux" || system == "aarch64-darwin") (
      outputs.lib.mkFlyApps {
        pkgs = flyImagePkgs;
        inherit (flyImagePkgs) lib;
        deployPkgs = pkgs;
        appModules = import ../fly-apps;
        deployProgram = self.packages.${system}.fly-app-deploy;
      }
    )
  );

  checks = forAllSystems (
    system:
    let
      # Import nixpkgs WITH the overlay chain used by host configs so
      # package-level checks can evaluate custom packages that depend on
      # `pkgs.unstable` (for example `pkgs.unstable.foo`) without a
      # switched host.
      pkgs = import nixpkgs {
        inherit system;
        config.allowUnfree = true;
        overlays = [
          outputs.overlays.unstable-packages
          outputs.overlays.custom-packages
        ];
      };
      agentMemoryPackage = pkgs.agentmemory;

      # Root-only repository checks. The bodies live in
      # `checks/repo.nix`; the sources, package set, treefmt eval, and
      # Fabro flake data are supplied here so every moved check keeps
      # its original inputs and platform gate.
      repoChecks = import ../checks/repo.nix {
        inherit pkgs system self;
        src = ../.;
        fabroSrc = ../.fabro;
        treefmtEval = treefmtEval.${system};
        gitHooks = inputs.git-hooks;
        fabroOverlay = outputs.overlays.fabro;
        inherit (inputs) nixtest;
      };

      desktopIntegration = import ../checks/integration/desktop.nix {
        inherit pkgs;
        renderHammerspoon = inputs.area-macos-desktop.lib.renderHammerspoon {
          inherit (pkgs) lib;
        };
      };

      deskflowIntegration = import ../checks/integration/deskflow.nix {
        inherit pkgs;
      };

      rootLimaIntegration = import ../checks/integration/root-lima.nix {
        inherit pkgs;
        inherit (inputs) nixtest;
      };

      rootPersonalTailscaleIntegration = import ../checks/integration/root-personal-tailscale.nix {
        inherit pkgs;
        inherit (inputs) nixtest;
      };

      rootLitellmCatalogIntegration = import ../checks/integration/root-litellm-catalog.nix {
        inherit pkgs;
        inherit (inputs) nixtest;
      };

      rootGitMcpSigningIntegration = import ../checks/integration/root-git-mcp-signing.nix {
        inherit pkgs;
        inherit (inputs) nixtest;
      };

      rootAgentMemoryMatrixIntegration = import ../checks/integration/root-agentmemory-matrix.nix {
        inherit pkgs;
        inherit (inputs) nixtest;
      };

      rootPiIntegration = import ../checks/integration/root-pi.nix {
        inherit pkgs;
        inherit (inputs) nixtest;
      };

      rootGhStackIntegration = import ../checks/integration/root-gh-stack.nix {
        inherit pkgs;
        inherit (inputs) nixtest;
      };

      rootGrepAppIntegration = import ../checks/integration/root-grep-app.nix {
        inherit pkgs;
        inherit (inputs) nixtest;
      };

      rootAstGrepIntegration = import ../checks/integration/root-ast-grep.nix {
        inherit pkgs;
        inherit (inputs) nixtest;
      };

      rootFlySourceIntegration = import ../checks/integration/root-fly-source.nix {
        inherit pkgs;
        inherit (inputs) nixtest;
      };

      sqliteBackupVerifyIntegration = import ../checks/integration/sqlite-backup-verify.nix {
        inherit
          pkgs
          inputs
          system
          ;
      };

      sysupdateRsyncIngressHostWiring = import ../checks/integration/sysupdate-rsync-ingress.nix {
        inherit pkgs;
        inherit (self) nixosConfigurations;
      };

      # Nixvim checks (only available on aarch64-darwin where darwin configs
      # exist).
      nixvimTests =
        if system == "aarch64-darwin" then
          let
            hmConfig = self.darwinConfigurations."Brandons-MacBook-Pro".config.home-manager.users.brandonmcnama;
            nvimPackage = hmConfig.programs.nixvim.build.package;
            testDir = ../flakes/nixvim/tests;
          in
          {
            # Tier 1: Smoke test — does nvim start without errors?
            nixvim-smoke = hmConfig.programs.nixvim.build.test;

            # Nix-level regression guard for the nvim-treesitter-textobjects
            # main-branch migration. A runtime keymap-existence test is not
            # viable here — this config's `programs.nixvim.keymaps` do not
            # register under `nvim --headless` — so assert at eval time that
            # the textobject keymaps are declared in `programs.nixvim.keymaps`
            # on both hosts. A regression to the inert
            # `plugins.treesitter-textobjects.settings.{select,move}` form
            # drops these entries (they land on a different option) and fails
            # this check.
            nixvim-textobjects-keymaps =
              let
                expectedKeys = [
                  "af"
                  "if"
                  "ac"
                  "ic"
                  "aa"
                  "ia"
                  "]m"
                  "]]"
                  "[m"
                  "[["
                ];
                checkHost =
                  hostName:
                  let
                    keymaps =
                      self.darwinConfigurations.${hostName}.config.home-manager.users.brandonmcnama.programs.nixvim.keymaps;
                    missing = builtins.filter (key: !(builtins.any (k: (k.key or null) == key) keymaps)) expectedKeys;
                  in
                  pkgs.lib.assertMsg (missing == [ ])
                    "treesitter-textobjects keymaps missing from programs.nixvim.keymaps on ${hostName}: ${pkgs.lib.concatStringsSep " " missing}. The main-branch keymap API regressed (likely back to the inert plugins.treesitter-textobjects.settings.{select,move} form).";
              in
              assert checkHost "Brandons-MacBook-Pro";
              pkgs.runCommand "nixvim-textobjects-keymaps" { } ''
                printf 'treesitter-textobjects keymaps declared on the personal host\n' > $out
              '';

            # Tier 2: Config assertions — plugins, keybindings, settings, LSP config
            nixvim-config =
              pkgs.runCommand "nixvim-config"
                {
                  nativeBuildInputs = [ nvimPackage ];
                }
                ''
                  export HOME=$(mktemp -d)
                  nvim --headless -c "luafile ${testDir}/run-tier2.lua" 2>&1
                  touch $out
                '';

            # Tier 3: Integration tests — LSP attachment, format-on-save, diagnostics
            nixvim-integration =
              pkgs.runCommand "nixvim-integration"
                {
                  nativeBuildInputs = [
                    nvimPackage
                    pkgs.git
                    pkgs.nixd
                    pkgs.lua-language-server
                    pkgs.bash-language-server
                    pkgs.nixfmt
                    pkgs.shfmt
                    pkgs.stylua
                  ];
                }
                ''
                  export HOME=$(mktemp -d)
                  mkdir -p $HOME/test && cd $HOME/test
                  git init -q
                  git config user.email "test@test.com"
                  git config user.name "test"
                  cp -r ${testDir}/fixtures/* .
                  git add . && git commit -q -m "init"
                  nvim --headless -c "luafile ${testDir}/run-tier3.lua" 2>&1
                  touch $out
                '';
          }
        else
          { };

      # Hammerspoon checks, gated to aarch64-darwin (the darwin app bundle
      # is built there, mirroring nixvimTests). Established as its own
      # binding so later verification tasks extend it with the renderer,
      # semantic, and host-wiring checks. The package check builds the
      # signed bundle and asserts the launchable binary + docs.json exist,
      # with no host switch or Accessibility grant (Req 4.1, 4.4).
      hammerspoonChecks = pkgs.lib.optionalAttrs (system == "aarch64-darwin") (
        let
          mkSemanticCheck = inputs.area-macos-desktop.lib.mkHammerspoonSemanticCheck {
            inherit pkgs;
            inherit (pkgs) lib;
          };
          areaChecks = inputs.area-macos-desktop.checks.${system};
          deskflowProcessSnapshot = inputs.area-macos-desktop.lib.mkDeskflowProcessSnapshot pkgs;
          timezoneMenubarTimezones = [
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
          renderDeskflowWatchdog = inputs.area-macos-desktop.lib.renderDeskflowWatchdog {
            trustedSnapshotHelper = deskflowProcessSnapshot;
          };
          watchdogIntegration = import ../checks/integration/watchdog.nix {
            inherit pkgs;
          };
        in
        {
          # The fixture-only suites moved to the area; these published
          # names alias the area checks in the root pin context and keep
          # their original aarch64-darwin gate.
          inherit (areaChecks)
            hammerspoon-package
            hammerspoon-deskflow-watchdog-tests
            hammerspoon-deskflow-watchdog-render
            hammerspoon-deskflow-watchdog-semantic
            hammerspoon-config-semantic
            hammerspoon-config-semantic-rejects-bogus
            hammerspoon-caffeinate-semantic
            hammerspoon-brightness-ac-semantic
            hammerspoon-timezone-menubar-tests
            hammerspoon-timezone-menubar-semantic
            ;

          # Live mic-mute semantic check — design "Components and Interfaces →
          # Verification → #### Verification" `hammerspoon-mic-mute-semantic`
          # bullet. Feeds the personal host `home.hammerspoon` cfg (now
          # carrying the ⌃⌘⇧F12 binding + the mic-mute.lua extraConfig) through
          # the framework's real `mkSemanticCheck` gate. Building it proves the
          # mic-mute Lua references only existing `hs` symbols (Req 6.1);
          # aarch64-gated and host-free, with no Hammerspoon install, run, or
          # Accessibility grant (Req 6.3). The fixture-only checks live in
          # the area.
          hammerspoon-mic-mute-semantic = mkSemanticCheck {
            inherit
              (self.darwinConfigurations."Brandons-MacBook-Pro".config.home-manager.users.brandonmcnama.home.hammerspoon
              )
              keybindings
              extraConfig
              reloadOnConfigChange
              ;
          };

          # Hammerspoon base and consumer host assertions live in the root
          # integration helper; the real personal host declaration is the
          # explicit subject and the selectors keep their aarch64-darwin
          # gate.
          hammerspoon-host-wiring = desktopIntegration.mkHammerspoonHostWiring {
            hostName = "Brandons-MacBook-Pro";
            personalHost = self.darwinConfigurations."Brandons-MacBook-Pro".config;
          };

          hammerspoon-mic-mute-wiring = desktopIntegration.mkHammerspoonMicMuteWiring {
            hostName = "Brandons-MacBook-Pro";
            personalHost = self.darwinConfigurations."Brandons-MacBook-Pro".config;
          };

          hammerspoon-caffeinate-wiring = desktopIntegration.mkHammerspoonCaffeinateWiring {
            hostName = "Brandons-MacBook-Pro";
            personalHost = self.darwinConfigurations."Brandons-MacBook-Pro".config;
          };

          hammerspoon-timezone-menubar-wiring = desktopIntegration.mkHammerspoonTimezoneMenubarWiring {
            hostName = "Brandons-MacBook-Pro";
            personalHost = self.darwinConfigurations."Brandons-MacBook-Pro".config;
            expectedTimezones = timezoneMenubarTimezones;
          };

          hammerspoon-deskflow-watchdog-wiring = watchdogIntegration.mkHammerspoonDeskflowWatchdogWiring {
            definitionSource = inputs.area-macos-desktop.homeManagerModules.hammerspoon-deskflow-watchdog;
            inherit
              deskflowProcessSnapshot
              renderDeskflowWatchdog
              self
              ;
          };
        }
      );

      # Deskflow checks (deskflow-config spec tasks 4.1/4.2; design
      # "#### flake.nix checks (aarch64-darwin)" and "## Testing
      # Strategy"). `deskflow-render` is host-free: the fixture/render
      # proof lives with the `macos-desktop` area and never reads a host
      # configuration. `deskflow-host-wiring` consumes the actual
      # personal host with its enabled path forced on, through the root
      # integration helper. Both selectors keep their aarch64-darwin
      # gate.
      deskflowChecks = pkgs.lib.optionalAttrs (system == "aarch64-darwin") {
        deskflow-render = inputs.area-macos-desktop.checks.${system}.deskflow-render;

        deskflow-host-wiring = deskflowIntegration.mkDeskflowHostWiring {
          hostName = "Brandons-MacBook-Pro";
          personalHost =
            (self.darwinConfigurations."Brandons-MacBook-Pro".extendModules {
              modules = [
                {
                  home-manager.users.brandonmcnama.home.deskflow.enable = pkgs.lib.mkForce true;
                }
              ];
            }).config;
          expectedRole = "server";
        };
      };

      agentMemoryChecks = pkgs.lib.optionalAttrs (system == "aarch64-darwin") {
        # Focused root Nixtest AgentMemory matrix and package-selection
        # contract (spec nixtest-root-contracts, task 2.11). The subjects are
        # the actual personal Home Manager configuration and the same host
        # extended with AgentMemory disabled, plus the actual root package
        # selection and declarative flake/overlay sources. Package contents,
        # activation, and importer runtime failures stay in the legacy
        # runtime suite above.
        nixtest-root-agentmemory-matrix =
          let
            personalHost = self.darwinConfigurations."Brandons-MacBook-Pro";
            personal = personalHost.config.home-manager.users.brandonmcnama;
          in
          rootAgentMemoryMatrixIntegration {
            inherit personal;
            disabled =
              (personalHost.extendModules {
                modules = [
                  {
                    home-manager.users.brandonmcnama.programs.agentmemory.enable = pkgs.lib.mkForce false;
                  }
                ];
              }).config.home-manager.users.brandonmcnama;
            inherit agentMemoryPackage;
            overlayPackage = pkgs.agentmemory;
            upstreamVersion = inputs.agentmemory.packages.aarch64-darwin.agentmemory.version;
            iiiEnginePackage = pkgs.iii-engine;
            src = ../.;
          };
      };

      # Offline gh-stack-mcp verification (tasks 3.4 and 5). The nested host
      # evaluator disables unrelated Shopify-only skill and extension
      # sources so it does not fetch private repositories. The package
      # output remains a dependency, while the explicit vendored Go test
      # covers all packages. Node renders both hosts, exercises proxy
      # routing and failure isolation against local stdio fixtures, and
      # checks the operator runbook without contacting live GitHub
      # (Req 1.1, 1.6, 8.5-8.6, 9.7-9.9, 10.11-10.12, 11.1-11.4).
      ghStackMcpChecks = pkgs.lib.optionalAttrs (system == "aarch64-darwin") (
        let
          personalConfig =
            self.darwinConfigurations."Brandons-MacBook-Pro".config.home-manager.users.brandonmcnama;
          ghStackSource = personalConfig.home.mcp.extraServers.gh-stack-mcp or { };
          ghStackSourceCommand = ghStackSource.command or "";
          ghStackExtensions = builtins.filter (
            extension: (extension.pname or "") == "gh-stack"
          ) personalConfig.programs.gh.extensions;
          hostRender = pkgs.writeText "gh-stack-mcp-host-render.json" (
            builtins.toJSON {
              personal = {
                sourceCommand = builtins.unsafeDiscardStringContext ghStackSourceCommand;
                sourcePackagePath =
                  if ghStackSource ? command then
                    builtins.dirOf (builtins.dirOf (builtins.unsafeDiscardStringContext ghStackSourceCommand))
                  else
                    "";
                ghStackExtensions = map (extension: {
                  pname = extension.pname or null;
                  version = extension.version or null;
                  storePath = builtins.unsafeDiscardStringContext (toString extension);
                }) ghStackExtensions;
                ghStackWrapperPath = builtins.unsafeDiscardStringContext ghStackSourceCommand;
              };
            }
          );
        in
        {
          gh-stack-mcp =
            pkgs.runCommand "gh-stack-mcp"
              {
                nativeBuildInputs = [
                  pkgs.git
                  pkgs.go_1_26
                  pkgs.nix
                  pkgs.nodejs
                  pkgs.gh-stack-mcp
                  pkgs.mcpproxy-go
                ];
                goModules = pkgs.gh-stack-mcp.goModules;
                GH_STACK_MCP_OFFLINE_HOST_RENDER = "1";
                GH_STACK_MCP_PACKAGE_PATH = pkgs.gh-stack-mcp;
                MCPPROXY_PACKAGE_PATH = pkgs.mcpproxy-go;
                GH_STACK_MCP_HOST_RENDER_FILE = hostRender;
                GH_STACK_MCP_WRAPPER_SOURCE = ghStackSourceCommand;
              }
              ''
                export HOME="$(mktemp -d)"
                export NIX_CONFIG="experimental-features = nix-command flakes"
                export GOPROXY=off
                export GOSUMDB=off
                export GOTOOLCHAIN=local
                mkdir -p source/flakes/mcp/pkgs source/flakes/mcp/tests \
                  source/flakes/mcp/checks source/tests source/docs
                cp -R ${../flakes/mcp/pkgs/gh-stack-mcp} \
                  source/flakes/mcp/pkgs/gh-stack-mcp
                cp -R ${../flakes/mcp/tests/gh-stack-mcp} \
                  source/flakes/mcp/tests/gh-stack-mcp
                cp ${../flakes/mcp/flake.nix} source/flakes/mcp/flake.nix
                cp ${../flakes/mcp/checks/default.nix} \
                  source/flakes/mcp/checks/default.nix
                cp -R ${../tests/gh-stack-mcp} source/tests/gh-stack-mcp
                cp ${../docs/gh-stack-mcp.md} source/docs/gh-stack-mcp.md
                chmod -R u+w source
                mkdir -p source/flakes/mcp/pkgs/gh-stack-mcp/vendor
                cp -R "$goModules"/. source/flakes/mcp/pkgs/gh-stack-mcp/vendor/
                chmod -R u+w source/flakes/mcp/pkgs/gh-stack-mcp/vendor
                cd source
                pids=()
                (
                  cd flakes/mcp/pkgs/gh-stack-mcp
                  go test -mod=vendor ./...
                ) &
                pids+=("$!")
                node --test tests/gh-stack-mcp/hm-render.test.js &
                pids+=("$!")
                node --test flakes/mcp/tests/gh-stack-mcp/proxy-contract.test.js &
                pids+=("$!")
                node --test tests/gh-stack-mcp/runbook.test.js &
                pids+=("$!")
                status=0
                for pid in "''${pids[@]}"; do
                  if ! wait "$pid"; then
                    status=1
                  fi
                done
                if [ "$status" -ne 0 ]; then
                  exit "$status"
                fi
                touch "$out"
              '';
        }
      );

      # The consumer fixture consumes the repository's public `lib` and
      # `packages.<system>.fly-app-deploy` outputs, exactly as an external
      # flake would. Evaluating its `outputs` here keeps `nix flake check`
      # pure (a `path:` flake reference is unlocked) while still building
      # the fixture's declared-app selection check. The same fixture emits
      # an existing-image-only app set on both supported ARM systems, so
      # the Darwin check needs no Linux image build.
      flyAppGeneratorCheck =
        ((import ../tests/fly-app/fixture/flake.nix).outputs {
          inherit self;
          inherit (inputs) nixpkgs;
          repo = self;
        }).checks.${system}.fly-app-generator;
    in
    # Compose the root check set through the checked merger. The legacy
    # inline block remains the origin `legacy`, so a duplicate between it
    # and an area origin fails with the selector and both origins instead
    # of being silently shadowed. Missing published selectors are the
    # separate `flake-layout-baseline` gate, not a composition-time
    # `expected` list.
    compat.composeRoot {
      legacy = rec {
        # Task 12 moved the root-only repository checks to
        # `checks/repo.nix`; the remaining inline block stays root-owned.
        /*nixfmt:disable*/
      # The Git isolation module moved to the home-base area, so its
      # standalone suite renders an area-local fixture. This root check
      # keeps the original production-wiring assertion against the actual
      # personal host declaration (spec flake-repository-layout, task 15;
      # Requirements 3.1, 4.1, 4.2).
      git-clone-isolation-host =
        let
          hmConfig =
            self.darwinConfigurations."Brandons-MacBook-Pro".config.home-manager.users.brandonmcnama;
          gci = hmConfig.programs.git-clone-isolation;
          packageNames = map (pkg: pkg.name or pkg.pname or "") hmConfig.home.packages;
          report = ''
            host=Brandons-MacBook-Pro
            enabled=${pkgs.lib.boolToString gci.enable}
            packageInHomePackages=${pkgs.lib.boolToString (builtins.elem "git-cache-clone" packageNames)}
            cacheRoot=${gci.cacheRoot}
            cloneRoot=${gci.cloneRoot}
            defaultBranch=${gci.defaultBranch}
          '';
        in
        assert pkgs.lib.assertMsg gci.enable
          "git-clone-isolation-host: the personal profile must enable programs.git-clone-isolation";
        assert pkgs.lib.assertMsg (builtins.elem "git-cache-clone" packageNames)
          "git-clone-isolation-host: the personal profile must install the git-cache-clone wrapper";
        assert pkgs.lib.assertMsg (gci.cacheRoot == "${hmConfig.xdg.stateHome}/git-clone-isolation")
          "git-clone-isolation-host: cacheRoot must derive from xdg.stateHome";
        assert pkgs.lib.assertMsg (gci.cloneRoot == "${hmConfig.home.homeDirectory}/scratch")
          "git-clone-isolation-host: cloneRoot must derive from home.homeDirectory";
        assert pkgs.lib.assertMsg (gci.defaultBranch == "main")
          "git-clone-isolation-host: default branch must stay main";
        pkgs.runCommand "git-clone-isolation-host" { inherit report; } ''
          printf '%s\n' "$report" > $out
        '';

      # Focused root Nixtest Lima contract (spec nixtest-root-contracts, task
      # 2.2). The disabled/enabled Mac-guest fixtures use the locked
      # home-manager and nixpkgs inputs plus the real lima-mac-guest module; the
      # personal host instantiates no Lima guest, so the module is rendered
      # standalone.
      nixtest-root-lima =
        rootLimaIntegration {
          homeManager = inputs.home-manager;
          inherit (inputs) nixpkgs;
          unstableOverlay = outputs.overlays.unstable-packages;
          macGuestModule = ../flakes/builders/modules/lima-mac-guest.nix;
          guestSystem = "aarch64-darwin";
        };

      # Focused root Nixtest personal Tailscale contract (spec
      # nixtest-root-contracts, task 2.4). The subject is the actual personal
      # Home Manager configuration reached through the common imports; the
      # root projection only witnesses the flake host presence. No host is
      # activated and no secret or live service is read.
      nixtest-root-personal-tailscale =
        let
          personalHost = self.darwinConfigurations."Brandons-MacBook-Pro";
        in
        rootPersonalTailscaleIntegration {
          root = {
            inherit (self) darwinConfigurations;
          };
          personal = personalHost.config.home-manager.users.brandonmcnama;
        };

      # Focused root Nixtest LiteLLM catalog contract (spec
      # nixtest-root-contracts, task 2.5). It imports the actual production
      # catalog evaluator with the locked nixpkgs `lib` and runs the positive
      # weight/order/real-catalog controls. The fixed negative fixtures are
      # evaluated by the lazy app `nixtest-eval-root-litellm-catalog`.
      nixtest-root-litellm-catalog = rootLitellmCatalogIntegration {
        catalogPath = ../flakes/litellm/catalog.nix;
        catalogLib = nixpkgs.lib;
      };

      # The iii/AgentMemory isolation cross-check lives in the root
      # integration helper; root keeps the selector and supplies the
      # overlay chain and nixpkgs input.
      iii-agentmemory-isolation =
        import ../checks/integration/iii-agentmemory-isolation.nix {
          inherit pkgs nixpkgs;
          inherit (outputs) overlays;
        };

      # Pinned-input check for the sandbox image (nix-built-container-for-
      # default-fabro-environmen spec, task 7.1; design "Repository Checks
      # → Implementation Notes"; requirements 2.2, 2.3, 6.1, 6.2). The
      # check reads flake.lock and fails evaluation unless the root
      # `nix-snapshotter` input edge resolves to a node carrying
      # locked.rev + locked.narHash, so an unpinned image input cannot
      # ship. The area owns the script and the pure graph function; the
      # area pin fixture exercises the negative locks through the same
      # implementation.
      fabro-sandbox-pinned = import "${inputs.area-fabro-vm}/scripts/fabro-sandbox-pinned.nix" {
        inherit pkgs;
        lockFile = ../flake.lock;
      };

      litellm-service =
        let
          personalHost =
            self.darwinConfigurations."Brandons-MacBook-Pro".config.home-manager.users.brandonmcnama;
          litellmConfig = personalHost.programs.litellm;
          inherit (litellmConfig) settings;
          keychain = personalHost.home.mcp.keychainSecrets;
          catalog = inputs.area-litellm.lib.catalog;
          deployments = map (entry: {
            inherit (entry) model_name;
            id = entry.model_info.id;
            order = entry.litellm_params.order;
            weight = entry.litellm_params.weight;
            model = entry.litellm_params.model;
            apiBase = entry.litellm_params.api_base or null;
          }) settings.model_list;
          hostRender = pkgs.writeText "litellm-service-host-render.json" (
            builtins.toJSON {
              inherit (litellmConfig) enable masterKeyReference providerKeys;
              keychainNames = builtins.attrNames keychain;
              catalogClientIds = catalog.clientLogicalIds;
              catalogForwarded = catalog.forwardClientHeaders;
              catalogMaxGroupSize = catalog.maxGroupSize;
              inherit deployments;
              forwarded = settings.litellm_settings.model_group_settings.forward_client_headers_to_llm_api;
              router = settings.router_settings;
              settingsJson = builtins.toJSON settings;
            }
          );
        in
        pkgs.runCommand "litellm-service"
          {
            nativeBuildInputs = [
              pkgs.nix
              pkgs.nodejs
            ];
            LITELLM_HOST_RENDER_FILE = hostRender;
          }
          ''
            export HOME=$(mktemp -d)
            export NIX_CONFIG="experimental-features = nix-command flakes"
            mkdir -p source/tests
            cp -R ${../tests/litellm-service} source/tests/litellm-service
            chmod -R u+w source
            cd source
            node --test tests/litellm-service/
            touch $out
          '';

      litellm-affinity-bridge =
        pkgs.runCommand "litellm-affinity-bridge"
          {
            nativeBuildInputs = [ pkgs.python3 ];
          }
          ''
            mkdir -p source/flakes
            cp -R ${../flakes/litellm} source/flakes/litellm
            chmod -R u+w source
            cd source
            export PYTHONPATH=flakes/litellm
            export PYTHONDONTWRITEBYTECODE=1
            python3 -m unittest discover -s flakes/litellm/tests/affinity-bridge
            touch $out
          '';

      grep-app-mcp =
        pkgs.runCommand "grep-app-mcp"
          {
            nativeBuildInputs = [
              pkgs.nix
              pkgs.nodejs
            ];
            GREP_APP_MCP_PACKAGE_PATH = pkgs.grep-app-mcp;
            GREP_APP_MCP_LICENSE = pkgs.grep-app-mcp.meta.license.shortName;
            GREP_APP_MCP_MAIN_PROGRAM = pkgs.grep-app-mcp.meta.mainProgram;
          }
          ''
            export HOME=$(mktemp -d)
            export NIX_CONFIG="experimental-features = nix-command flakes"
            mkdir -p source/tests
            cp -R ${../tests/grep-app-mcp} source/tests/grep-app-mcp
            chmod -R u+w source
            cd source
            node --test tests/grep-app-mcp/hm-render.test.js
            touch $out
          '';

      ast-grep-mcp =
        pkgs.runCommand "ast-grep-mcp"
          {
            nativeBuildInputs = [
              pkgs.nix
              pkgs.nodejs
            ];
            AST_GREP_MCP_PACKAGE_PATH = pkgs.ast-grep-mcp;
          }
          ''
            export HOME=$(mktemp -d)
            export NIX_CONFIG="experimental-features = nix-command flakes"
            mkdir -p source/tests
            cp -R ${../tests/ast-grep-mcp} source/tests/ast-grep-mcp
            chmod -R u+w source
            cd source
            node --test tests/ast-grep-mcp/hm-render.test.js
            touch $out
          '';

      # Pre-migration compatibility baseline (spec
      # flake-repository-layout, task 1; Requirements 3.1, 3.2, 3.5, 4.1,
      # 4.4, 6.5). The committed baseline records the pre-split selectors,
      # personal-host registry/search-path aliases, representative pins,
      # CI lanes, and known runner blockers. This check fails by name when
      # a recorded selector disappears; blockers are reported separately
      # and never count as a pass. It runs offline without a switched host.
      # The engine block (task 3; Requirements 1.1, 1.3, 3.2) records the
      # personal host's stock Nix package and proves it is the exact
      # derivation from the pinned nix-stock source, not Lix. The
      # compatibility merger fixture (task 4; Requirements 2.3, 3.1, 3.3,
      # 3.4) runs here too, so no test-only selector is added to the
      # public inventory.
      flake-layout-baseline =
        let
          inventory = {
            inherit system;
            selectors = {
              checks = builtins.attrNames self.checks.${system};
              apps = builtins.attrNames self.apps.${system};
              devShells = builtins.attrNames self.devShells.${system};
              packages =
                if builtins.hasAttr system self.packages then builtins.attrNames self.packages.${system} else [ ];
              formatter = builtins.hasAttr system self.formatter;
              overlays = builtins.attrNames outputs.overlays;
              lib = builtins.attrNames outputs.lib;
            };
            hosts = {
              darwinConfigurations = builtins.attrNames self.darwinConfigurations;
              nixosConfigurations = builtins.attrNames self.nixosConfigurations;
            };
          }
          // pkgs.lib.optionalAttrs (system == "aarch64-darwin") (
            let
              host = self.darwinConfigurations."Brandons-MacBook-Pro".config;
              stock = import inputs.nix-stock { inherit system; };
              stockEngine = stock.nixVersions.nix_2_36;
              stockLock = (builtins.fromJSON (builtins.readFile ../flake.lock)).nodes.nix-stock.locked;
            in
            {
              hostWiring = {
                system = "aarch64-darwin";
                host = "Brandons-MacBook-Pro";
                hostPlatform = host.nixpkgs.hostPlatform.system;
                primaryUser = host.system.primaryUser;
                stateVersion = host.system.stateVersion;
                nixPath = host.nix.nixPath;
                registryAliases = builtins.attrNames host.nix.registry;
                searchPathAliases = builtins.filter (pkgs.lib.hasPrefix "nix/path/") (
                  builtins.attrNames host.environment.etc
                );
                nixSettings = {
                  buildUsersGroup = host.nix.settings.build-users-group;
                  experimentalFeatures = host.nix.settings.experimental-features;
                  extraSubstituters = host.nix.settings.extra-substituters;
                  extraTrustedPublicKeys = host.nix.settings.extra-trusted-public-keys;
                  maxJobs = host.nix.settings.max-jobs;
                  sandbox = host.nix.settings.sandbox;
                  trustedUsers = host.nix.settings.trusted-users;
                };
              };
              engine = {
                system = "aarch64-darwin";
                host = "Brandons-MacBook-Pro";
                packageName = host.nix.package.name;
                packageVersion = host.nix.package.version;
                packageIsLix = pkgs.lib.hasPrefix "lix-" host.nix.package.name;
                packageMatchesPinnedSource = host.nix.package.drvPath == stockEngine.drvPath;
                pinnedSourceName = stockEngine.name;
                pinnedSourceVersion = stockEngine.version;
                pinnedSourceAttr = "nixVersions.nix_2_36";
                lockedSourceRev = stockLock.rev;
              };
            }
          );
        in
        pkgs.runCommand "flake-layout-baseline-${system}"
          {
            nativeBuildInputs = [
              pkgs.nix
              pkgs.python3
            ];
            inventory = pkgs.writeText "flake-layout-inventory-${system}.json" (builtins.toJSON inventory);
            compat = ./compat.nix;
            composition = ./outputs.nix;
            rootFlake = ../flake.nix;
          }
          ''
            cp -R ${../tests/flake-layout} tests
            chmod -R u+w tests
            export PYTHONDONTWRITEBYTECODE=1
            python3 tests/baseline.test.py
            python3 tests/registry_isolation.test.py
            python3 tests/compat.test.py \
              --nix ${pkgs.nix}/bin/nix \
              --compat "$compat" \
              --flake "$composition" \
              --root-flake "$rootFlake"
            python3 tests/baseline_check.py check \
              --baseline tests/baseline.json \
              --inventory "$inventory" \
              --output "$out"
          '';

        /*nixfmt:enable*/
      };
      origins = {
        # SOPS secret-path policy for evaluated NixOS units (spec
        # no-direct-sops-unit-paths). The inventory projects paths, unit text,
        # lifecycle scripts, and the named sshd/nix-daemon indirections with
        # Nix string context discarded; the native scanner compares the result
        # with an exact baseline so new direct references fail immediately.
        # Follow-up migrations remove their entries as they land.
        security = {
          sync-sops-nix-from-1password = self.packages.${system}.sync-sops-nix-from-1password;
          no-direct-sops-unit-paths = import ../checks/integration/systemd-credentials {
            inherit pkgs nixpkgs;
            inherit (pkgs) lib;
            inherit (self) nixosConfigurations;
            sopsModule = inputs.sops-nix.nixosModules.default;
          };
          sops-single-file-per-config = import ../checks/integration/sops-single-file-per-config.nix {
            inherit pkgs self;
            inherit (pkgs) lib;
          };
          sops-store-closure = import ../checks/integration/sops-store-closure.nix {
            inherit pkgs self;
            inherit (pkgs) lib;
          };
        };
        # Root-only repository checks extracted to `checks/repo.nix`.
        # `fabro-workflows-validate` keeps its artifact gate in the
        # `fabro` origin below; the remaining selectors stay available on
        # every system, as before.
        repo = builtins.removeAttrs repoChecks [ "fabro-workflows-validate" ];
        # Area scope/lock gate (tasks 5 and 9; Requirements 2.4, 2.5, 5.1,
        # 5.2, 5.4, 6.5). Named origin so nixfmt and duplicate-origin
        # detection cover it. Every registered area supplies its check and
        # sibling-DAG inventories so the validator compares the manifest's
        # supported systems with the actual area checks.
        layout = {
          flake-layout-scope =
            let
              both = names: {
                aarch64-darwin = names;
                aarch64-linux = names;
              };

              checks = pkgs.writeText "flake-layout-checks.json" (
                builtins.toJSON {
                  agents = {
                    aarch64-linux = [ "agents-assets" ];
                  };
                  fly = {
                    aarch64-linux = [
                      "fly-app-consumer"
                      "fly-app-image"
                      "fly-app-module"
                    ];
                  };
                  audiomxd-governor.aarch64-darwin = [ "audiomxd-governor" ];
                  agentmemory = {
                    aarch64-darwin = [
                      "agentmemory-importer-fixture"
                      "nixtest-module-render"
                      "nixtest-package-contract"
                    ];
                  };
                  home-base = {
                    aarch64-darwin = [
                      "git-cache-clone"
                      "git-cache-clone-package"
                      "git-clone-isolation"
                      "git-clone-isolation-package"
                      "nixtest-git-clone-isolation"
                      "nixtest-tailscale-serve"
                      "shell-render"
                    ];
                    aarch64-linux = [
                      "git-cache-clone"
                      "git-cache-clone-package"
                      "git-clone-isolation"
                      "git-clone-isolation-package"
                      "nixtest-git-clone-isolation"
                      "nixtest-tailscale-serve"
                      "shell-render"
                    ];
                  };
                  packages = {
                    aarch64-darwin = [ "overlay-metadata" ];
                    aarch64-linux = [ "overlay-metadata" ];
                  };
                  nixvim = both [
                    "nixvim-config-fixture"
                    "nixvim-integration-fixture"
                    "nixvim-smoke-fixture"
                    "nixvim-textobjects-keymaps-fixture"
                  ];
                  macos-desktop = {
                    aarch64-darwin = [
                      "deskflow-render"
                      "hammerspoon-annotations"
                      "hammerspoon-brightness-ac-semantic"
                      "hammerspoon-caffeinate-semantic"
                      "hammerspoon-config-semantic"
                      "hammerspoon-config-semantic-rejects-bogus"
                      "hammerspoon-deskflow-watchdog-render"
                      "hammerspoon-deskflow-watchdog-semantic"
                      "hammerspoon-deskflow-watchdog-tests"
                      "hammerspoon-keybindings"
                      "hammerspoon-package"
                      "hammerspoon-timezone-menubar-semantic"
                      "hammerspoon-timezone-menubar-tests"
                      "nixtest-hammerspoon-keybindings"
                    ];
                    aarch64-linux = [
                      "deskflow-render"
                      "hammerspoon-keybindings"
                      "nixtest-hammerspoon-keybindings"
                    ];
                  };
                  sqlite-backup = {
                    aarch64-darwin = [
                      "litestream-runtime-pin"
                      "sqlite-backup-cli"
                      "sqlite-backup-tests"
                    ];
                    aarch64-linux = [
                      "litestream-runtime-pin"
                      "sqlite-backup-cli"
                    ];
                  };
                  rex = {
                    aarch64-darwin = [
                      "rex-app"
                      "rex-skill"
                    ];
                    aarch64-linux = [
                      "rex-skill"
                    ];
                  };
                  nono = both [
                    "nono-package"
                    "nono-profiles"
                  ];
                  mcp = {
                    aarch64-darwin = [
                      "github-mcp-server"
                      "git-mcp-fixture"
                      "gh-stack-mcp-fixture"
                      "nixtest-packages"
                      "nixtest-module-render"
                      "nixtest-sops-bridge"
                    ];
                    aarch64-linux = [
                      "github-mcp-server"
                      "nixtest-packages"
                      "nixtest-module-render"
                    ];
                  };
                  sdd = both [
                    "kiro-spec-cli"
                    "sdd-packages"
                  ];
                  pi = both [
                    "nixtest-module-render"
                    "pi-packages-fixture"
                  ];
                  litellm = {
                    aarch64-darwin = [
                      "litellm-affinity-bridge-fixture"
                      "litellm-catalog-fixture"
                      "litellm-gateway-fixture"
                      "litellm-home-manager-fixture"
                    ];
                    aarch64-linux = [
                      "litellm-affinity-bridge-fixture"
                      "litellm-catalog-fixture"
                      "litellm-gateway-fixture"
                      "litellm-home-manager-fixture"
                      "litellm-package-provenance"
                    ];
                  };
                  builders = both [
                    "nixtest-builder-roles"
                    "nixtest-lima-vm"
                  ];
                  fabro = both [
                    "fabro-tailscale-reconcile"
                    "nixtest-fabro-service"
                  ];
                  fabro-vm = both [
                    "boot-image-fixture"
                    "fabro-service-fixture"
                    "iii-packages"
                    "nixtest-sandbox-loader"
                    "nixtest-sandbox-pin"
                    "nixtest-sandbox-rules"
                    "sandbox-loader-fixture"
                    "sandbox-pin-fixture"
                    "sandbox-rules-fixture"
                  ];
                  nixtest-support = both [
                    "nixtest-harness"
                  ];
                }
              );
              dag = pkgs.writeText "flake-layout-dag.json" (
                builtins.toJSON {
                  builders = [
                    "packages"
                    "nixtest-support"
                  ];
                  agents = [ ];
                  fly = [ ];
                  agentmemory = [
                    "packages"
                    "nixtest-support"
                  ];
                  audiomxd-governor = [ ];
                  fabro = [
                    "packages"
                    "nixtest-support"
                  ];
                  fabro-vm = [
                    "packages"
                    "nixtest-support"
                  ];
                  home-base = [
                    "packages"
                    "nixtest-support"
                  ];
                  litellm = [ "packages" ];
                  macos-desktop = [ "nixtest-support" ];
                  mcp = [
                    "packages"
                    "nixtest-support"
                  ];
                  nixvim = [ "packages" ];
                  packages = [ ];
                  pi = [
                    "packages"
                    "agents"
                    "nono"
                    "nixtest-support"
                  ];
                  sdd = [ "packages" ];
                  sqlite-backup = [ "packages" ];
                  rex = [ ];
                  nono = [ ];
                  nixtest-support = [ ];
                }
              );
              cli = import ./test-cli/default.nix {
                pkgs = nixpkgs.legacyPackages.${system};
              };
            in
            pkgs.runCommand "flake-layout-scope-${system}"
              {
                nativeBuildInputs = [ self.packages.${system}.nix-config ];
              }
              ''
                # Building the live test derivation runs the repository layout
                # assertions against the full tracked checkout.
                : "${cli.liveTests}"
                nix-config flake-scope validate --root ${../.} --checks ${checks} --dag ${dag} --policy ${../.}/.github/ci-area-policy.json --output "$out"
              '';
        };
        nixvim = nixvimTests;
        hammerspoon = hammerspoonChecks;
        deskflow = deskflowChecks;
        # The host-free keybinding renderer/syntax suite moved to the
        # macos-desktop area; this published name aliases the area check in
        # the root pin context on every supported system.
        macos-desktop = compat.reExport {
          origin = "macos-desktop";
          names = [ "hammerspoon-keybindings" ];
          source = inputs.area-macos-desktop.checks.${system};
        };
        agentmemory = agentMemoryChecks;
        pi = pkgs.lib.optionalAttrs (system == "aarch64-darwin") {
          nixtest-root-pi =
            let
              personalHost = self.darwinConfigurations."Brandons-MacBook-Pro";
              personal = personalHost.config.home-manager.users.brandonmcnama;
            in
            rootPiIntegration {
              inherit personal;
              disabled =
                (personalHost.extendModules {
                  modules = [
                    {
                      home-manager.users.brandonmcnama.programs.pi.coding-agent.enable = pkgs.lib.mkForce false;
                    }
                  ];
                }).config.home-manager.users.brandonmcnama;
            };
        };
        gh-stack = ghStackMcpChecks;
        # Focused root Nixtest GH Stack registration contract (spec
        # nixtest-root-contracts, task 2.14). The subject is the actual
        # personal Home Manager configuration plus the actual composition
        # source for the legacy gh-stack-mcp check. Proxy routing, timeout,
        # loopback, package executable, and runbook behavior stay in the
        # legacy gh-stack-mcp runtime suite.
        gh-stack-root-nixtest = pkgs.lib.optionalAttrs (system == "aarch64-darwin") {
          nixtest-root-gh-stack =
            let
              personalHost = self.darwinConfigurations."Brandons-MacBook-Pro";
            in
            rootGhStackIntegration {
              personal = personalHost.config.home-manager.users.brandonmcnama;
              src = ../.;
            };
        };
        # Focused root Nixtest grep.app registration contract (spec
        # nixtest-root-contracts, task 2.14). The subject is the actual
        # personal Home Manager configuration. Package metadata and built
        # executable output stay in the legacy grep-app-mcp runtime suite.
        # The selector is published wherever the legacy grep-app-mcp check
        # is available.
        grep-app-root-nixtest = {
          nixtest-root-grep-app =
            let
              personalHost = self.darwinConfigurations."Brandons-MacBook-Pro";
            in
            rootGrepAppIntegration {
              personal = personalHost.config.home-manager.users.brandonmcnama;
            };
        };
        # Focused root Nixtest ast-grep package contract (spec
        # nixtest-root-contracts, task 2.15). The subjects are the actual
        # personal Home Manager configuration, the actual root package
        # selection, and the actual composition source for the legacy
        # ast-grep-mcp check. Built executable output and the `--help` smoke
        # path stay in the legacy ast-grep-mcp runtime suite. The selector is
        # published wherever the legacy ast-grep-mcp check is available.
        ast-grep-root-nixtest = {
          nixtest-root-ast-grep =
            let
              personalHost = self.darwinConfigurations."Brandons-MacBook-Pro";
            in
            rootAstGrepIntegration {
              personal = personalHost.config.home-manager.users.brandonmcnama;
              astGrepPackage = pkgs.ast-grep-mcp;
              src = ../.;
            };
        };
        # Git isolation moved to the home-base area (spec
        # flake-repository-layout, task 15; Requirements 2.2, 3.1, 3.3,
        # 4.1). These published names alias the area checks in the root
        # pin context; the apps above use the same area package.
        home-base = compat.reExport {
          origin = "home-base";
          names = [
            "git-cache-clone"
            "git-cache-clone-package"
            "git-clone-isolation"
            "git-clone-isolation-package"
          ];
          source = inputs.area-home-base.checks.${system};
        };
        # The SQLite backup pipeline moved to the sqlite-backup area
        # (spec flake-repository-layout, task 22; Requirements 2.2, 3.2,
        # 4.1, 4.3). The published selector keeps its original Darwin-only
        # gate and aliases the area check in the root pin context; the
        # new area-only runtime/CLI checks are not re-exported.
        sqlite-backup = pkgs.lib.optionalAttrs (builtins.elem system darwinSystems) (
          compat.reExport {
            origin = "sqlite-backup";
            names = [ "sqlite-backup-tests" ];
            source = inputs.area-sqlite-backup.checks.${system};
          }
        );
        # The MCP package surface moved to the mcp area (spec
        # flake-repository-layout, task 24; Requirements 2.2, 3.2, 4.1,
        # 5.4). The published package proof keeps its original
        # three-system availability and aliases the area derivation in
        # the root pin context; the new area-only metadata check is not
        # re-exported.
        mcp = compat.reExport {
          origin = "mcp";
          names = [ "github-mcp-server" ];
          source = inputs.area-mcp.checks.${system};
        };
        # Trailing system-gated check groups are named origins too, so a
        # name claimed by both a gated group and an area export fails
        # duplicate detection instead of being silently shadowed.
        darwin = pkgs.lib.optionalAttrs (builtins.elem system darwinSystems) {
        /*nixfmt:disable*/
      # Focused root Nixtest Git MCP signing contract (spec
      # nixtest-root-contracts, task 2.8). The subject is the actual personal
      # Darwin host; fixed declarations extend that host and the 23 negative
      # fixtures run through the lazy app
      # `nixtest-eval-root-git-mcp-signing`. The selector stays on the
      # systems where the legacy `git-mcp` root check exists.
      nixtest-root-git-mcp-signing =
        let
          personalHost = self.darwinConfigurations."Brandons-MacBook-Pro";
        in
        rootGitMcpSigningIntegration {
          personal = personalHost.config.home-manager.users.brandonmcnama;
          withSigningFixture =
            { case, sshPublicKey ? null }:
            (personalHost.extendModules {
              modules = [
                (import ../tests/nixtest-migration/root/fixtures/git-mcp-signing/declaration.nix {
                  inherit case sshPublicKey;
                })
              ];
            }).config.home-manager.users.brandonmcnama;
        };

      # The root-only SQLite backup verifier integration: the backup area
      # exports the script/package, while this module reads the evaluated
      # Home Manager config and orders after the MCP SOPS bridge.
      sqlite-backup-verify-wiring = sqliteBackupVerifyIntegration;
      # Checks that cannot run on aarch64-linux: they need the macOS SDK,
      # assert against the Darwin host's own package set, or exercise a
      # Home Manager module whose implementation is Darwin-only. Their
      # absence on Linux keeps `nix flake check` green on the fabro VM.
      git-mcp =
        pkgs.runCommand "git-mcp"
          {
            nativeBuildInputs = [
              pkgs.nix
              pkgs.nodejs
              pkgs.go
              pkgs.stdenv.cc
              pkgs.apple-sdk
              pkgs.git
              pkgs.openssh
              pkgs.mcpproxy-go
              pkgs.coreutils
            ];
            NIXPKGS_PATH = nixpkgs.outPath;
            GIT_MCP_CHECK_RUNTIME = "1";
            GIT_MCP_FIXTURE_ENV_FILE =
              (import ../flakes/mcp/tests/git-mcp/fixture-env.nix { inherit pkgs; }).environment;
          }
          ''
            export HOME=$(mktemp -d)
            export NIX_CONFIG="experimental-features = nix-command flakes"
            export GIT_MCP_CHECK_RUNTIME=1
            mkdir -p source/flakes/mcp/scripts source/flakes/mcp/tests source/tests
            cp -R ${../flakes/mcp/scripts/git-mcp-secure-enclave-signer} \
              source/flakes/mcp/scripts/git-mcp-secure-enclave-signer
            cp -R ${../flakes/mcp/tests/git-mcp} source/flakes/mcp/tests/git-mcp
            cp -R ${../tests/git-mcp} source/tests/git-mcp
            chmod -R u+w source
            cd source
            # Independent Go and Node suites run concurrently; each Node
            # contract suite stays in a fresh process because the signer
            # suite owns a fixed real-time worker deadline.
            pids=()
            go -C flakes/mcp/scripts/git-mcp-secure-enclave-signer test ./... &
            pids+=("$!")
            go -C flakes/mcp/tests/git-mcp/fixtures test ./... &
            pids+=("$!")
            for suite in \
              flakes/mcp/tests/git-mcp/fixtures/signing-tools.test.js \
              flakes/mcp/tests/git-mcp/signer-adapter.test.js \
              tests/git-mcp/hm-render.test.js \
              flakes/mcp/tests/git-mcp/admin-contract.test.js \
              flakes/mcp/tests/git-mcp/upstream-isolation.test.js \
              flakes/mcp/tests/git-mcp/acceptance-client.test.js; do
              node --test "$suite" &
              pids+=("$!")
            done
            status=0
            for pid in "''${pids[@]}"; do
              if ! wait "$pid"; then
                status=1
              fi
            done
            if [ "$status" -ne 0 ]; then
              exit "$status"
            fi
            touch $out
          '';


      # kiro-spec package and corpus proofs (spec
      # rust-based-cli-for-interacting-with-kiro-specs, task 9.4;
      # requirements 11.5, 11.6, 11.8; design "Testing Strategy →
      # Packaging and Nix Checks"). `kiro-spec` is the overlay package; its
      # `doCheck` runs `cargo test` during this check's build. The corpus
      # check is the flake-level proof: it runs the PACKAGED binary over a
      # writable copy of the committed `.kiro` tree, requires repeated read
      # output to be identical, and fails if the copied tree's hash
      # changes. The whole-tree list command runs once; task-oriented
      # commands run only for specs with a task list, so a partially
      # authored spec in a stacked PR still has its validate output
      # checked. Neither check sets KIRO_SPEC_CORPUS or touches the
      # network.
      inherit (pkgs) kiro-spec;

      kiro-spec-corpus =
        pkgs.runCommand "kiro-spec-corpus"
          {
            nativeBuildInputs = [
              pkgs.kiro-spec
              pkgs.bash
              pkgs.coreutils
              pkgs.diffutils
              pkgs.findutils
              pkgs.gnugrep
            ];
          }
          ''
            set -euo pipefail
            export LC_ALL=C

            # Copy the committed corpus out of the store so the packaged
            # binary reads `<root>/.kiro/specs/<name>` from a writable
            # tree and the before/after hash comparison is meaningful.
            root="$(mktemp -d)"
            mkdir -p "$root/.kiro"
            cp -R ${../.kiro}/. "$root/.kiro/"
            chmod -R u+w "$root/.kiro"

            work="$(mktemp -d)"
            first_out="$work/first.out"
            first_err="$work/first.err"
            second_out="$work/second.out"
            second_err="$work/second.err"

            fail() {
              printf 'kiro-spec-corpus: spec %s, command %s: %s\n' "$1" "$2" "$3" >&2
              if [ -s "$first_err" ]; then
                printf '%s\n' '--- stderr ---' >&2
                cat "$first_err" >&2
              fi
              exit 1
            }

            # Relative paths plus contents, so any rewrite of the copied
            # corpus changes the digest.
            hash_corpus() {
              (
                cd "$root/.kiro/specs"
                find . -type f -print0 | sort -z | xargs -0 -r sha256sum
              )
            }

            run_read_twice() {
              local spec="$1"
              local command="$2"
              shift 2
              local first_status=0
              local second_status=0

              kiro-spec --root "$root" "$@" "$command" \
                >"$first_out" 2>"$first_err" || first_status=$?
              kiro-spec --root "$root" "$@" "$command" \
                >"$second_out" 2>"$second_err" || second_status=$?

              if [ "$command" = validate ]; then
                case "$first_status" in
                  0|1) ;;
                  *) fail "$spec" "$command" "first run exited $first_status (expected 0 or 1)" ;;
                esac
              elif [ "$first_status" -ne 0 ]; then
                fail "$spec" "$command" "first run exited $first_status (expected 0)"
              fi

              [ -s "$first_out" ] || fail "$spec" "$command" "first run produced no stdout"
              [ ! -s "$first_err" ] || fail "$spec" "$command" "first run wrote to stderr"
              [ "$second_status" -eq "$first_status" ] || fail "$spec" "$command" "repeated runs disagree on exit status ($first_status vs $second_status)"
              [ ! -s "$second_err" ] || fail "$spec" "$command" "second run wrote to stderr"
              cmp -s "$first_out" "$second_out" || fail "$spec" "$command" "repeated runs disagree on stdout"
            }

            before="$(hash_corpus)"

            run_read_twice all list

            specs=0
            for spec_dir in "$root"/.kiro/specs/*/; do
              [ -d "$spec_dir" ] || continue
              spec="$(basename "$spec_dir")"
              for command in tasks next status validate; do
                # tasks, next, and status require tasks.md. A spec can be
                # mid-stack with only requirements or design, so validate
                # is the only read command guaranteed to apply.
                if [ "$command" != validate ] && [ ! -f "$spec_dir/tasks.md" ]; then
                  continue
                fi
                run_read_twice "$spec" "$command" --spec "$spec"
              done
              specs=$((specs + 1))
            done

            if [ "$specs" -eq 0 ]; then
              printf 'kiro-spec-corpus: no spec directories under %s\n' "$root/.kiro/specs" >&2
              exit 1
            fi

            after="$(hash_corpus)"
            if [ "$before" != "$after" ]; then
              printf 'kiro-spec-corpus: read commands modified the copied corpus\n' >&2
              printf '%s\n' '--- before ---' "$before" >&2
              printf '%s\n' '--- after ---' "$after" >&2
              exit 1
            fi

            printf 'kiro-spec-corpus: %s specs deterministic and unmodified\n' "$specs" > "$out"
          '';

      # Host wiring proof (spec
      # rust-based-cli-for-interacting-with-kiro-specs, task 9.5;
      # requirements 1.1, 1.3; design "Testing Strategy → Packaging and Nix
      # Checks"). Every host that imports the common Home Manager tree must
      # carry a `kiro-spec` package whose pname and version match the overlay
      # crate. Hosts without a Home Manager import are named exclusions in the
      # report, never silent passes. Each
      # assertion runs at eval time with the host/user name in the message, so
      # `nix eval .#checks.aarch64-darwin.kiro-spec-wiring.drvPath` fails too.
      kiro-spec-wiring =
        let
          expectedPname = pkgs.kiro-spec.pname;
          expectedVersion = pkgs.kiro-spec.version;
          hosts = builtins.attrNames self.darwinConfigurations;
          hasHomeManager =
            hostName: builtins.hasAttr "home-manager" self.darwinConfigurations.${hostName}.config;
          hmHosts = builtins.filter hasHomeManager hosts;
          excludedHosts = builtins.filter (hostName: !(hasHomeManager hostName)) hosts;

          checkHost =
            hostName:
            let
              hmUsers = self.darwinConfigurations.${hostName}.config.home-manager.users;
              userNames = builtins.attrNames hmUsers;
              checkUser =
                userName:
                let
                  wired = builtins.filter (
                    p: (p.pname or "") == expectedPname && (p.version or "") == expectedVersion
                  ) hmUsers.${userName}.home.packages;
                in
                assert pkgs.lib.assertMsg (wired != [ ])
                  "kiro-spec-wiring: host ${hostName} user ${userName} home.packages does not contain ${expectedPname}-${expectedVersion}; the common Home Manager kiro-spec import is missing or the package is not installed (Req 1.1).";
                "${hostName}:${userName}=${expectedPname}-${expectedVersion}";
            in
            assert pkgs.lib.assertMsg (userNames != [ ])
              "kiro-spec-wiring: host ${hostName} imports Home Manager but declares no home-manager.users, so its kiro-spec package cannot be verified (Req 1.1).";
            pkgs.lib.concatMapStringsSep "," checkUser userNames;

          hostReport = pkgs.lib.concatMapStringsSep "\n" checkHost hmHosts;
        in
        pkgs.runCommand "kiro-spec-wiring"
          {
            inherit hostReport;
            excludedHosts = pkgs.lib.concatStringsSep " " excludedHosts;
          }
          ''
            printf 'kiro-spec-wiring: hosts=%s\n' "$hostReport" > "$out"
            printf 'kiro-spec-wiring: excluded hosts without a Home Manager import=%s\n' "$excludedHosts" >> "$out"
          '';
        /*nixfmt:enable*/
        };
        # Root keeps validating its own `.fabro/` workflows on the
        # systems with a pinned release artifact.
        fabro = pkgs.lib.optionalAttrs (builtins.elem system fabroSystems) {
          inherit (repoChecks) fabro-workflows-validate;
        };
        # Fabro's CLI/HM/skill checks moved to the fabro area (spec
        # flake-repository-layout, task 33; Requirements 2.2, 3.2, 4.1,
        # 4.2). The published selectors keep their original three-system
        # gate and alias the area checks in the root pin context.
        fabro-area = compat.reExport {
          origin = "fabro";
          names = [ "fabro-tailscale-reconcile" ];
          source = inputs.area-fabro.checks.${system};
        };
        # The pinned iii engine/worker catalog proof moved to the fabro-vm
        # area (spec flake-repository-layout, task 44; Requirements 2.2,
        # 2.4, 3.2, 4.1, 5.4). The published selector keeps its original
        # availability and aliases the area derivation in the root pin
        # context on the area's supported systems; no VM host or
        # AgentMemory engine is imported.
        fabro-vm = compat.reExport {
          origin = "fabro-vm";
          names = [ "iii-packages" ];
          source = inputs.area-fabro-vm.checks.${system};
        };
        linux = pkgs.lib.optionalAttrs (system == "aarch64-linux") {
        /*nixfmt:disable*/
      # Fly app checks (spec nix-module-for-fly-io-app, task 5.4;
      # Requirements 3.2, 4.1, 4.2, 4.4). The pinned nix-snapshotter image
      # builder and the deployment runtime suites stay on aarch64-linux;
      # the Darwin generator check is composed separately. The module and
      # image entries alias the Fly area checks under the root pin context;
      # the generator entry builds the consumer fixture and the deploy entry
      # runs the deployment suite:
      #   - module: declaration evaluation, option errors, serialization,
      #     and token-free output isolation
      #     (flakes/fly/tests/module.test.nix);
      #   - image: self-contained OCI closure and the pinned publisher
      #     interface (flakes/fly/tests/image.test.nix);
      #   - generator: the consumer fixture's own check, which invokes each
      #     generated `deploy-<app>` command and proves it selects only its
      #     declared app (tests/fly-app/fixture/flake.nix) through the
      #     shared assertion function in
      #     flakes/fly/tests/consumer/assertions.nix;
      #   - deploy: the deployment runtime suite, which exercises the real
      #     deploy wrapper, publisher, and reconciler against in-process
      #     registry, CLI, and Machines API stubs, including the caller
      #     script that observes a Fly rejection as a nonzero status
      #     (tests/fly-app/deploy.test.js).
      fly-app-module = inputs.area-fly.checks.${system}.fly-app-module;

      fly-app-image = inputs.area-fly.checks.${system}.fly-app-image;

      fly-app-generator = flyAppGeneratorCheck;

      # Deployment runtime suite (spec nix-module-for-fly-io-app, Tasks
      # 5.2/5.3 wired by task 5.4; Requirements 1.3, 1.4, 2.1-2.4, 3.1,
      # 3.3-3.5, 3.8, 4.3, 4.4, 5.1-5.3, 6.1-6.3). The suite drives the
      # real deploy wrapper, publisher, and reconciler against in-process
      # registry/API stubs and builds its stub deployment packages with a
      # nested `nix build`. The stub packages import the nixpkgs source
      # supplied by this check instead of evaluating the consumer fixture's
      # `path:` reference. Recursive Nix is unavailable in the flake-check
      # sandbox: the nested build falls back to a chroot store whose
      # builders cannot be executed, so a standard sandboxed
      # `nix flake check` is environment-blocked here. An unsandboxed
      # builder (or the devShell) runs the suite in full. It stays
      # registered so the deployment suite is part of the repository check
      # set rather than host-only evidence.
      fly-app-deploy =
        let
          # The harness imports the root nixpkgs source directly; the fixture
          # resolves its nixpkgs from this same root lock instead of carrying
          # a duplicate pin.
          rootLock = builtins.fromJSON (builtins.readFile ../flake.lock);
          rootPin = rootLock.nodes.${rootLock.nodes.root.inputs.nixpkgs}.locked;
        in
        pkgs.runCommand "fly-app-deploy"
          {
            nativeBuildInputs = [
              pkgs.nix
              pkgs.nodejs
            ];
            FLY_APP_FIXTURE_NIXPKGS = "${inputs.nixpkgs}";
            FLY_APP_FIXTURE_NIXPKGS_REV = rootPin.rev;
            FLY_APP_FIXTURE_NIXPKGS_NARHASH = rootPin.narHash;
          }
          ''
            export HOME=$(mktemp -d)
            export NIX_CONFIG="experimental-features = nix-command flakes"
            cp -R ${../.} source
            chmod -R u+w source
            cd source
            export FLY_APP_DEPLOY_SCRIPT="$PWD/flakes/fly/scripts/fly-app-deploy.nix"
            export FLY_APP_PUBLISH_SCRIPT="$PWD/flakes/fly/scripts/fly-app-publish.nix"
            export FLY_APP_RECONCILE_SCRIPT="$PWD/flakes/fly/scripts/fly-app-reconcile.nix"
            node --test tests/fly-app/deploy.test.js
            touch $out
          '';

        /*nixfmt:enable*/
        };
        # Native Fly app coverage on the deploy host. The generator and the
        # named app programs run against the Darwin package set; only the
        # derivation-backed image fixture needs an ARM Linux builder.
        fly-darwin = pkgs.lib.optionalAttrs (system == "aarch64-darwin") {
          fly-app-generator = flyAppGeneratorCheck;
        };
        # Focused root Nixtest Fly source-input contract (spec
        # nixtest-root-contracts, task 2.16). The subjects are the actual
        # consumer fixture lock, root lock, deploy test source, and
        # `flake/outputs.nix` composition. The selector is published on the
        # systems where the legacy `fly-app-generator` check exists; the
        # loopback, credential, publish, reconcile, and stub deploy runtime
        # stays in the native Linux lane.
        fly-source-root-nixtest =
          pkgs.lib.optionalAttrs (system == "aarch64-darwin" || system == "aarch64-linux")
            {
              nixtest-root-fly-source = rootFlySourceIntegration {
                nixpkgsRev = inputs.nixpkgs.rev;
                nixpkgsNarHash = inputs.nixpkgs.narHash;
                src = ../.;
              };
            };
        # Host-wiring eval proof for the opt-in sysupdate-rsync-ingress
        # feature (spec sysupdate-rsync-ingress, task 4.3; requirements 1.3,
        # 6.1, 6.2, 6.3, 6.5). Evaluates the real hephaestus NixOS
        # configuration stock, selected, and disabled after selection;
        # asserts only the three Source.Path values and sysupdate mount
        # prerequisite change while SSH, firewall, patterns, targets, and
        # scheduling stay at baseline. Pure evaluation, available on both
        # supported check systems without a Linux VM.
        sysupdate-rsync = {
          sysupdate-rsync-ingress-host-wiring = sysupdateRsyncIngressHostWiring;
        };
      };
    }
  );

  devShells = forAllSystems (
    system:
    import ./dev.nix {
      inherit system fabroSystems;
      pkgs = nixpkgs.legacyPackages.${system};
      checks = self.checks.${system};
      fabroOverlay = outputs.overlays.fabro;
    }
  );

  overlays = import ../overlays { inherit inputs; };

  # Host configurations. `hephaestus` and `Talos` are physical Beelink hosts;
  # Talos runs the iii software factory. `installer` is the generic signed live
  # NixOS installer/flasher environment, independent of any host configuration.
  nixosConfigurations = {
    Talos = nixpkgs.lib.nixosSystem {
      specialArgs = { inherit inputs outputs; };
      modules = [ ../configurations/talos ];
    };
    hephaestus = nixpkgs.lib.nixosSystem {
      specialArgs = { inherit inputs outputs; };
      modules = [ ../configurations/hephaestus ];
    };
    installer = nixpkgs.lib.nixosSystem {
      specialArgs = { inherit inputs outputs; };
      modules = [
        ../configurations/installer
        { nixpkgs.hostPlatform = "x86_64-linux"; }
      ];
    };
    installer-aarch64 = nixpkgs.lib.nixosSystem {
      specialArgs = { inherit inputs outputs; };
      modules = [
        ../configurations/installer
        { nixpkgs.hostPlatform = "aarch64-linux"; }
      ];
    };
  };

  sopsSyncConfigurations = import ./sops-sync-configurations.nix {
    inherit self;
    inherit (nixpkgs) lib;
  };

  # Per-app Fly deployment runtime (spec nix-module-for-fly-io-app).
  # `lib.mkFlyApps` wraps this package as one `deploy-<app>` flake app per
  # declared app; the wrapper fixes the selected app specification while
  # this package reads the runtime `FLY_API_TOKEN` and orchestrates the
  # publisher and reconciler. The Fly area owns the runtime; root re-exports
  # the package so the app generator and downstream consumers keep their
  # existing selector. The deploy host is native: Linux keeps the pinned
  # nix-snapshotter `nix2container` push transport, while Darwin uses its
  # native toolchain plus skopeo. Image derivations still target
  # aarch64-linux; no token is part of the derivation.
  packages = forAllSystems (system: {
    fly-app-deploy = inputs.area-fly.packages.${system}.fly-app-deploy;
    nix-config = (import ./test-cli/default.nix { pkgs = nixpkgs.legacyPackages.${system}; }).package;
    sync-sops-nix-from-1password = import ../scripts/sync-sops-nix-from-1password/package.nix {
      pkgs = import nixpkgs {
        inherit system;
        config.allowUnfree = true;
      };
    };
  });

  darwinConfigurations = {
    "Brandons-MacBook-Pro" = inputs.darwin.lib.darwinSystem {
      specialArgs = {
        inherit inputs outputs;
        username = "brandonmcnama";
        # The MCP area owns the SOPS bridge and its sops-nix input; root
        # supplies the area's exact value as the module argument.
        sopsNix = inputs.area-mcp.lib.sopsNix;
      };

      modules = [
        ../configurations/personal
      ];
    };
  };
}
