{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-26.05-darwin";
    nixpkgs-unstable.url = "github:nixos/nixpkgs/nixpkgs-unstable";

    direnv-instant = {
      url = "github:Mic92/direnv-instant";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    # Package-only source for the personal host's stock Nix engine (spec
    # flake-repository-layout, Requirement 1). The pinned platform sets do
    # not carry `nixVersions.nix_2_36`, so this immutable nixpkgs revision is
    # imported only to select that exact package in
    # configurations/personal/default.nix. `flake = false` keeps it out of
    # the common-darwin registry (`lib.isType "flake"` filter) and the
    # generated `/etc/nix/path` aliases.
    nix-stock = {
      url = "github:NixOS/nixpkgs/630d015caca0160317b7ec234497983429359f04";
      flake = false;
    };

    # Fly area (spec flake-repository-layout, task 9): the reusable app
    # module, image helpers, Linux deployment runtime, and module/image
    # checks live in `flakes/fly/`. Root re-exports the public selectors and
    # composes the area's checks; `flake/compat.nix` withholds `area-*`
    # inputs from the host registry because a registry entry for only the
    # area's store subtree loses its enclosing source tree.
    area-fly = {
      url = "path:./flakes/fly";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nix-snapshotter.follows = "nix-snapshotter";
    };

    # Sandbox image builder for the fabro Lima VM guest
    # (configurations/fabro-vm): the pinned pdtpartners/nix-snapshotter,
    # consumed through its `overlays.default` so the guest's
    # `pkgs.nix-snapshotter.buildImage` resolves to the input's correctly
    # wired builder. nixpkgs ships its own `nix-snapshotter`, but its
    # `passthru.buildImage` callPackage does not thread the `globset`
    # dependency through, so it fails to evaluate. Its nixpkgs input
    # follows the flake's so no second nixpkgs is fetched.
    nix-snapshotter = {
      url = "github:pdtpartners/nix-snapshotter";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    op-shell-plugins = {
      url = "github:1Password/shell-plugins";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    nixneovimplugins = {
      url = "github:NixNeovim/NixNeovimPlugins";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    fenix = {
      url = "github:nix-community/fenix/0b88bfd10f819d000d35d296debe283db89b623b";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    nix-index-database = {
      url = "github:nix-community/nix-index-database";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    nixvim = {
      url = "github:nix-community/nixvim/nixos-26.05";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    stylix = {
      url = "github:nix-community/stylix/release-26.05";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    darwin = {
      url = "github:LnL7/nix-darwin/nix-darwin-26.05";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    home-manager = {
      url = "github:nix-community/home-manager/release-26.05";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    homebrew = {
      url = "github:zhaofengli/nix-homebrew";
    };

    homebrew-core = {
      url = "github:homebrew/homebrew-core";
      flake = false;
    };

    homebrew-cask = {
      url = "github:homebrew/homebrew-cask";
      flake = false;
    };

    homebrew-bundle = {
      url = "github:homebrew/homebrew-bundle";
      flake = false;
    };

    homebrew-deskflow = {
      url = "github:deskflow/homebrew-tap";
      flake = false;
    };

    homebrew-unf = {
      url = "github:cyrusradfar/homebrew-unf";
      flake = false;
    };

    homebrew-whatcable = {
      url = "github:darrylmorley/homebrew-whatcable";
      flake = false;
    };

    homebrew-tinycast = {
      url = "github:abue-ammar/homebrew-tinycast";
      flake = false;
    };

    # oMLX source, pinned. `overlays/omlx/default.nix` builds it into the
    # `omlx` package via uv2nix (see that file); this input is only the
    # upstream source tree, consumed through the flake (no Homebrew tap).
    # The vendored overlays/omlx/uv.lock was generated from this revision.
    omlx = {
      url = "github:jundot/omlx/cc1fdc9a24053224521a8dc6e1350d64e8ec16f4";
      flake = false;
    };

    # uv2nix toolchain for building the `omlx` Python application. The
    # Python packaging metadata (pyproject.toml) does not lock build
    # systems, so pyproject-build-systems supplies them separately. All
    # three follow the flake's nixpkgs and pyproject-nix so the generated
    # package sets share one interpreter/toolchain.
    pyproject-nix = {
      url = "github:pyproject-nix/pyproject.nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    uv2nix = {
      url = "github:pyproject-nix/uv2nix";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.pyproject-nix.follows = "pyproject-nix";
    };

    pyproject-build-systems = {
      url = "github:pyproject-nix/build-system-pkgs";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.pyproject-nix.follows = "pyproject-nix";
      inputs.uv2nix.follows = "uv2nix";
    };

    git-issue-tracker = {
      url = "github:nnunley/git-issue-tracker";
      flake = false;
    };

    git-hooks = {
      url = "github:cachix/git-hooks.nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    treefmt-nix = {
      url = "github:numtide/treefmt-nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    sops-nix = {
      url = "github:Mic92/sops-nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    # Source checkout of nixpkgs 25.05, used only to source rsync 3.4.x
    # for the fabro guest (configurations/fabro-vm/default.nix pins it in
    # an overlay): nixpkgs' rsync 3.5.0 breaks the kernel build's
    # post-install source copy inside the nix sandbox
    # (RsyncProject/rsync#1050-class local-copy regression). flake =
    # false so the overlay can `import` the tree like a checkout; the
    # branch tip is pinned by flake.lock.
    rsync34 = {
      url = "github:NixOS/nixpkgs/nixos-26.05";
      flake = false;
    };

    # OpenCode pinned to the anomalyco fork, consumed via that repo's own Nix
    # packaging (its flake's `packages.<system>.opencode`). overlays/misc.nix
    # layers the turn-timestamp patch, prompt-compression postPatch, and a
    # build-only Bun override on top. Bumps: change the tag here, then `nix
    # flake update opencode`.
    opencode = {
      url = "github:anomalyco/opencode/v1.19.0";
    };

    pi = {
      url = "github:lukasl-dev/pi.nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    agentmemory = {
      url = "github:DWSR/agentmemory";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    # The nix-darwin module also manages feature policy and performs model
    # cleanup during activation. Keep the CLI package available system-wide;
    # configure Apple Intelligence policy manually with `pared wizard`.
    # Pinned to the 2.2.0 release plus the follow-up GUI runner commit: Swift
    # 6.2.4's type checker (the version in nixpkgs) cannot type-check the
    # single chained Subprocess.run argument expression at the tag, so the Nix
    # build fails. Drop the commit pin once upstream tags a release with it.
    pared.url = "github:4evy/pared/d135233e5855fe850546e038cb67ad6439458a61";

    # NixOS guest for the fabro Lima VM (configurations/fabro-vm): the
    # guest-side module provides lima-init (cidata boot-time setup) and the
    # lima-guestagent systemd service. Pinned to the release tag whose
    # image the VM boots by default (home-manager/common/lima-vm.nix
    # `image` default). The guest shares the flake's nixpkgs.
    nixos-lima = {
      url = "github:nixos-lima/nixos-lima/v0.2.2";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.nixpkgs-unstable.follows = "nixpkgs";
    };

    # Stationary fabro-vm kernel pin (configurations/fabro-vm). The released
    # nixos-lima v0.2.2 image was built from this nixpkgs rev (verified as
    # 26.05.20261008.7c8764b in the booted image) with upstream's own kernel
    # choice (lima.nix's linuxPackages_latest — NOT the 26.05 branch default
    # 6.18.55), so the same attr from this pin evaluates to the exact kernel
    # derivation the image already carries — guest rebuilds ship no kernel
    # at all. Deliberately NOT bumped with the flake's nixpkgs: kernel
    # updates unlock on nixos-lima image releases; bump this rev in lockstep
    # with them.
    nixpkgs-image.url = "github:NixOS/nixpkgs/7c8764b7c7b09b34f632464276218ef9090eaa11";

  };

  outputs =
    {
      self,
      nixpkgs,
      ...
    }@inputs:
    let
      inherit (self) outputs;

      # aarch64-linux is the fabro Lima guest/sandbox host. Its devShell
      # supplies prek and the pinned fabro CLI (for `fabro validate`), and
      # its check set is the platform-agnostic one; the Darwin-host checks
      # are gated out below. The darwin systems remain first because every
      # host configuration lives there.
      systems = [
        "aarch64-darwin"
        "x86_64-darwin"
        "aarch64-linux"
      ];

      # Systems with a pinned upstream fabro release artifact
      # (overlays/fabro.nix): the dev shell CLI and `fabro validate` check.
      fabroSystems = [
        "aarch64-darwin"
        "aarch64-linux"
      ];

      # macOS systems: hosts, Home Manager modules, and checks that depend on
      # Darwin-only packages or the personal host configuration.
      darwinSystems = [
        "aarch64-darwin"
        "x86_64-darwin"
      ];

      forAllSystems = nixpkgs.lib.genAttrs systems;

      compat = import ./flake/compat.nix;

      treefmtEval = forAllSystems (
        system:
        inputs.treefmt-nix.lib.evalModule nixpkgs.legacyPackages.${system} {
          projectRootFile = "flake.nix";
          programs.nixfmt.enable = true;
        }
      );

      # Source store paths of every flake input, walked recursively so
      # transitive inputs that do NOT follow one of the root's inputs are
      # included too (fenix's rust-analyzer-src, nix-snapshotter's
      # flake-parts/globset, homebrew's brew-src, ...). The fabro guest roots
      # this closure in its store (configurations/fabro-vm/sandbox.nix) so its
      # sandbox containers, which bind-mount the guest `/nix/store`, resolve
      # `nix flake metadata` / `nix flake check --no-build` inputs offline
      # instead of re-fetching the pinned archives from GitHub. Local area
      # inputs are traversed for their external dependencies but their
      # checkout-derived sources are excluded; `self.outPath` identifies them.
      flakeInputSources = (import ./scripts/fabro-flake-inputs.nix) {
        inputs = builtins.removeAttrs inputs [ "self" ];
        rootOutPath = self.outPath;
      };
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
          # mcp-sync-from-1password depends on `_1password-cli`, which is
          # unfree-licensed. The legacyPackages set ships with the
          # default upstream config (no allowUnfree), so importing
          # nixpkgs explicitly with `config.allowUnfree = true` is
          # required for the script's derivation to evaluate. The
          # darwinConfigurations already do this via
          # `configurations/common-darwin/default.nix`'s `nixpkgs.config`
          # block; flake-app context must opt in separately.
          #
          # Custom overlays are applied so `pkgs.rtk` (defined in
          # overlays/misc.nix and consumed by the rtk-opencode-validate
          # script + Home Manager modules) is reachable from app
          # bindings without re-importing nixpkgs at the call site.
          pkgs = import nixpkgs {
            inherit system;
            config.allowUnfree = true;
            overlays = [ outputs.overlays.custom-packages ];
          };
          gitCacheClone = pkgs.callPackage ./scripts/git-clone-isolation.nix { };
          gitMcpAdmin = pkgs.callPackage ./scripts/git-mcp-secure-enclave-admin.nix { };
          gitMcpAcceptance = pkgs.callPackage ./scripts/git-mcp-secure-enclave-acceptance.nix {
            adminPackage = gitMcpAdmin;
          };
        in
        {
          git-cache-clone = {
            type = "app";
            program = "${gitCacheClone}/bin/git-cache-clone";
          };
          git-clone-isolation = {
            type = "app";
            program = "${gitCacheClone}/bin/git-cache-clone";
          };
          mcp-sync-from-1password = {
            type = "app";
            program = "${
              import ./scripts/mcp-sync-from-1password.nix { inherit pkgs; }
            }/bin/mcp-sync-from-1password";
          };
          mcp-verify-secrets = {
            type = "app";
            program = "${import ./scripts/mcp-verify-secrets.nix { inherit pkgs; }}/bin/mcp-verify-secrets";
          };
          # fabro store sync (secrets/fabro.fabro.yaml); see
          # scripts/fabro-sync-from-1password.nix and secrets/README.md.
          fabro-sync-from-1password = {
            type = "app";
            program = "${
              import ./scripts/fabro-sync-from-1password.nix { inherit pkgs; }
            }/bin/fabro-sync-from-1password";
          };
          mac-builder-sync-from-1password = {
            type = "app";
            program = "${
              import ./scripts/mac-builder-sync-from-1password.nix { inherit pkgs; }
            }/bin/mac-builder-sync-from-1password";
          };
          git-mcp-secure-enclave-acceptance = {
            type = "app";
            program = "${gitMcpAcceptance}/bin/git-mcp-secure-enclave-acceptance";
          };
          # Phase B operator validator for the rtk-install spec (task 6.1).
          # The script discovers the rendered RTK metadata + plugin under
          # XDG_CONFIG_HOME, runs the smoke verifier, and drives a before/
          # after opencode-cost-report comparison for the Bash-tool
          # attribution measurement. See scripts/rtk-opencode-validate.nix
          # for the subcommand contract.
          #
          # `pkgs.rtk` is overlay-provided; the two script derivations are
          # invoked via callPackage from this build (mirrors the Home
          # Manager modules at `home-manager/common/opencode-rtk.nix:92`
          # and `home-manager/common/opencode-cost-diagnosis.nix:60`).
          rtk-opencode-validate = {
            type = "app";
            program = "${
              pkgs.callPackage ./scripts/rtk-opencode-validate.nix {
                rtk-opencode-smoke-test = pkgs.callPackage ./scripts/rtk-opencode-smoke-test.nix { };
                opencode-cost-report = pkgs.callPackage ./scripts/opencode-cost-report.nix { };
              }
            }/bin/rtk-opencode-validate";
          };
          # Read-only OpenCode tool-usage audit CLI (opencode-nono-audit
          # spec). `pkgs` here carries the custom-packages overlay, which
          # provides `opencode-cost-diagnosis-deps` (the NODE_PATH tree the
          # wrapper resolves better-sqlite3 against) via callPackage
          # auto-resolution — mirrors rtk-opencode-validate above and the
          # HM module at home-manager/common/opencode-nono-audit.nix.
          opencode-nono-audit = {
            type = "app";
            program = "${pkgs.callPackage ./scripts/opencode-nono-audit.nix { }}/bin/opencode-nono-audit";
          };
          # Profile-validation + launch-contract verifier (opencode-nono
          # spec, Task 5.1). `pkgs.nono` is overlay-provided and auto-resolves
          # into the script's `nono` callPackage param, so validation runs
          # against the same pinned nono the host provisions (R7.5).
          opencode-nono-validate = {
            type = "app";
            program = "${pkgs.callPackage ./scripts/opencode-nono-validate.nix { }}/bin/opencode-nono-validate";
          };
          mac-builder-deploy = {
            type = "app";
            program = "${pkgs.callPackage ./scripts/mac-builder-deploy.nix { }}/bin/mac-builder-deploy";
          };
          mac-builder-readiness = {
            type = "app";
            program = "${pkgs.callPackage ./scripts/mac-builder-readiness.nix { }}/bin/mac-builder-readiness";
          };
          fabro-darwin-live-validate = {
            type = "app";
            program = "${
              pkgs.callPackage ./scripts/fabro-darwin-live-validate.nix { }
            }/bin/fabro-darwin-live-validate";
          };
          fabro-darwin-live-failure-validate = {
            type = "app";
            program = "${
              pkgs.callPackage ./scripts/fabro-darwin-live-failure-validate.nix { }
            }/bin/fabro-darwin-live-failure-validate";
          };
        }
        # Declared Fly apps (spec nix-module-for-fly-io-app): each entry in
        # `fly-apps/` becomes a `deploy-<name>` flake app backed by the Linux
        # deployment runtime. The generator asserts a Linux package set, so
        # the apps stay absent on the Darwin systems.
        // pkgs.lib.optionalAttrs (system == "aarch64-linux") (
          outputs.lib.mkFlyApps {
            inherit pkgs;
            inherit (pkgs) lib;
            appModules = import ./fly-apps;
            deployProgram = self.packages.${system}.fly-app-deploy;
          }
        )
      );

      checks = forAllSystems (
        system:
        let
          # Import nixpkgs WITH the overlay chain used by host configs so
          # package-level checks can evaluate custom packages that depend on
          # `pkgs.unstable` (for example `pkgs.opencode-pinned`) without a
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
          gitCacheClone = pkgs.callPackage ./scripts/git-clone-isolation.nix { };
          fabroTailscaleReconcile = pkgs.callPackage ./scripts/fabro-tailscale-reconcile.nix { };

          opencodeTurnTimestampHosts = [
            "Brandons-MacBook-Pro"
          ];

          opencodeTurnTimestampHostReport =
            let
              expectedPackagePath = builtins.unsafeDiscardStringContext "${pkgs.opencode-pinned}";
            in
            pkgs.lib.concatMapStringsSep "\n" (
              hostName:
              let
                hmConfig = self.darwinConfigurations.${hostName}.config.home-manager.users.brandonmcnama;
                actualPackagePath = builtins.unsafeDiscardStringContext "${hmConfig.home.opencode.package}";
                # Under the opencode-nono launcher topology,
                # `programs.opencode.package` is the `opencode` launcher
                # (a writeShellApplication), not a symlinkJoin — it has no
                # `.paths`, and execs `${basePackage}/bin/opencode` by store
                # path. So the pinned-opencode guarantee is verified via
                # `home.opencode.basePackage` (the bare binary the launcher
                # execs AND the disabled wrapper wraps), a topology-
                # independent invariant that holds for both the launcher and
                # the legacy symlinkJoin.
                basePackagePath = builtins.unsafeDiscardStringContext "${hmConfig.home.opencode.basePackage}";
                wiredPackageName = hmConfig.programs.opencode.package.name or "";
              in
              assert pkgs.lib.assertMsg (actualPackagePath == expectedPackagePath)
                "opencode-turn-timestamps host package mismatch for ${hostName}: expected home.opencode.package to resolve to ${expectedPackagePath}, got ${actualPackagePath}";
              assert pkgs.lib.assertMsg (basePackagePath == expectedPackagePath)
                "opencode-turn-timestamps host base-package mismatch for ${hostName}: expected home.opencode.basePackage to resolve to ${expectedPackagePath}, got ${basePackagePath}";
              "${hostName}: home.opencode.package=${actualPackagePath}; home.opencode.basePackage=${basePackagePath}; programs.opencode.package.name=${wiredPackageName}"
            ) opencodeTurnTimestampHosts;

          # Disabled-path equivalence gate (opencode-nono-sandbox spec, task
          # 1.2 / requirement 1.3; design "Preflight Launcher Seam →
          # Implementation Notes" and "Testing Strategy → Unit Tests"
          # disabled-path equivalence bullet). The gate proves the seam
          # DEFAULT (opencode-nono module DISABLED) is exactly today's
          # `opencode-wrapped` wrapper. Since v1 now ships the module
          # ENABLED (home-manager/common/default.nix), the live host config's
          # `programs.opencode.package` is the launcher, not the wrapper — so
          # the gate evaluates a module-DISABLED VARIANT via `extendModules`
          # (`enable = mkForce false`) and asserts the structural invariant on
          # that variant instead of the live config. Assert the STRUCTURAL
          # invariant rather than a version-specific store hash (which would
          # break on an opencode bump): the disabled-variant package is a
          # `symlinkJoin` named `opencode-wrapped` whose single wrapped path
          # is the unwrapped `home.opencode.basePackage`, and `basePackage`
          # resolves to `pkgs.opencode-pinned`. Perturbing the wrapper
          # (rename, extra path, divergent base) fails the per-host assertMsg.
          opencodeNonoDisabledEquivReport =
            let
              expectedBasePath = builtins.unsafeDiscardStringContext "${pkgs.opencode-pinned}";
            in
            pkgs.lib.concatMapStringsSep "\n" (
              hostName:
              let
                hmConfig =
                  (self.darwinConfigurations.${hostName}.extendModules {
                    modules = [
                      {
                        home-manager.users.brandonmcnama.programs.opencode-nono.enable = pkgs.lib.mkForce false;
                      }
                    ];
                  }).config.home-manager.users.brandonmcnama;
                finalPackage = hmConfig.programs.opencode.package;
                finalName = finalPackage.name or "";
                basePath = builtins.unsafeDiscardStringContext "${hmConfig.home.opencode.basePackage}";
                wrappedPaths = map (pkg: builtins.unsafeDiscardStringContext "${pkg}") (finalPackage.paths or [ ]);
              in
              assert pkgs.lib.assertMsg (finalName == "opencode-wrapped")
                "opencode-nono disabled-equiv name mismatch for ${hostName}: expected programs.opencode.package.name == \"opencode-wrapped\" (the canonical disabled wrapper), got \"${finalName}\"";
              assert pkgs.lib.assertMsg (wrappedPaths == [ basePath ])
                "opencode-nono disabled-equiv wrapped-paths mismatch for ${hostName}: expected programs.opencode.package.paths == [ home.opencode.basePackage (${basePath}) ], got [ ${pkgs.lib.concatStringsSep ", " wrappedPaths} ]";
              assert pkgs.lib.assertMsg (basePath == expectedBasePath)
                "opencode-nono disabled-equiv base mismatch for ${hostName}: expected home.opencode.basePackage to resolve to pkgs.opencode-pinned (${expectedBasePath}), got ${basePath}";
              "${hostName}: programs.opencode.package=opencode-wrapped; paths=[ ${basePath} ]; basePackage==opencode-pinned"
            ) opencodeTurnTimestampHosts;

          # Enabled-disabled launch-path equivalence gate (opencode-nono-sandbox
          # spec, task 7.4; requirements 1.3, 5.1, 5.3; design "Testing Strategy
          # → Enabled-disabled launch path"). Distinct from the 1.2 disabled-
          # equiv gate above, which tests the module-DISABLED variant. THIS gate
          # tests the LIVE ENABLED config (v1: module enabled, defaultState =
          # disabled), where `programs.opencode.package` is the `opencode`
          # LAUNCHER (a writeShellApplication, not a symlinkJoin). It asserts the
          # launcher's embedded script preserves the v1 launch contract:
          #   - runs the host preflight host-side (R5.1) — the launcher embeds
          #     `home.opencode.preflightScript` (joined wrapperCommands); the
          #     OPENCODE_EXPERIMENTAL_LSP_TOOL + mcpproxy markers are common to
          #     both hosts and only originate from that embedded preflight.
          #   - suffixes `lspPath` onto PATH with SUFFIX ordering
          #     `export PATH="$PATH:<lspPath>"` (R5.3) — the PREFIX form
          #     `export PATH="<lspPath>:$PATH"` MUST be absent so project-local
          #     bins keep winning.
          #   - references the bare pinned `${basePackage}/bin/opencode`
          #     (the disabled-branch exec target; R1.3).
          # A Nix-level assertMsg per host enforces the ENABLED topology (the
          # package is named "opencode", not "opencode-wrapped"); the wrong
          # topology fails at eval before the build runs.
          opencodeNonoLaunchEquivHosts = map (
            hostName:
            let
              hmConfig = self.darwinConfigurations.${hostName}.config.home-manager.users.brandonmcnama;
              launcher = hmConfig.programs.opencode.package;
              launcherName = launcher.name or "";
            in
            assert pkgs.lib.assertMsg (launcherName == "opencode")
              "opencode-nono launch-equiv topology mismatch for ${hostName}: expected the ENABLED launcher programs.opencode.package.name == \"opencode\", got \"${launcherName}\". The v1 config must ship the opencode-nono module enabled with defaultState=disabled.";
            {
              inherit hostName launcher;
              inherit (hmConfig.home.opencode) lspPath;
              basePackage = builtins.unsafeDiscardStringContext "${hmConfig.home.opencode.basePackage}";
            }
          ) opencodeTurnTimestampHosts;

          # Nixvim tests (only available on aarch64-darwin where darwin configs exist)
          nixvimTests =
            if system == "aarch64-darwin" then
              let
                hmConfig = self.darwinConfigurations."Brandons-MacBook-Pro".config.home-manager.users.brandonmcnama;
                nvimPackage = hmConfig.programs.nixvim.build.package;
                testDir = ./home-manager/nixvim/tests;
              in
              {
                # Byte-identical disabled-path equivalence gate (both hosts).
                # Forces the per-host assertions above; the build only
                # succeeds when every host's disabled wrapper matches the
                # canonical `opencode-wrapped` structure.
                opencode-nono-disabled-equiv =
                  pkgs.runCommand "opencode-nono-disabled-equiv"
                    {
                      hostReport = opencodeNonoDisabledEquivReport;
                    }
                    ''
                      printf '%s\n' "$hostReport" > $out
                    '';

                # Enabled launch-path equivalence gate (task 7.4). Inspects each
                # host's live ENABLED launcher script and asserts the v1 launch
                # contract: preflight preserved (R5.1), LSP PATH suffix ordering
                # (R5.3), and the bare-opencode disabled-branch exec target
                # (R1.3). See `opencodeNonoLaunchEquivHosts` above for the
                # per-host eval-time topology assertion.
                opencode-nono-launch-equiv = pkgs.runCommand "opencode-nono-launch-equiv" { } (
                  pkgs.lib.concatMapStringsSep "\n" (host: ''
                    launcher_bin="${host.launcher}/bin/opencode"
                    echo "checking ${host.hostName}: $launcher_bin"

                    # R5.3: LSP PATH fragment is SUFFIXED (project-local bins win).
                    if ! grep -qF 'export PATH="$PATH:${host.lspPath}"' "$launcher_bin"; then
                      echo "FAIL ${host.hostName}: launcher missing LSP PATH suffix 'export PATH=\"\$PATH:${host.lspPath}\"' (R5.3)." >&2
                      exit 1
                    fi
                    # R5.3: the PREFIX form must be ABSENT — prepending would
                    # let pinned LSP bins shadow project-local ones.
                    if grep -qF 'export PATH="${host.lspPath}:$PATH"' "$launcher_bin"; then
                      echo "FAIL ${host.hostName}: launcher uses PREFIX PATH ordering 'export PATH=\"${host.lspPath}:\$PATH\"'; expected suffix (R5.3)." >&2
                      exit 1
                    fi

                    # R1.3: the disabled branch execs the bare pinned opencode.
                    if ! grep -qF '${host.basePackage}/bin/opencode' "$launcher_bin"; then
                      echo "FAIL ${host.hostName}: launcher does not reference the bare disabled-branch exec target '${host.basePackage}/bin/opencode' (R1.3)." >&2
                      exit 1
                    fi

                    # R5.1: host preflight is preserved (run host-side). These
                    # two markers come only from the embedded preflightScript
                    # (joined wrapperCommands) and are present on both hosts.
                    if ! grep -qF 'OPENCODE_EXPERIMENTAL_LSP_TOOL' "$launcher_bin"; then
                      echo "FAIL ${host.hostName}: launcher missing preflight marker OPENCODE_EXPERIMENTAL_LSP_TOOL (R5.1)." >&2
                      exit 1
                    fi
                    if ! grep -qF 'mcpproxy' "$launcher_bin"; then
                      echo "FAIL ${host.hostName}: launcher missing preflight marker 'mcpproxy' (R5.1)." >&2
                      exit 1
                    fi

                    # git-root cwd: the embedded preflight cds to the current
                    # repo top-level so the project root (and nono's --allow-cwd
                    # grant) spans the whole repo regardless of launch subdir.
                    if ! grep -qF 'rev-parse --show-toplevel' "$launcher_bin"; then
                      echo "FAIL ${host.hostName}: launcher missing the git-root cwd 'git rev-parse --show-toplevel'." >&2
                      exit 1
                    fi

                    printf '%s: launch path preserves preflight + LSP PATH suffix ordering + bare disabled exec\n' "${host.hostName}" >> "$out"
                  '') opencodeNonoLaunchEquivHosts
                );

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
              hsFixtures = import ./tests/hammerspoon-keybindings/fixtures.nix;
              mkSemanticCheck = import ./home-manager/common/hammerspoon-keybindings/semantic-check.nix {
                inherit pkgs;
                inherit (pkgs) lib;
              };
              deskflowProcessSnapshot =
                pkgs.callPackage ./home-manager/common/hammerspoon-deskflow-watchdog/process-snapshot.nix
                  { };
              deskflowWatchdogRenderTest = import ./tests/hammerspoon-deskflow-watchdog/render.test.nix {
                inherit pkgs;
              };
              deskflowWatchdogModuleTest = import ./tests/hammerspoon-deskflow-watchdog/module.test.nix {
                inherit pkgs;
                inherit (inputs) home-manager;
              };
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
              timezoneMenubarContribution = import ./home-manager/common/hammerspoon-timezone-menubar/render.nix timezoneMenubarTimezones;
              timezoneMenubarRenderTest = import ./tests/hammerspoon-timezone-menubar/render.test.nix {
                inherit pkgs;
              };
              timezoneMenubarModuleTest = import ./tests/hammerspoon-timezone-menubar/module.test.nix {
                inherit pkgs;
                inherit (inputs) home-manager;
              };
              renderDeskflowWatchdog = import ./home-manager/common/hammerspoon-deskflow-watchdog/render.nix {
                trustedSnapshotHelper = deskflowProcessSnapshot;
              };
              deskflowWatchdogServerContribution = renderDeskflowWatchdog {
                role = "server";
                snapshotCommand = "${deskflowProcessSnapshot}/bin/deskflow-process-snapshot";
              };
              deskflowWatchdogSemanticConfig = {
                keybindings = [ ];
                extraConfig = deskflowWatchdogServerContribution;
                reloadOnConfigChange = true;
              };
              deskflowWatchdogSemantic = mkSemanticCheck deskflowWatchdogSemanticConfig;
              deskflowWatchdogBogusApi = "deskflowWatchdogBogusApi";
              deskflowWatchdogBogusInit = pkgs.writeText "hammerspoon-deskflow-watchdog-bogus.lua" (
                import ./home-manager/common/hammerspoon-keybindings/render.nix
                  {
                    inherit (pkgs) lib;
                  }
                  (
                    deskflowWatchdogSemanticConfig
                    // {
                      extraConfig = deskflowWatchdogServerContribution + ''
                        hs.${deskflowWatchdogBogusApi}.start()
                      '';
                    }
                  )
              );
              # The negative check re-runs the SAME lua-language-server gate as
              # mkSemanticCheck on the bogus fixture. semantic-check.nix keeps its
              # `.luarc.json` internal, so the keys are mirrored here: annotations
              # as workspace.library, `hs` deliberately NOT a declared global (so
              # member-checking stays on), undefined-field/global forced to Error,
              # checkThirdParty=false to stay offline.
              bogusInit = pkgs.writeText "hammerspoon-init-bogus.lua" (
                import ./home-manager/common/hammerspoon-keybindings/render.nix {
                  inherit (pkgs) lib;
                } hsFixtures.bogus
              );
              negativeLuarc = pkgs.writeText "hammerspoon-luarc-negative.json" (
                builtins.toJSON {
                  runtime.version = "Lua 5.4";
                  workspace = {
                    library = [ "${pkgs.hammerspoonHsAnnotations}" ];
                    checkThirdParty = false;
                  };
                  diagnostics.severity = {
                    "undefined-field" = "Error";
                    "undefined-global" = "Error";
                  };
                }
              );
            in
            {
              hammerspoon-package = pkgs.runCommand "hammerspoon-package" { } ''
                test -x ${pkgs.hammerspoon}/Applications/Hammerspoon.app/Contents/MacOS/Hammerspoon
                test -f ${pkgs.hammerspoon}/Applications/Hammerspoon.app/Contents/Resources/docs.json
                touch $out
              '';

              hammerspoon-deskflow-watchdog-tests =
                pkgs.runCommand "hammerspoon-deskflow-watchdog-tests"
                  {
                    nativeBuildInputs = [ pkgs.lua5_4 ];
                    processSnapshot = deskflowProcessSnapshot;
                  }
                  ''
                    test -x "$processSnapshot/bin/deskflow-process-snapshot"
                    lua ${./.}/tests/hammerspoon-deskflow-watchdog/fixtures.test.lua
                    lua ${./.}/tests/hammerspoon-deskflow-watchdog/model.test.lua
                    lua ${./.}/tests/hammerspoon-deskflow-watchdog/fake-hs.test.lua
                    lua ${./.}/tests/hammerspoon-deskflow-watchdog/runtime.test.lua
                    touch "$out"
                  '';

              hammerspoon-deskflow-watchdog-render =
                pkgs.runCommand "hammerspoon-deskflow-watchdog-render"
                  {
                    moduleTest = deskflowWatchdogModuleTest;
                    renderTest = deskflowWatchdogRenderTest;
                  }
                  ''
                    test -e "$moduleTest"
                    test -e "$renderTest"
                    touch "$out"
                  '';

              hammerspoon-deskflow-watchdog-semantic =
                pkgs.runCommand "hammerspoon-deskflow-watchdog-semantic"
                  {
                    nativeBuildInputs = [ pkgs.lua-language-server ];
                    positiveSemantic = deskflowWatchdogSemantic;
                  }
                  ''
                    set -eu

                    test -e "$positiveSemantic"

                    export HOME="$(mktemp -d)"
                    export XDG_CACHE_HOME="$(mktemp -d)"

                    work="$(mktemp -d)"
                    mkdir -p "$work/ws" "$work/log" "$work/meta"
                    cp ${deskflowWatchdogBogusInit} "$work/ws/init.lua"
                    cp ${negativeLuarc} "$work/ws/.luarc.json"

                    status=0
                    diagnostics="$(lua-language-server --check "$work/ws" \
                      --configpath "$work/ws/.luarc.json" \
                      --logpath "$work/log" \
                      --metapath "$work/meta" \
                      --checklevel=Error 2>&1)" || status=$?

                    printf '%s\n' "$diagnostics"

                    if [ "$status" -eq 0 ]; then
                      echo "Deskflow watchdog semantic negative check FAILED: lua-language-server accepted hs.${deskflowWatchdogBogusApi}." >&2
                      exit 1
                    fi

                    if ! printf '%s' "$diagnostics" | grep -qF 'Undefined field `${deskflowWatchdogBogusApi}`.' \
                      || ! printf '%s' "$diagnostics" | grep -qF '(undefined-field)'; then
                      echo "Deskflow watchdog semantic negative check FAILED: expected undefined-field diagnostic for '${deskflowWatchdogBogusApi}':" >&2
                      printf '%s\n' "$diagnostics" >&2
                      exit 1
                    fi

                    touch "$out"
                  '';

              # Positive (5.2): build the REAL mkSemanticCheck on a valid
              # representative fixture. `nix flake check` building this derivation
              # IS the proof that a valid rendered config passes the LuaLS
              # member-checking gate. Hermetic + aarch64-gated (5.5); no host or
              # Accessibility grant (4.4).
              hammerspoon-config-semantic = mkSemanticCheck hsFixtures.validMulti;

              # Negative (5.4): a check that PASSES only when the bogus fixture is
              # REJECTED. A failing build cannot be a passing check, and recursive
              # nix is unavailable in the flake-check sandbox, so this re-runs the
              # gate's `lua-language-server --check` on the bogus fixture's rendered
              # config and asserts a non-zero exit naming the nonexistent symbol
              # (`undefined-field` 'bogusModule'). Offline + host-free (5.5/4.4).
              hammerspoon-config-semantic-rejects-bogus =
                pkgs.runCommand "hammerspoon-config-semantic-rejects-bogus"
                  {
                    nativeBuildInputs = [ pkgs.lua-language-server ];
                  }
                  ''
                    set -eu

                    # Redirect every writable path LuaLS touches into build-temp:
                    # the store install dir is read-only. mktemp honours $TMPDIR,
                    # so no /tmp literal is used (mirrors semantic-check.nix).
                    export HOME="$(mktemp -d)"
                    export XDG_CACHE_HOME="$(mktemp -d)"

                    work="$(mktemp -d)"
                    mkdir -p "$work/ws" "$work/log" "$work/meta"
                    cp ${bogusInit} "$work/ws/init.lua"
                    cp ${negativeLuarc} "$work/ws/.luarc.json"

                    # Same invocation the gate uses; capture its exit + output
                    # instead of letting a non-zero exit abort the build.
                    status=0
                    diagnostics="$(lua-language-server --check "$work/ws" \
                      --configpath "$work/ws/.luarc.json" \
                      --logpath "$work/log" \
                      --metapath "$work/meta" \
                      --checklevel=Error 2>&1)" || status=$?

                    printf '%s\n' "$diagnostics"

                    if [ "$status" -eq 0 ]; then
                      echo "NEGATIVE semantic check FAILED: lua-language-server accepted the nonexistent hs symbol (exit 0); the bogus fixture was NOT rejected." >&2
                      exit 1
                    fi

                    if ! printf '%s' "$diagnostics" | grep -qF 'bogusModule'; then
                      echo "NEGATIVE semantic check FAILED: bogus fixture rejected (exit $status) but the diagnostic did not name 'bogusModule':" >&2
                      printf '%s\n' "$diagnostics" >&2
                      exit 1
                    fi

                    echo "NEGATIVE semantic check PASSED: nonexistent hs symbol rejected (exit $status; undefined-field naming bogusModule)."
                    touch "$out"
                  '';

              # Live mic-mute semantic check — design "Components and Interfaces →
              # Verification → #### Verification" `hammerspoon-mic-mute-semantic`
              # bullet. Feeds the personal host `home.hammerspoon` cfg (now
              # carrying the ⌃⌘⇧F12 binding + the mic-mute.lua extraConfig) through
              # the framework's real `mkSemanticCheck` gate. Building it proves the
              # mic-mute Lua references only existing `hs` symbols (Req 6.1);
              # aarch64-gated and host-free, with no Hammerspoon install, run, or
              # Accessibility grant (Req 6.3). The framework checks above are
              # unchanged.
              hammerspoon-mic-mute-semantic = mkSemanticCheck {
                inherit
                  (self.darwinConfigurations."Brandons-MacBook-Pro".config.home-manager.users.brandonmcnama.home.hammerspoon
                  )
                  keybindings
                  extraConfig
                  reloadOnConfigChange
                  ;
              };

              # Isolated caffeinate semantic check — design "#### Verification"
              # `hammerspoon-caffeinate-semantic` bullet. Feeds an ISOLATED caffeinate
              # cfg (empty keybindings, extraConfig = the caffeinate.lua) through the
              # framework's real `mkSemanticCheck`. Building it proves the caffeinate
              # Lua references only existing `hs.*` symbols (Req 7.1). Isolated input
              # keeps ownership independent of the mic-mute consumer. aarch64-gated,
              # host-free (Req 7.4); the framework + mic-mute checks are unchanged.
              hammerspoon-caffeinate-semantic = mkSemanticCheck {
                keybindings = [ ];
                extraConfig = builtins.readFile ./home-manager/common/hammerspoon-caffeinate/caffeinate.lua;
                reloadOnConfigChange = true;
              };

              # Isolated brightness-on-AC semantic check — mirrors
              # `hammerspoon-caffeinate-semantic`. Feeds an ISOLATED cfg (empty
              # keybindings, extraConfig = the brightness-ac.lua) through the
              # framework's real `mkSemanticCheck`. Building it proves the
              # brightness-ac Lua references only existing `hs.*` symbols
              # (hs.battery.powerSource, hs.battery.watcher.new, hs.brightness.set),
              # independent of whether any host enables the consumer. aarch64-gated,
              # host-free; the framework + other consumer checks are unchanged.
              hammerspoon-brightness-ac-semantic = mkSemanticCheck {
                keybindings = [ ];
                extraConfig = builtins.readFile ./home-manager/common/hammerspoon-brightness-ac/brightness-ac.lua;
                reloadOnConfigChange = true;
              };

              hammerspoon-timezone-menubar-tests =
                pkgs.runCommand "hammerspoon-timezone-menubar-tests"
                  {
                    moduleTest = timezoneMenubarModuleTest;
                    renderTest = timezoneMenubarRenderTest;
                  }
                  ''
                    test -e "$moduleTest"
                    test -e "$renderTest"
                    touch "$out"
                  '';

              hammerspoon-timezone-menubar-semantic = mkSemanticCheck {
                keybindings = [ ];
                extraConfig = timezoneMenubarContribution;
                reloadOnConfigChange = true;
              };

              # Host-wiring eval assertions (personal host) — Task 8.4; design
              # "#### Verification" host-wiring bullet + Testing Strategy →
              # Build/Integration host-wiring list. Pure eval over each darwin
              # host config plus a trivial runCommand, so no host switch or
              # Accessibility grant is needed (Req 4.4). The per-host report is
              # produced only by forcing five assertions, each naming the host
              # and the failing property:
              #   1.2     home.packages contains the hammerspoon pkg (per-user install).
              #   3.4/6.1 xdg.configFile."hammerspoon/init.lua".source is the
              #           syntax-gate derivation (named "hammerspoon-init.lua" by
              #           checked-config.nix), not a raw `.text`.
              #   6.2     the MJConfigFile default equals the XDG init.lua path.
              #   6.3     no home.file entry under ~/.hammerspoon.
              #   1.7     the login launchd agent is enabled with RunAtLoad.
              hammerspoon-host-wiring =
                let
                  hosts = [
                    "Brandons-MacBook-Pro"
                  ];
                  checkHost =
                    hostName:
                    let
                      sys = self.darwinConfigurations.${hostName}.config;
                      hm = sys.home-manager.users.brandonmcnama;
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
                      # Per-user install: no /Applications/Nix Apps path, so the
                      # agent must target the package's store-path binary.
                      agentTargetsStorePackage =
                        pkgs.lib.hasPrefix "${builtins.storeDir}/" agentTarget
                        && pkgs.lib.hasSuffix "/Applications/Hammerspoon.app/Contents/MacOS/Hammerspoon" agentTarget;
                    in
                    assert pkgs.lib.assertMsg hasPackage
                      "hammerspoon host-wiring: home.packages on ${hostName} does not contain the hammerspoon package (Req 1.2).";
                    assert pkgs.lib.assertMsg (sourceName == "hammerspoon-init.lua")
                      "hammerspoon host-wiring: xdg.configFile.\"hammerspoon/init.lua\".source on ${hostName} is not the syntax-gate output (expected derivation name \"hammerspoon-init.lua\", got \"${sourceName}\") (Req 3.4/6.1).";
                    assert pkgs.lib.assertMsg (mjConfigFile == expectedMjConfigFile)
                      "hammerspoon host-wiring: MJConfigFile default on ${hostName} is \"${mjConfigFile}\", expected \"${expectedMjConfigFile}\" (Req 6.2).";
                    assert pkgs.lib.assertMsg (dotHammerspoonFiles == [ ])
                      "hammerspoon host-wiring: ${hostName} declares home.file under ~/.hammerspoon: [ ${pkgs.lib.concatStringsSep " " dotHammerspoonFiles} ] (Req 6.3).";
                    assert pkgs.lib.assertMsg agentRunsAtLoad
                      "hammerspoon host-wiring: launchd.agents.hammerspoon on ${hostName} must be enabled with RunAtLoad=true (Req 1.7).";
                    assert pkgs.lib.assertMsg agentTargetsStorePackage
                      "hammerspoon host-wiring: launchd.agents.hammerspoon on ${hostName} must target the per-user store-path Hammerspoon binary, got \"${agentTarget}\" (Req 1.7).";
                    "${hostName}: home.packages has hammerspoon=${pkgs.lib.boolToString hasPackage}; init.lua source=${sourceName}; MJConfigFile=${mjConfigFile}; ~/.hammerspoon home.file entries=${toString (builtins.length dotHammerspoonFiles)}; launchd agent enable=${pkgs.lib.boolToString agent.enable} RunAtLoad=${pkgs.lib.boolToString agent.config.RunAtLoad} target=${agentTarget}";
                in
                pkgs.runCommand "hammerspoon-host-wiring"
                  {
                    hostReport = pkgs.lib.concatMapStringsSep "\n" checkHost hosts;
                  }
                  ''
                    printf '%s\n' "$hostReport" > $out
                  '';

              # Mic-mute wiring + teardown eval assertions (personal host) — Task
              # 4.2; design "#### Verification" `hammerspoon-mic-mute-wiring`
              # bullet. Pure eval over each darwin host config plus a trivial
              # runCommand, so no host switch or Accessibility grant is needed
              # (Req 6.3). Forcing the per-host report forces two assertions,
              # each naming the host and the failing property:
              #   6.2/5.4 exactly one ⌃⌘⇧F12 keybinding (mod set
              #           {cmd,ctrl,shift}, key "F12") whose action.lua is
              #           non-null and calls micMuteToggle.
              #   5.1/5.4 the "ears" cask is absent from homebrew.casks. A
              #           successful host-config eval also proves the ears.nix
              #           import was removed (Req 5.2). The framework checks and
              #           hammerspoon-mic-mute-semantic are unchanged.
              hammerspoon-mic-mute-wiring =
                let
                  hosts = [
                    "Brandons-MacBook-Pro"
                  ];
                  checkHost =
                    hostName:
                    let
                      sys = self.darwinConfigurations.${hostName}.config;
                      hm = sys.home-manager.users.brandonmcnama;
                      # Order-insensitive modifier set: sort both sides so
                      # [ "ctrl" "cmd" "shift" ] matches {cmd,ctrl,shift}.
                      expectedModSet = pkgs.lib.sort (x: y: x < y) [
                        "cmd"
                        "ctrl"
                        "shift"
                      ];
                      isMicBinding =
                        b:
                        pkgs.lib.sort (x: y: x < y) b.mods == expectedModSet
                        && b.key == "F12"
                        && b.action.lua != null
                        && pkgs.lib.hasInfix "micMuteToggle" b.action.lua;
                      micBindings = builtins.filter isMicBinding hm.home.hammerspoon.keybindings;
                      micBindingCount = builtins.length micBindings;
                      micBindingExactlyOne = micBindingCount == 1;
                      earsPresent = builtins.elem "ears" sys.homebrew.casks;
                      earsAbsent = !earsPresent;
                    in
                    assert pkgs.lib.assertMsg micBindingExactlyOne
                      "hammerspoon mic-mute wiring: ${hostName} must declare exactly one Cmd+Ctrl+Shift+F12 lua binding calling micMuteToggle, found ${toString micBindingCount} (Req 6.2/5.4).";
                    assert pkgs.lib.assertMsg earsAbsent
                      "hammerspoon mic-mute wiring: ${hostName} still lists the \"ears\" cask in homebrew.casks (Req 5.1/5.4).";
                    "${hostName}: mic-mute Cmd+Ctrl+Shift+F12 lua bindings=${toString micBindingCount}; ears cask present=${pkgs.lib.boolToString earsPresent}";
                in
                pkgs.runCommand "hammerspoon-mic-mute-wiring"
                  {
                    hostReport = pkgs.lib.concatMapStringsSep "\n" checkHost hosts;
                  }
                  ''
                    printf '%s\n' "$hostReport" > $out
                  '';

              # Caffeinate wiring + teardown eval assertions (personal host) — Task
              # 4.2; design "#### Verification" `hammerspoon-caffeinate-wiring`
              # bullet. Pure eval over each darwin host config plus a trivial
              # runCommand, so no host switch or Accessibility grant is needed
              # (Req 7.4). Forcing the per-host report forces, per host: the
              # caffeinate sentinel is present in the rendered home.hammerspoon
              # config (via render.nix) (Req 7.2), and the "domzilla-caffeine"
              # cask is absent from homebrew.casks (Req 6.1/7.3) — asserting on
              # The personal host is the retained host behavior. The framework,
              # mic-mute, and hammerspoon-caffeinate-semantic checks are unchanged.
              hammerspoon-caffeinate-wiring =
                let
                  hosts = [
                    "Brandons-MacBook-Pro"
                  ];
                  sentinel = "-- hammerspoon-caffeinate: menu-bar toggle";
                  renderHs = import ./home-manager/common/hammerspoon-keybindings/render.nix {
                    inherit (pkgs) lib;
                  };
                  checkHost =
                    hostName:
                    let
                      sys = self.darwinConfigurations.${hostName}.config;
                      hm = sys.home-manager.users.brandonmcnama;
                      rendered = renderHs {
                        inherit (hm.home.hammerspoon) keybindings extraConfig reloadOnConfigChange;
                      };
                      sentinelPresent = pkgs.lib.hasInfix sentinel rendered;
                      caffeineCaskPresent = builtins.elem "domzilla-caffeine" sys.homebrew.casks;
                    in
                    assert pkgs.lib.assertMsg sentinelPresent
                      "hammerspoon caffeinate wiring: ${hostName} rendered home.hammerspoon config is missing the caffeinate sentinel '${sentinel}' (Req 7.2).";
                    assert pkgs.lib.assertMsg (!caffeineCaskPresent)
                      "hammerspoon caffeinate wiring: ${hostName} still lists the \"domzilla-caffeine\" cask in homebrew.casks (Req 6.1/7.3).";
                    "${hostName}: caffeinate sentinel present=${pkgs.lib.boolToString sentinelPresent}; domzilla-caffeine cask present=${pkgs.lib.boolToString caffeineCaskPresent}";

                in
                pkgs.runCommand "hammerspoon-caffeinate-wiring"
                  {
                    hostReport = pkgs.lib.concatMapStringsSep "\n" checkHost hosts;
                  }
                  ''
                    printf '%s\n' "$hostReport" > $out
                  '';

              hammerspoon-timezone-menubar-wiring =
                let
                  hosts = [
                    "Brandons-MacBook-Pro"
                  ];
                  sentinel = "-- hammerspoon-timezone-menubar: compact world clocks";
                  renderHs = import ./home-manager/common/hammerspoon-keybindings/render.nix {
                    inherit (pkgs) lib;
                  };
                  checkHost =
                    hostName:
                    let
                      hm = self.darwinConfigurations.${hostName}.config.home-manager.users.brandonmcnama;
                      timezoneMenubar = hm.home.hammerspoon.timezoneMenubar;
                      rendered = renderHs {
                        inherit (hm.home.hammerspoon) keybindings extraConfig reloadOnConfigChange;
                      };
                      configured = timezoneMenubar.enable && timezoneMenubar.timezones == timezoneMenubarTimezones;
                      sentinelPresent = pkgs.lib.hasInfix sentinel rendered;
                    in
                    assert pkgs.lib.assertMsg configured
                      "hammerspoon timezone menubar wiring: ${hostName} does not enable the expected Toronto, UTC, and Vancouver timezones.";
                    assert pkgs.lib.assertMsg sentinelPresent
                      "hammerspoon timezone menubar wiring: ${hostName} rendered config is missing the timezone menubar sentinel.";
                    "${hostName}: configured=${pkgs.lib.boolToString configured}; sentinel present=${pkgs.lib.boolToString sentinelPresent}";
                  personalMasApps = self.darwinConfigurations."Brandons-MacBook-Pro".config.homebrew.masApps;
                  clockerPresent = builtins.hasAttr "Clocker" personalMasApps;
                in
                assert pkgs.lib.assertMsg (
                  !clockerPresent
                ) "hammerspoon timezone menubar wiring: Brandons-MacBook-Pro still installs Clocker.";
                pkgs.runCommand "hammerspoon-timezone-menubar-wiring"
                  {
                    hostReport = pkgs.lib.concatMapStringsSep "\n" checkHost hosts;
                    clockerReport = "Brandons-MacBook-Pro: Clocker present=${pkgs.lib.boolToString clockerPresent}";
                  }
                  ''
                    printf '%s\n' "$hostReport" > "$out"
                    printf '%s\n' "$clockerReport" >> "$out"
                  '';

              hammerspoon-deskflow-watchdog-wiring =
                let
                  sentinel = "-- deskflow-hammerspoon-watchdog:render-v1";
                  expectedSnapshotCommand = "${deskflowProcessSnapshot}/bin/deskflow-process-snapshot";
                  expectedSnapshotCommandText = builtins.unsafeDiscardStringContext expectedSnapshotCommand;
                  expectedSnapshotContext = builtins.getContext expectedSnapshotCommand;
                  expectedSnapshotContextPaths = builtins.attrNames expectedSnapshotContext;
                  watchdogDefinitionSource = builtins.unsafeDiscardStringContext "${self.outPath}/home-manager/common/hammerspoon-deskflow-watchdog";
                  count = needle: text: builtins.length (pkgs.lib.splitString needle text) - 1;
                  canonicalRole =
                    role:
                    if role == "client" then
                      "client"
                    else if role == "server" then
                      "server"
                    else
                      throw "hammerspoon Deskflow watchdog wiring: inherited Deskflow role must be client or server";
                  inspectContribution =
                    {
                      contribution,
                      definitions,
                      enabled,
                      role,
                    }:
                    let
                      expectedContributionCount = if enabled then 1 else 0;
                      canonicalContribution = renderDeskflowWatchdog {
                        inherit role;
                        snapshotCommand = expectedSnapshotCommand;
                      };
                      canonicalContributionText = builtins.unsafeDiscardStringContext canonicalContribution;
                      contributionText = builtins.unsafeDiscardStringContext contribution;
                      contributionContext = builtins.getContext contribution;
                      isWatchdogDefinition =
                        definition: builtins.isString definition.file && definition.file == watchdogDefinitionSource;
                      isCanonicalDefinition =
                        definition:
                        builtins.isString definition.value
                        && builtins.unsafeDiscardStringContext definition.value == canonicalContributionText
                        && builtins.getContext definition.value == expectedSnapshotContext;
                      definitionHasSnapshotContext =
                        definition:
                        builtins.isString definition.value
                        && pkgs.lib.any (
                          path: builtins.hasAttr path (builtins.getContext definition.value)
                        ) expectedSnapshotContextPaths;
                      watchdogDefinitions = builtins.filter isWatchdogDefinition definitions;
                      otherSourceDefinitions = builtins.filter (
                        definition: !(isWatchdogDefinition definition)
                      ) definitions;
                      canonicalDefinitions = builtins.filter isCanonicalDefinition watchdogDefinitions;
                      watchdogDefinitionCount = builtins.length watchdogDefinitions;
                      canonicalDefinitionCount = builtins.length canonicalDefinitions;
                      otherSourceDefinitionSignatures = map (definition: {
                        inherit (definition) file;
                        text = builtins.unsafeDiscardStringContext definition.value;
                        context = builtins.getContext definition.value;
                      }) otherSourceDefinitions;
                      snapshotContextDefinitionCount = builtins.length (
                        builtins.filter definitionHasSnapshotContext watchdogDefinitions
                      );
                      canonicalContributionCount = count canonicalContributionText contributionText;
                      sentinelCount = count sentinel contributionText;
                      snapshotContextMatches =
                        if enabled then
                          contributionContext == expectedSnapshotContext
                        else
                          pkgs.lib.all (path: !(builtins.hasAttr path contributionContext)) expectedSnapshotContextPaths;
                    in
                    {
                      inherit
                        canonicalContributionCount
                        canonicalDefinitionCount
                        expectedContributionCount
                        otherSourceDefinitionSignatures
                        sentinelCount
                        snapshotContextDefinitionCount
                        snapshotContextMatches
                        watchdogDefinitionCount
                        ;
                      valid =
                        watchdogDefinitionCount == expectedContributionCount
                        && canonicalDefinitionCount == watchdogDefinitionCount
                        && canonicalContributionCount == expectedContributionCount
                        && sentinelCount == expectedContributionCount
                        && snapshotContextDefinitionCount == expectedContributionCount
                        && snapshotContextMatches;
                    };
                  contributionInspectionModule =
                    { lib, options, ... }:
                    {
                      options.home.hammerspoon.deskflowWatchdogWiringDefinitions = lib.mkOption {
                        type = lib.types.anything;
                        internal = true;
                        readOnly = true;
                      };
                      config.home.hammerspoon.deskflowWatchdogWiringDefinitions =
                        options.home.hammerspoon.extraConfig.definitionsWithLocations;
                    };
                  inspectedHost =
                    hostName: modules:
                    (self.darwinConfigurations.${hostName}.extendModules {
                      modules = modules ++ [
                        {
                          home-manager.sharedModules = [ contributionInspectionModule ];
                        }
                      ];
                    }).config.home-manager.users.brandonmcnama;
                  validateConfig =
                    {
                      baselineHm,
                      hm,
                      expectedEnabled,
                      expectedRole,
                    }:
                    let
                      watchdog = hm.home.hammerspoon.deskflowWatchdog;
                      role = canonicalRole hm.home.deskflow.role;
                      contribution = hm.home.hammerspoon.extraConfig;
                      inspection = inspectContribution {
                        inherit contribution role;
                        definitions = hm.home.hammerspoon.deskflowWatchdogWiringDefinitions;
                        enabled = expectedEnabled;
                      };
                      baselineInspection = inspectContribution {
                        contribution = baselineHm.home.hammerspoon.extraConfig;
                        definitions = baselineHm.home.hammerspoon.deskflowWatchdogWiringDefinitions;
                        enabled = false;
                        inherit role;
                      };
                      otherSourceDefinitionsMatch =
                        inspection.otherSourceDefinitionSignatures == baselineInspection.otherSourceDefinitionSignatures;
                    in
                    {
                      inherit
                        baselineInspection
                        inspection
                        otherSourceDefinitionsMatch
                        role
                        watchdog
                        ;
                      deskflowEnabled = hm.home.deskflow.enable;
                      enableMatches = watchdog.enable == expectedEnabled;
                      roleMatches = role == expectedRole;
                      valid =
                        watchdog.enable == expectedEnabled
                        && (!expectedEnabled || hm.home.deskflow.enable)
                        && role == expectedRole
                        && inspection.valid
                        && baselineInspection.valid
                        && otherSourceDefinitionsMatch;
                    };
                  checkConfig =
                    {
                      baselineHm,
                      label,
                      hm,
                      expectedEnabled,
                      expectedRole,
                    }:
                    let
                      validation = validateConfig {
                        inherit
                          baselineHm
                          expectedEnabled
                          expectedRole
                          hm
                          ;
                      };
                      inherit (validation) inspection;
                    in
                    assert pkgs.lib.assertMsg validation.valid
                      "hammerspoon Deskflow watchdog wiring: ${label} failed host validation: enable matches=${pkgs.lib.boolToString validation.enableMatches}; Deskflow enabled=${pkgs.lib.boolToString validation.deskflowEnabled}; role matches=${pkgs.lib.boolToString validation.roleMatches}; watchdog-source definitions=${toString inspection.watchdogDefinitionCount}/${toString inspection.expectedContributionCount}; canonical watchdog-source definitions=${toString inspection.canonicalDefinitionCount}; canonical chunks=${toString inspection.canonicalContributionCount}; sentinels=${toString inspection.sentinelCount}; helper-context definitions=${toString inspection.snapshotContextDefinitionCount}; helper context matches=${pkgs.lib.boolToString inspection.snapshotContextMatches}; disabled baseline valid=${pkgs.lib.boolToString validation.baselineInspection.valid}; other-source definitions match disabled baseline=${pkgs.lib.boolToString validation.otherSourceDefinitionsMatch} (requirements 6.1, 6.2, 6.3, 6.4, 7.5).";
                    "${label}: watchdog enable=${pkgs.lib.boolToString validation.watchdog.enable}; Deskflow enable=${pkgs.lib.boolToString validation.deskflowEnabled}; inherited role=${builtins.toJSON validation.role}; watchdog-source definitions=${toString inspection.watchdogDefinitionCount}; canonical watchdog-source definitions=${toString inspection.canonicalDefinitionCount}; canonical chunks=${toString inspection.canonicalContributionCount}; sentinels=${toString inspection.sentinelCount}; helper-context definitions=${toString inspection.snapshotContextDefinitionCount}; disabled baseline valid=${pkgs.lib.boolToString validation.baselineInspection.valid}; other-source definitions match disabled baseline=${pkgs.lib.boolToString validation.otherSourceDefinitionsMatch}; helper path=${expectedSnapshotCommandText}";

                  enabledFixtureBaseModule = {
                    home-manager.users.brandonmcnama.home.deskflow.enable = pkgs.lib.mkForce true;
                  };
                  personal = inspectedHost "Brandons-MacBook-Pro" [ ];
                  personalWithoutWatchdog = inspectedHost "Brandons-MacBook-Pro" [
                    {
                      home-manager.users.brandonmcnama.home.hammerspoon.deskflowWatchdog.enable = pkgs.lib.mkForce false;
                    }
                  ];
                  # The personal host ships Deskflow disabled
                  # (configurations/personal/home-manager/deskflow.nix), so
                  # check the real host's wiring against its actual enablement
                  # and keep enabled-path coverage on a forced-on fixture.
                  personalCheck = checkConfig {
                    baselineHm = personalWithoutWatchdog;
                    label = "Brandons-MacBook-Pro";
                    hm = personal;
                    expectedEnabled = personal.home.hammerspoon.deskflowWatchdog.enable;
                    expectedRole = canonicalRole personal.home.deskflow.role;
                  };
                  enabledFixture = inspectedHost "Brandons-MacBook-Pro" [
                    enabledFixtureBaseModule
                    {
                      home-manager.users.brandonmcnama.home.hammerspoon.deskflowWatchdog.enable = pkgs.lib.mkForce true;
                    }
                  ];
                  enabledFixtureWithoutWatchdog = inspectedHost "Brandons-MacBook-Pro" [
                    enabledFixtureBaseModule
                    {
                      home-manager.users.brandonmcnama.home.hammerspoon.deskflowWatchdog.enable = pkgs.lib.mkForce false;
                    }
                  ];
                  enabledFixtureCheck = checkConfig {
                    baselineHm = enabledFixtureWithoutWatchdog;
                    label = "Brandons-MacBook-Pro (enabled fixture)";
                    hm = enabledFixture;
                    expectedEnabled = true;
                    expectedRole = "server";
                  };
                  hostReport = pkgs.lib.concatStringsSep "\n" [
                    personalCheck
                    enabledFixtureCheck
                  ];

                  sourceForgedContributionModule = {
                    _file = watchdogDefinitionSource;
                    home.hammerspoon.extraConfig = ''
                      -- forged unconditional watchdog-source contribution
                    '';
                  };
                  sourceForgedHost =
                    hostName: modules:
                    inspectedHost hostName (
                      [
                        {
                          home-manager.sharedModules = [ sourceForgedContributionModule ];
                        }
                      ]
                      ++ modules
                    );
                  sourceForgedPersonal = sourceForgedHost "Brandons-MacBook-Pro" [ ];
                  sourceForgedPersonalWithoutWatchdog = sourceForgedHost "Brandons-MacBook-Pro" [
                    {
                      home-manager.users.brandonmcnama.home.hammerspoon.deskflowWatchdog.enable = pkgs.lib.mkForce false;
                    }
                  ];
                  rejectedConfig =
                    args:
                    assert pkgs.lib.assertMsg (
                      !(builtins.tryEval (builtins.deepSeq (checkConfig args) true)).success
                    ) "hammerspoon Deskflow watchdog wiring source-forged host was accepted: ${args.label}";
                    args.label;
                  sourceForgedReport = pkgs.lib.concatStringsSep ", " [
                    (rejectedConfig {
                      baselineHm = sourceForgedPersonalWithoutWatchdog;
                      label = "source-forged Brandons-MacBook-Pro";
                      hm = sourceForgedPersonal;
                      expectedEnabled = true;
                      expectedRole = "server";
                    })
                  ];

                  emptySnapshotContext = builtins.substring 0 0 expectedSnapshotCommand;
                  canonicalServerContribution = renderDeskflowWatchdog {
                    role = "server";
                    snapshotCommand = expectedSnapshotCommand;
                  };
                  canonicalServerText = builtins.unsafeDiscardStringContext canonicalServerContribution;
                  trustedDefinition = value: {
                    file = watchdogDefinitionSource;
                    inherit value;
                  };
                  inspectServerFixture =
                    contribution: definitions:
                    inspectContribution {
                      inherit contribution definitions;
                      enabled = true;
                      role = "server";
                    };
                  rejectedFixture =
                    label: inspection:
                    assert pkgs.lib.assertMsg (
                      !inspection.valid
                    ) "hammerspoon Deskflow watchdog wiring adversarial fixture was accepted: ${label}";
                    label;
                  commentedScattered = ''
                    ${sentinel}
                    -- local role = "server"
                    -- local snapshotCommand = ${builtins.toJSON expectedSnapshotCommandText}
                  ''
                  + emptySnapshotContext;
                  detachedContextContribution = canonicalServerText + emptySnapshotContext;
                  conflictingRole = ''
                    local role = "client"
                  '';
                  duplicateHelper = ''
                    local snapshotCommand = "/nix/store/00000000000000000000000000000000-forged/bin/deskflow-process-snapshot"
                  '';
                  multipleLocalDeclaration = ''
                    local role, snapshotCommand = "client", "/tmp/forged-helper"
                  '';
                  commentSeparatedDeclarations = ''
                    local role -- comment before assignment
                    = "client"
                    local snapshotCommand -- another comment before assignment
                    = "/tmp/forged-helper"
                  '';
                  forgedHelperContribution =
                    builtins.replaceStrings
                      [ expectedSnapshotCommandText ]
                      [ "/nix/store/00000000000000000000000000000000-forged/bin/deskflow-process-snapshot" ]
                      canonicalServerText
                    + emptySnapshotContext;
                  duplicateSentinel = "\n${sentinel}\n";
                  canonicalServerInspection = inspectServerFixture canonicalServerContribution [
                    (trustedDefinition canonicalServerContribution)
                  ];
                  duplicateRoleInspection = inspectServerFixture (canonicalServerContribution + conflictingRole) [
                    (trustedDefinition canonicalServerContribution)
                    (trustedDefinition conflictingRole)
                  ];
                  duplicateHelperInspection = inspectServerFixture (canonicalServerContribution + duplicateHelper) [
                    (trustedDefinition canonicalServerContribution)
                    (trustedDefinition duplicateHelper)
                  ];
                  multipleLocalInspection =
                    inspectServerFixture (canonicalServerContribution + multipleLocalDeclaration)
                      [
                        (trustedDefinition canonicalServerContribution)
                        (trustedDefinition multipleLocalDeclaration)
                      ];
                  commentSeparatedInspection =
                    inspectServerFixture (canonicalServerContribution + commentSeparatedDeclarations)
                      [
                        (trustedDefinition canonicalServerContribution)
                        (trustedDefinition commentSeparatedDeclarations)
                      ];
                  adversarialReport =
                    assert pkgs.lib.assertMsg canonicalServerInspection.valid
                      "hammerspoon Deskflow watchdog wiring rejected the canonical adversarial baseline";
                    pkgs.lib.concatStringsSep ", " [
                      (rejectedFixture "commented/scattered markers" (
                        inspectServerFixture commentedScattered [ (trustedDefinition commentedScattered) ]
                      ))
                      (rejectedFixture "helper context detached from canonical chunk" (
                        inspectServerFixture detachedContextContribution [
                          (trustedDefinition canonicalServerText)
                          (trustedDefinition emptySnapshotContext)
                        ]
                      ))
                      (rejectedFixture "duplicate/conflicting role declaration" duplicateRoleInspection)
                      (rejectedFixture "duplicate/forged helper declaration" duplicateHelperInspection)
                      (rejectedFixture "multiple local declaration" multipleLocalInspection)
                      (rejectedFixture "comment-separated declarations" commentSeparatedInspection)
                      (rejectedFixture "forged helper in rendered chunk" (
                        inspectServerFixture forgedHelperContribution [
                          (trustedDefinition forgedHelperContribution)
                        ]
                      ))
                      (rejectedFixture "contextless helper in canonical text" (
                        inspectServerFixture canonicalServerText [ (trustedDefinition canonicalServerText) ]
                      ))
                      (rejectedFixture "duplicate sentinel" (
                        inspectServerFixture (canonicalServerContribution + duplicateSentinel) [
                          (trustedDefinition canonicalServerContribution)
                          (trustedDefinition duplicateSentinel)
                        ]
                      ))
                      (rejectedFixture "duplicate canonical chunk" (
                        inspectServerFixture (canonicalServerContribution + canonicalServerContribution) [
                          (trustedDefinition canonicalServerContribution)
                          (trustedDefinition canonicalServerContribution)
                        ]
                      ))
                    ];
                in
                pkgs.runCommand "hammerspoon-deskflow-watchdog-wiring"
                  {
                    inherit
                      adversarialReport
                      hostReport
                      sourceForgedReport
                      ;
                    snapshotHelper = deskflowProcessSnapshot;
                  }
                  ''
                    set -eu
                    test -x "$snapshotHelper/bin/deskflow-process-snapshot"
                    printf '%s\n' "$hostReport" > "$out"
                    printf 'canonical fixture accepted; adversarial fixtures rejected: %s\n' "$adversarialReport" >> "$out"
                    printf 'actual host predicate rejected source-forged hosts: %s\n' "$sourceForgedReport" >> "$out"
                  '';
            }
          );

          # Deskflow renderer checks (deskflow-config spec, task 4.1; design
          # "#### flake.nix checks (aarch64-darwin)" deskflow-render bullet +
          # "## Testing Strategy"). aarch64-gated optionalAttrs let-binding so
          # task 4.2 can add deskflow-host-wiring to the same attrset. Imports
          # the PURE renderer with fully-resolved fixtures and forces the
          # rendered text via Nix-level assertMsg gating a trivial runCommand
          # (mirroring the hammerspoon checks), so the asserts fire in CI
          # without a host switch (design "Error Handling": checks force .text).
          deskflowChecks = pkgs.lib.optionalAttrs (system == "aarch64-darwin") (
            let
              inherit (pkgs) lib;
              renderDeskflow = import ./home-manager/common/deskflow/render.nix {
                inherit (pkgs) lib;
              };

              # Fully-resolved base client snapshot: every field render.nix
              # reads, so the derived fixtures override only what they exercise.
              # externalConfigFile is a neutral placeholder path (not a real
              # host path) to satisfy the no-hardcoded-/Users pre-commit hook.
              clientFix = {
                enable = true;
                role = "client";
                computerName = null;
                port = 24800;
                tls = {
                  enable = true;
                  checkFingerprints = true;
                  certificateFile = null;
                  keySize = 2048;
                  trustedFingerprints = [ ];
                };
                log = {
                  level = "INFO";
                  toFile = false;
                  file = null;
                };
                gui = {
                  startCoreWithGui = true;
                  closeToTray = true;
                  autoHide = false;
                  enableUpdateCheck = false;
                  closeReminder = false;
                  showGenericClientFailureDialog = false;
                  shownFirstConnectedMessage = true;
                  shownServerFirstStartMessage = true;
                };
                client = {
                  remoteHost = "myserver";
                  invertScroll = {
                    x = false;
                    y = false;
                  };
                  scrollScale = {
                    x = 1.0;
                    y = 1.0;
                  };
                  languageSync = true;
                };
                server = {
                  externalConfigFile = "/home/x/Library/Deskflow/deskflow-server.conf";
                  screens = [ ];
                  aliases = { };
                  links = [ ];
                  options = { };
                };
              };

              # Server fixture: two ordered screens plus one rightward link, so
              # the layout exercises ordered `section: screens`/`section: links`.
              serverFix = clientFix // {
                role = "server";
                server = clientFix.server // {
                  screens = [
                    { name = "deskhub"; }
                    { name = "laptop"; }
                  ];
                  links = [
                    {
                      from = "deskhub";
                      direction = "right";
                      to = "laptop";
                      fromRange = null;
                      toRange = null;
                    }
                  ];
                };
              };

              # Personal-host cert SHA-256 (public hash; 64 lowercase hex).
              trustedFp = "4a9f1514fc4bf5af3dec2f62b272fa84188e4d6554c53146a98fe761d7cf2701";
              trustedFpFix = clientFix // {
                tls = clientFix.tls // {
                  trustedFingerprints = [ trustedFp ];
                };
              };
              # Malformed fingerprint (not 64-hex/40-hex): render must abort.
              invalidFpFix = clientFix // {
                tls = clientFix.tls // {
                  trustedFingerprints = [ "nothex" ];
                };
              };

              clientSettings = (renderDeskflow clientFix).settings;
              serverLayout = (renderDeskflow serverFix).serverConfig;
              trustOut = (renderDeskflow trustedFpFix).trustText;

              modalSuppressionLines = [
                "enableUpdateCheck=false"
                "closeReminder=false"
                "showGenericClientFailureDialog=false"
                "shownFirstConnectedMessage=true"
                "shownServerFirstStartMessage=true"
              ];
              missingModalSuppressionLines = lib.filter (
                line: !lib.hasInfix line clientSettings
              ) modalSuppressionLines;

              # Empty-value guard (Req 7.3): a curated key rendered with no value
              # is a run of non-`=` chars followed by a trailing `=` and nothing
              # else (`key=`). `coreMode=1`, section headers, and blank lines do
              # not match; the filtered list must be empty.
              emptyValueLines = lib.filter (line: builtins.match "[^=]*=" line != null) (
                lib.splitString "\n" clientSettings
              );

              # An invalid fingerprint must abort evaluation (Req 7.4, 8.4). The
              # renderer's assertMsg/throw is caught by tryEval; force trustText
              # to WHNF with seq so the throw actually fires.
              invalidEval = builtins.tryEval (builtins.seq (renderDeskflow invalidFpFix).trustText null);

              # Forcing this string forces the assert chain (it is passed to the
              # derivation env below), so any regression fails the build.
              report =
                assert lib.assertMsg (lib.hasInfix "coreMode=1" clientSettings)
                  "deskflow-render: client settings must contain coreMode=1 (client mode, Req 7.1).";
                assert lib.assertMsg (lib.hasInfix ''remoteHost="myserver"'' clientSettings)
                  ''deskflow-render: client settings must contain a quoted remoteHost="myserver" (design deskflow-render bullet).'';
                assert lib.assertMsg (missingModalSuppressionLines == [ ])
                  "deskflow-render: client settings must contain all modal-suppression lines; missing [ ${lib.concatStringsSep ", " missingModalSuppressionLines} ].";
                assert lib.assertMsg (lib.hasInfix "section: screens" serverLayout)
                  "deskflow-render: server layout must contain 'section: screens' (Req 7.2).";
                assert lib.assertMsg (lib.hasInfix "deskhub" serverLayout)
                  "deskflow-render: server layout must name the 'deskhub' screen (Req 7.2).";
                assert lib.assertMsg (lib.hasInfix "laptop" serverLayout)
                  "deskflow-render: server layout must name the 'laptop' screen (Req 7.2).";
                assert lib.assertMsg (lib.hasInfix "section: links" serverLayout)
                  "deskflow-render: server layout must contain 'section: links' (Req 7.2).";
                assert lib.assertMsg (lib.hasInfix "right = laptop" serverLayout)
                  "deskflow-render: server layout must contain the rendered link 'right = laptop' (Req 7.2).";
                assert lib.assertMsg (emptyValueLines == [ ])
                  "deskflow-render: client settings contains empty-valued key line(s) [ ${lib.concatStringsSep ", " emptyValueLines} ] (Req 7.3).";
                assert lib.assertMsg (lib.hasInfix "v2:sha256:${trustedFp}" trustOut)
                  "deskflow-render: trust text must contain the 'v2:sha256:${trustedFp}' line (Req 7.4, 8.3).";
                assert lib.assertMsg (
                  !invalidEval.success
                ) "deskflow-render: invalid fingerprint fixture should fail evaluation but did not (Req 7.4, 8.4).";
                ''
                  deskflow-render fixtures asserted:
                    client : coreMode=1 + quoted remoteHost
                    modals : update, close, connection-error, first-connected, and first-server-start dialogs suppressed
                    server : ordered section: screens (deskhub, laptop) + section: links (right = laptop)
                    guard  : no empty-valued curated key lines
                    trust  : v2:sha256:<hex> line present
                    invalid: malformed fingerprint fixture fails evaluation
                '';
            in
            {
              deskflow-render = pkgs.runCommand "deskflow-render" { inherit report; } ''
                printf '%s\n' "$report" > $out
              '';

              # Host-wiring eval assertions (personal host, forced-on fixture) —
              # deskflow-config spec task 4.2 plus the personal-host server
              # adoption. The personal host ships Deskflow disabled
              # (configurations/personal/home-manager/deskflow.nix), so the
              # fixture forces home.deskflow.enable to keep the enabled server
              # wiring covered. Pure eval over the darwin host config plus a
              # trivial runCommand; shares the aarch64 gate above (it reads
              # self.darwinConfigurations). Forcing the per-host report forces,
              # per host, assertions each naming the host and the failing
              # property:
              #   Brandons-MacBook-Pro (server): home.deskflow enabled in the
              #     server role; Deskflow.conf carries coreMode=2 + tlsEnabled=true,
              #     port=24800, keySize=4096 and a pinned certificate path; the
              #     rendered deskflow-server.conf defines the remaining screen
              #     layout (Req 6.1/7.1/8.1/8.2/4.3).
              deskflow-host-wiring =
                let
                  enabledHost =
                    hostName:
                    self.darwinConfigurations.${hostName}.extendModules {
                      modules = [
                        {
                          home-manager.users.brandonmcnama.home.deskflow.enable = lib.mkForce true;
                        }
                      ];
                    };
                  # Expected role for the remaining personal host.
                  expectedRoles = {
                    "Brandons-MacBook-Pro" = "server";
                  };
                  checkHost =
                    hostName: expectedRole:
                    let
                      hm = (enabledHost hostName).config.home-manager.users.brandonmcnama;
                      cfg = hm.home.deskflow;
                      settings = hm.home.file."Library/Deskflow/Deskflow.conf".text;
                      missingModalSuppressionLines = lib.filter (line: !lib.hasInfix line settings) modalSuppressionLines;
                    in
                    assert lib.assertMsg cfg.enable
                      "deskflow host-wiring: ${hostName} must have home.deskflow.enable=true (Req 6.1).";
                    assert lib.assertMsg (cfg.role == expectedRole)
                      "deskflow host-wiring: ${hostName} home.deskflow.role must be \"${expectedRole}\", got \"${toString cfg.role}\" (Req 6.1).";
                    assert lib.assertMsg (lib.hasInfix "tlsEnabled=true" settings)
                      "deskflow host-wiring: ${hostName} rendered Deskflow.conf must contain tlsEnabled=true (Req 7.1).";
                    assert lib.assertMsg (lib.hasInfix "port=24800" settings)
                      "deskflow host-wiring: ${hostName} rendered Deskflow.conf must contain port=24800 (Req 7.1).";
                    assert lib.assertMsg (missingModalSuppressionLines == [ ])
                      "deskflow host-wiring: ${hostName} Deskflow.conf must contain all modal-suppression lines; missing [ ${lib.concatStringsSep ", " missingModalSuppressionLines} ].";
                    let
                      layout = hm.home.file."Library/Deskflow/deskflow-server.conf".text;
                    in
                    assert lib.assertMsg (lib.hasInfix "coreMode=2" settings)
                      "deskflow host-wiring: ${hostName} Deskflow.conf must contain coreMode=2 (server mode, Req 7.1).";
                    assert lib.assertMsg (lib.hasInfix "keySize=4096" settings)
                      "deskflow host-wiring: ${hostName} Deskflow.conf must contain keySize=4096 (Req 8.2).";
                    assert lib.assertMsg (lib.hasInfix "certificate=" settings)
                      "deskflow host-wiring: ${hostName} Deskflow.conf must pin a certificate path (Req 8.1).";
                    assert lib.assertMsg (lib.hasInfix "Brandons-MacBook-Pro.local" layout)
                      "deskflow host-wiring: ${hostName} deskflow-server.conf must define the personal screen (Req 4.3).";
                    "${hostName}: enable=true role=\"server\"; coreMode=2, tlsEnabled=true, port=24800, keySize=4096, cert pinned; personal layout present";
                in
                pkgs.runCommand "deskflow-host-wiring"
                  {
                    hostReport = lib.concatStringsSep "\n" (lib.mapAttrsToList checkHost expectedRoles);
                  }
                  ''
                    printf '%s\n' "$hostReport" > $out
                  '';
            }
          );

          agentMemoryHostMatrix = import ./tests/agentmemory-opencode/host-matrix.nix {
            inherit pkgs self;
          };

          agentMemoryPersonalSecretValidation =
            import ./tests/agentmemory-opencode/personal-secret-validation.nix
              {
                inherit pkgs self;
              };

          agentMemorySecretActivator = pkgs.callPackage ./scripts/mcp-secrets-activate.nix { };

          agentMemoryMissingSecretActivation =
            import ./tests/agentmemory-opencode/missing-secret-activation.nix
              {
                activator = agentMemorySecretActivator;
                inherit pkgs;
              };

          agentMemoryObsidianImporter = pkgs.callPackage ./scripts/agentmemory-import-obsidian.nix {
            bearerReference = "fixture-bearer";
            restEndpoint = "http://127.0.0.1:3111";
          };

          agentMemoryChecks = pkgs.lib.optionalAttrs (system == "aarch64-darwin") {
            agentmemory-opencode-matrix =
              pkgs.runCommand "agentmemory-opencode-matrix"
                {
                  nativeBuildInputs = [
                    pkgs.git
                    pkgs.iii-engine
                    pkgs.nix
                    pkgs.nodejs
                    pkgs.nodejs_22
                    pkgs.lsof
                    pkgs.ps
                    # The AgentMemory CLI discovers the pinned iii binary via `which`.
                    pkgs.which
                  ];
                  inherit agentMemoryHostMatrix;
                  AGENTMEMORY_MISSING_SECRET_ACTIVATION_PROOF = agentMemoryMissingSecretActivation;
                  AGENTMEMORY_PERSONAL_SECRET_VALIDATION = agentMemoryPersonalSecretValidation;
                  AGENTMEMORY_OBSIDIAN_NODE_BIN = "${pkgs.nodejs_22}/bin/node";
                  AGENTMEMORY_OBSIDIAN_NODE_PATH = "${pkgs.obsidian-importer-deps}/lib/node_modules";
                  AGENTMEMORY_OBSIDIAN_IMPORTER_BIN = "${agentMemoryObsidianImporter}/bin/agentmemory-import-obsidian";
                  AGENTMEMORY_PACKAGE_PATH = agentMemoryPackage;
                  MCPPROXY_PACKAGE_PATH = pkgs.mcpproxy-go;
                }
                ''
                  export HOME=$(mktemp -d)
                  export NIX_CONFIG="experimental-features = nix-command flakes"
                  export AGENTMEMORY_MATRIX_HOSTS="$agentMemoryHostMatrix"
                  cp -R ${./.} source
                  chmod -R u+w source
                  cd source
                  node tests/agentmemory-opencode/index.js
                  touch $out
                '';
          };

          # Offline gh-stack-mcp verification (tasks 3.4 and 5). The nested host
          # evaluator disables unrelated Shopify-only skill and extension
          # sources so it does not fetch private repositories. The package
          # output remains a dependency, while the explicit vendored Go test
          # covers all packages. Node renders both hosts, exercises proxy
          # routing and failure isolation against local stdio fixtures, and
          # checks the operator runbook without contacting live GitHub
          # (Req 1.1, 1.6, 8.5-8.6, 9.7-9.9, 10.11-10.12, 11.1-11.4).
          ghStackMcpChecks = pkgs.lib.optionalAttrs (system == "aarch64-darwin") {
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
                }
                ''
                  export HOME="$(mktemp -d)"
                  export NIX_CONFIG="experimental-features = nix-command flakes"
                  export GOPROXY=off
                  export GOSUMDB=off
                  export GOTOOLCHAIN=local
                  cp -R ${./.} source
                  chmod -R u+w source
                  mkdir -p source/scripts/gh-stack-mcp/vendor
                  cp -R "$goModules"/. source/scripts/gh-stack-mcp/vendor/
                  chmod -R u+w source/scripts/gh-stack-mcp/vendor
                  (
                    cd source/scripts/gh-stack-mcp
                    go test -mod=vendor ./...
                  )
                  cd source
                  node --test \
                    tests/gh-stack-mcp/hm-render.test.js \
                    tests/gh-stack-mcp/proxy-contract.test.js \
                    tests/gh-stack-mcp/runbook.test.js
                  touch "$out"
                '';
          };
        in
        # Compose the root check set through the checked merger. The legacy
        # inline block is origin `legacy` until task 47 extracts it, so a
        # duplicate between it and an area origin fails with the selector and
        # both origins instead of being silently shadowed. Missing published
        # selectors are the separate `flake-layout-baseline` gate, not a
        # composition-time `expected` list.
        compat.composeRoot {
          legacy = rec {
            # Keep this block byte-identical until task 47 extracts it; only
            # the origin wiring changes in this slice.
            /*nixfmt:disable*/
          formatting = treefmtEval.${system}.config.build.check self;

          subagent-context-budget-tests =
            pkgs.runCommand "subagent-context-budget-tests"
              {
                nativeBuildInputs = [
                  pkgs.nix
                  pkgs.nodejs
                ];
                # Keep nested Home Manager evaluation offline for private Shopify-only sources.
                GH_STACK_MCP_OFFLINE_HOST_RENDER = "1";
              }
              ''
                export HOME=$(mktemp -d)
                export NIX_CONFIG="experimental-features = nix-command flakes"
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                node --test tests/subagent-context-budget/
                touch $out
              '';

          personal-tailscale-service =
            pkgs.runCommand "personal-tailscale-service"
              {
                nativeBuildInputs = [
                  pkgs.nix
                  pkgs.nodejs
                ];
              }
              ''
                export HOME=$(mktemp -d)
                export NIX_CONFIG="experimental-features = nix-command flakes"
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                node --test tests/personal-tailscale-service/
                touch $out
              '';

          omlx-service =
            pkgs.runCommand "omlx-service"
              {
                nativeBuildInputs = [
                  pkgs.git
                  pkgs.nix
                  pkgs.nodejs
                ];
                GIT_SSL_CAINFO = "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
                SSL_CERT_FILE = "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
              }
              ''
                export HOME=$(mktemp -d)
                export NIX_CONFIG="experimental-features = nix-command flakes"
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                node --test tests/omlx-service/
                touch $out
              '';

          fabro-service =
            pkgs.runCommand "fabro-service"
              {
                nativeBuildInputs = [
                  pkgs.nix
                  pkgs.nodejs
                ];
              }
              ''
                export HOME=$(mktemp -d)
                export NIX_CONFIG="experimental-features = nix-command flakes"
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                node --test tests/fabro-service/
                touch $out
              '';

          fabro-tailscale-reconcile =
            pkgs.runCommand "fabro-tailscale-reconcile"
              {
                nativeBuildInputs = [ pkgs.nodejs ];
                RECONCILE_EXECUTABLE = "${fabroTailscaleReconcile}/bin/fabro-tailscale-reconcile";
              }
              ''
                set -eu
                export HOME=$(mktemp -d)
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                node --test tests/fabro-tailscale/
                touch $out
              '';

          # lima-vm module node tests (render assertions over a standalone
          # homeManagerConfiguration + personal-host wiring).
          lima-vm-service =
            pkgs.runCommand "lima-vm-service"
              {
                nativeBuildInputs = [
                  pkgs.nix
                  pkgs.nodejs
                ];
              }
              ''
                export HOME=$(mktemp -d)
                export NIX_CONFIG="experimental-features = nix-command flakes"
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                node --test tests/lima-vm/
                touch $out
              '';

          mac-nix-remote-builder =
            pkgs.runCommand "mac-nix-remote-builder"
              {
                nativeBuildInputs = [
                  pkgs.nix
                  pkgs.nodejs
                ];
              }
              ''
                export HOME=$(mktemp -d)
                export NIX_CONFIG="experimental-features = nix-command flakes"
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                node --test tests/mac-nix-remote-builder/
                touch $out
              '';

          # Combined Linux remote-builder regression check (task 6.4). The
          # check is deliberately a pure Node suite over a JSON snapshot that
          # is evaluated here, at flake evaluation time: the aarch64-linux
          # build sandbox has no flake-input cache or Darwin builder, so a
          # nested `nix eval` of the personal Mac configuration cannot run
          # there. Evaluating the snapshot at eval time keeps every fixture
          # real (including the negative fixture modules) while the check
          # itself stays hermetic and fast.
          linux-nix-remote-builder =
            let
              inherit (pkgs) lib;
              builderConfig = self.nixosConfigurations.linux-builder.config;
              personalPinModule = {
                nix-config.linuxBuilder.hostKeyPin = ./tests/linux-nix-remote-builder/fixtures/ssh_host_ed25519_key.pub;
              };
              personalConfig =
                (self.darwinConfigurations."Brandons-MacBook-Pro".extendModules {
                  modules = [ personalPinModule ];
                }).config;
              fabroConfig = self.nixosConfigurations.fabro-vm.config;
              withBuilderFixture =
                module:
                (self.nixosConfigurations.linux-builder.extendModules {
                  modules = [ module ];
                }).config;
              withPersonalFixture =
                module:
                (self.darwinConfigurations."Brandons-MacBook-Pro".extendModules {
                  modules = [
                    personalPinModule
                    module
                  ];
                }).config;
              withFabroFixture =
                module:
                (self.nixosConfigurations.fabro-vm.extendModules {
                  modules = [ module ];
                }).config;
              buildersText =
                cfg:
                let
                  value = cfg.nix.settings.builders;
                in
                if lib.hasPrefix "@" value then builtins.readFile (lib.removePrefix "@" value) else value;
              builderSummary =
                cfg:
                let
                  ssh = cfg.services.openssh;
                  authorized = cfg.sops.secrets."builder-authorized-keys";
                  hostKey = cfg.sops.secrets."builder-ssh-host-key";
                  oauth = cfg.sops.secrets."builder-tailscale-oauth-secret";
                in
                {
                  hostPlatform = cfg.nixpkgs.hostPlatform.system;
                  extraPlatforms = cfg.nix.settings.extra-platforms;
                  maxJobs = cfg.nix.settings.max-jobs;
                  trustedUsers = cfg.nix.settings.trusted-users;
                  hostName = cfg.networking.hostName;
                  ssh = {
                    inherit (ssh)
                      enable
                      openFirewall
                      hostKeys
                      settings
                      ;
                  };
                  sshFirewall = {
                    globalAllowedTCPPorts = cfg.networking.firewall.allowedTCPPorts;
                    limaAllowedTCPPorts = cfg.networking.firewall.interfaces.eth0.allowedTCPPorts;
                    tailscaleInterface = cfg.services.tailscale.interfaceName;
                    tailscaleAllowedTCPPorts =
                      cfg.networking.firewall.interfaces.${cfg.services.tailscale.interfaceName}.allowedTCPPorts;
                  };
                  authorizedKeys = {
                    inherit (authorized) path owner mode;
                  };
                  hostKey = {
                    inherit (hostKey) path owner mode;
                  };
                  tailscaleOauth = {
                    inherit (oauth) path owner mode;
                  };
                  tailscale = {
                    inherit (cfg.services.tailscale) enable openFirewall;
                  };
                  gc = {
                    inherit (cfg.nix.gc) automatic dates options;
                  };
                  optimise = {
                    inherit (cfg.nix.optimise) automatic dates;
                  };
                };
              personalSummary =
                cfg:
                let
                  builder = cfg.home-manager.users.brandonmcnama.virtualisation.limaLinuxBuilder;
                  linuxSecret = cfg.sops.secrets."linux-builder-client-key";
                  darwinSecret = cfg.sops.secrets."mac-builder-ssh-private-key";
                in
                {
                  builder = {
                    inherit (builder) cpus memory disk;
                  };
                  buildersText = buildersText cfg;
                  maxJobs = cfg.nix.settings.max-jobs;
                  distributedBuilds = cfg.nix.distributedBuilds;
                  linuxSecret = {
                    inherit (linuxSecret) path owner mode;
                    sopsFile = toString linuxSecret.sopsFile;
                  };
                  darwinSecret = {
                    inherit (darwinSecret) path owner mode;
                    sopsFile = toString darwinSecret.sopsFile;
                  };
                };
              fabroSummary =
                cfg:
                let
                  dispatch = cfg.fabro.darwinBuilder;
                  linuxSecret = cfg.sops.secrets."linux-builder-client-key";
                in
                {
                  inherit (dispatch)
                    machine
                    linuxMachine
                    clientKeyPath
                    hostKeyPath
                    linuxClientKeyPath
                    ;
                  maxJobs = cfg.nix.settings.max-jobs;
                  distributedBuilds = cfg.nix.distributedBuilds;
                  builders = cfg.nix.settings.builders;
                  buildersUseSubstitutes = cfg.nix.settings.builders-use-substitutes;
                  linuxSecret = {
                    inherit (linuxSecret) path owner mode;
                  };
                };
              checkData = {
                builder = builderSummary builderConfig;
                personal = personalSummary personalConfig;
                fabro = fabroSummary fabroConfig;
                negative = {
                  builderWrongPlatform = builderSummary (
                    withBuilderFixture (
                      import ./tests/linux-nix-remote-builder/fixtures/builder-capability.nix {
                        hostPlatform = "x86_64-linux";
                      }
                    )
                  );
                  builderExtraPlatform = builderSummary (
                    withBuilderFixture (
                      import ./tests/linux-nix-remote-builder/fixtures/builder-capability.nix {
                        extraPlatforms = [ "x86_64-linux" ];
                      }
                    )
                  );
                  vmCpus = personalSummary (
                    withPersonalFixture (
                      import ./tests/linux-nix-remote-builder/fixtures/vm-resources.nix {
                        cpus = 2;
                      }
                    )
                  );
                  vmMemory = personalSummary (
                    withPersonalFixture (
                      import ./tests/linux-nix-remote-builder/fixtures/vm-resources.nix {
                        memory = "4GiB";
                      }
                    )
                  );
                  vmDisk = personalSummary (
                    withPersonalFixture (
                      import ./tests/linux-nix-remote-builder/fixtures/vm-resources.nix {
                        disk = "64GiB";
                      }
                    )
                  );
                  fabroUnsupportedSystem = fabroSummary (
                    withFabroFixture (
                      import ./tests/linux-nix-remote-builder/fixtures/fabro-client-dispatch.nix {
                        system = "aarch64-darwin";
                      }
                    )
                  );
                  fabroInvalidKeyPath = fabroSummary (
                    withFabroFixture (
                      import ./tests/linux-nix-remote-builder/fixtures/fabro-client-dispatch.nix {
                        clientKeyPath = "/tmp/linux-builder-client-key";
                      }
                    )
                  );
                  fabroNonzeroMaxJobs = fabroSummary (
                    withFabroFixture (
                      import ./tests/linux-nix-remote-builder/fixtures/fabro-policy.nix {
                        maxJobs = 2;
                      }
                    )
                  );
                  personalUnsupportedSystem = personalSummary (
                    withPersonalFixture (
                      import ./tests/linux-nix-remote-builder/fixtures/personal-client-dispatch.nix {
                        system = "aarch64-darwin";
                      }
                    )
                  );
                };
              };
              checkDataFile = pkgs.writeText "linux-nix-remote-builder-check-data.json" (
                builtins.toJSON checkData
              );
            in
            pkgs.runCommand "linux-nix-remote-builder"
              {
                nativeBuildInputs = [
                  pkgs.nodejs
                  pkgs.coreutils
                ];
                LINUX_NIX_REMOTE_BUILDER_DATA_FILE = checkDataFile;
              }
              ''
                set -eu
                export HOME=$(mktemp -d)
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                node --test tests/linux-nix-remote-builder/
                touch $out
              '';

          fabro-darwin-builds =
            let
              guest = self.nixosConfigurations.fabro-vm.config;
              builderHost = self.darwinConfigurations.mac-builder;
              builder = builderHost.config;
              dispatch = guest.systemd.services.fabro-darwin-builders;
              daemon = guest.systemd.services.nix-daemon;
              builderMachine = guest.fabro.darwinBuilder.machine;
              clientSecret = guest.sops.secrets."build-client-key";
              hostSecret = guest.sops.secrets."build-host-key";
              tailscaleSecret = builder.sops.secrets."builder-tailscale-oauth-secret";
              authDaemon = builder.launchd.daemons.mac-builder-tailscale-auth.serviceConfig;
              authArgs = authDaemon.ProgramArguments;
              tailscaled = builder.launchd.daemons.tailscaled;
              authorizedKeys = builder.sops.secrets."builder-authorized-keys";
              sandboxWiring = builtins.toJSON {
                mounts = guest.virtualisation.containers.containersConf.settings.containers.mounts;
                image = guest.fabro.sandboxImage.imageConfig;
                container = guest.virtualisation.containers.containersConf.settings.containers;
              };
              mounts = guest.virtualisation.containers.containersConf.settings.containers.mounts;
              imageEnv = guest.fabro.sandboxImage.imageConfig.Env;
              expectedSubstituters = [
                "https://cache.nixos.org/"
                "https://nix-community.cachix.org"
              ];
              expectedPublicKeys = [
                "cache.nixos.org-1:6NCHdD59X431o0gWypbMrAURkbJ16ZPMQFGspcDShjY="
                "nix-community.cachix.org-1:mB9FSh9qf2dCimDSUo8Zy7bkq5CX+/rkCWyvRCYg3Fs="
              ];
              assertMsg = condition: message: pkgs.lib.assertMsg condition message;
              assertions = [
                (assertMsg guest.fabro.darwinBuilder.enable "fabro-darwin-builds: Darwin dispatch must be enabled on fabro-vm.")
                (assertMsg
                  (
                    builderMachine.hostName == "mac-builder.tuxedo-musical.ts.net"
                    && builderMachine.sshUser == "nix-builder"
                    && builderMachine.system == "aarch64-darwin"
                    && builderMachine.maxJobs == 4
                    && builderMachine.speedFactor == 2
                  )
                  "fabro-darwin-builds: the guest builder entry must target the tagged Darwin builder as nix-builder."
                )
                (assertMsg guest.nix.distributedBuilds "fabro-darwin-builds: Nix distributed builds must be enabled on fabro-vm.")
                (assertMsg (
                  guest.nix.settings.builders == "@/run/fabro-darwin-builders/machines"
                ) "fabro-darwin-builds: builders must reference the runtime machines file.")
                (assertMsg (
                  guest.nix.buildMachines == [ ]
                ) "fabro-darwin-builds: dispatch must use the runtime machines file, not eval-time buildMachines.")
                (assertMsg guest.nix.settings.builders-use-substitutes "fabro-darwin-builds: dispatched builds must use builder substituters.")
                (assertMsg (
                  guest.fabro.darwinBuilder.clientKeyPath == "/run/secrets/build-client-key"
                ) "fabro-darwin-builds: the client key must be referenced by runtime path.")
                (assertMsg (
                  guest.fabro.darwinBuilder.hostKeyPath == "/run/secrets/build-host-key"
                ) "fabro-darwin-builds: the pinned host key must be referenced by runtime path.")
                (assertMsg (
                  clientSecret.path == "/run/secrets/build-client-key"
                  && clientSecret.mode == "0400"
                  && clientSecret.owner == "root"
                  && clientSecret.group == "root"
                  && hostSecret.path == "/run/secrets/build-host-key"
                  && hostSecret.mode == "0400"
                  && hostSecret.owner == "root"
                  && hostSecret.group == "root"
                ) "fabro-darwin-builds: build-session secrets must be root-only runtime files.")
                (assertMsg (
                  dispatch.serviceConfig.Type == "oneshot"
                  && dispatch.serviceConfig.RuntimeDirectory == "fabro-darwin-builders"
                  && builtins.elem "sops-install-secrets.service" dispatch.after
                  && builtins.elem "nix-daemon.service" dispatch.before
                ) "fabro-darwin-builds: the machines renderer unit must follow secrets and precede nix-daemon.")
                (assertMsg (builtins.elem "fabro-darwin-builders.service" daemon.wants) "fabro-darwin-builds: nix-daemon must want the machines renderer.")
                (assertMsg (
                  builtins.elem "fabro-darwin-builders.service" daemon.after
                  && !(builtins.elem "fabro-darwin-builders.service" daemon.requires)
                ) "fabro-darwin-builds: nix-daemon must order after, but not require, the renderer.")
                (assertMsg (builtins.elem "f /run/fabro-darwin-builders/machines 0600 root root - -" guest.systemd.tmpfiles.rules) "fabro-darwin-builds: tmpfiles must create the private runtime machines file.")
                (assertMsg
                  (
                    mounts == [
                      "type=bind,source=/nix/store,destination=/nix/store,ro"
                      "type=bind,source=/nix/var/nix/daemon-socket,destination=/nix/var/nix/daemon-socket"
                      "type=tmpfs,destination=/tmp"
                    ]
                  )
                  "fabro-darwin-builds: sandbox mounts must preserve the shared store, daemon socket, and tmpfs boundary."
                )
                (assertMsg (builtins.elem "NIX_REMOTE=daemon" imageEnv) "fabro-darwin-builds: sandbox image must use the guest Nix daemon.")
                (assertMsg (
                  builtins.match ".*build-client-key.*" sandboxWiring == null
                  && builtins.match ".*build-host-key.*" sandboxWiring == null
                  && builtins.match ".*tailscale.*" sandboxWiring == null
                  && builtins.match ".*tailnet.*" sandboxWiring == null
                ) "fabro-darwin-builds: sandbox wiring must not contain build keys or tailnet membership.")
                (assertMsg (
                  builder.nixpkgs.hostPlatform.system == "aarch64-darwin"
                ) "fabro-darwin-builds: builder host platform must be aarch64-darwin.")
                (assertMsg (
                  (builder.nix.settings."extra-platforms" or null) == null
                ) "fabro-darwin-builds: builder must not advertise extra platforms.")
                (assertMsg (
                  builder.nix.settings.substituters == expectedSubstituters
                ) "fabro-darwin-builds: builder substituters must be exactly the approved public caches.")
                (assertMsg (
                  builder.nix.settings.trusted-public-keys == expectedPublicKeys
                ) "fabro-darwin-builds: builder trusted keys must be exactly the approved public cache keys.")
                (assertMsg (
                  (builder.nix.settings."extra-substituters" or [ ]) == [ ]
                ) "fabro-darwin-builds: builder must not configure extra substituters.")
                (assertMsg (
                  (builder.nix.settings."post-build-hook" or null) == null
                ) "fabro-darwin-builds: builder must not publish outputs with a post-build hook.")
                (assertMsg (
                  builder.services.tailscale.enable
                  && toString builder.services.tailscale.package == toString builderHost.pkgs.tailscale
                  && tailscaled.serviceConfig.Label == "com.tailscale.tailscaled"
                ) "fabro-darwin-builds: builder must use the open-source Tailscale LaunchDaemon.")
                (assertMsg (
                  tailscaleSecret.path == "/run/secrets/builder-tailscale-oauth-secret"
                  && tailscaleSecret.mode == "0400"
                  && tailscaleSecret.owner == "root"
                  && tailscaleSecret.group == "wheel"
                ) "fabro-darwin-builds: builder OAuth secret must be root-only at its runtime path.")
                (assertMsg (
                  builtins.elem "--auth-key-file" authArgs
                  && builtins.elem "/run/secrets/builder-tailscale-oauth-secret" authArgs
                  && builtins.elem "--hostname" authArgs
                  && builtins.elem "mac-builder" authArgs
                  && builtins.elem "--tag" authArgs
                  && builtins.elem "tag:nix-remote-builder" authArgs
                  && authDaemon.RunAtLoad
                  && authDaemon.KeepAlive
                ) "fabro-darwin-builds: builder auth daemon must use its OAuth file and dedicated tagged identity.")
                (assertMsg
                  (
                    builtins.elem "nix-builder" builder.nix.settings.trusted-users
                    && builtins.filter (user: user != "root") builder.nix.settings.trusted-users == [ "nix-builder" ]
                    && !(builtins.elem "--ssh" tailscaled.serviceConfig.ProgramArguments)
                    && builtins.match ".*PermitRootLogin no.*" builder.services.openssh.extraConfig != null
                    &&
                      builtins.match ".*builder-authorized-keys.*" builder.system.activationScripts.postActivation.text
                      != null
                    && authorizedKeys.path == "/run/secrets/builder-authorized-keys"
                  )
                  "fabro-darwin-builds: stock SSH builds must remain restricted to the authorized nix-builder account."
                )
              ];
            in
            assert builtins.all (value: value) assertions;
            pkgs.runCommand "fabro-darwin-builds" { } ''
              touch "$out"
            '';

          # Pure-evaluation package check for the pinned iii engine and worker
          # catalog (spec iii-engine-on-the-fabro-host, tasks 4.1 and 4.2;
          # requirements 1.1–1.7, 2.1–2.10, 7.1–7.4, 7.14, 7.15; design
          # "C2: Worker catalog", "C5: Verification", and "Testing Strategy →
          # Pure-evaluation package checks"). Instantiates the repository
          # overlay chain for both required systems and asserts the engine
          # metadata against the tag-pinned artifact table in overlays/iii.nix
          # and every worker's metadata against the pinned manifest in
          # overlays/iii-workers.nix, so a repointed or floating fetch, a
          # version bump, a platform change, a dropped or injected worker, or a
          # changed URL, hash, or binary fails evaluation. Nothing here builds
          # the engine or a worker, runs a binary, or fetches during
          # evaluation: the report embeds plain metadata only, and every
          # store-path-shaped string is stripped of its context so the check
          # depends on no derivation.
          iii-packages =
            let
              inherit (pkgs) lib;
              systems = [
                "aarch64-linux"
                "aarch64-darwin"
              ];
              # Expected engine metadata, mirroring the pinned source table in
              # overlays/iii.nix (task 1.1). Keep this table next to the
              # assertions: the check is the record that a bump must touch.
              expected = {
                version = "0.26.0";
                sourceRevision = "iii/v0.26.0";
                platforms = [
                  "aarch64-darwin"
                  "aarch64-linux"
                ];
                workerCount = 73;
                sources = {
                  "aarch64-linux" = {
                    url = "https://github.com/iii-hq/iii/releases/download/iii/v0.26.0/iii-aarch64-unknown-linux-gnu.tar.gz";
                    hash = "sha256-4u5E0es48OM30+d7O4YB2ib/G9k0zIpMhJubz0FKtAs=";
                  };
                  "aarch64-darwin" = {
                    url = "https://github.com/iii-hq/iii/releases/download/iii/v0.26.0/iii-aarch64-apple-darwin.tar.gz";
                    hash = "sha256-JzApagiuWEN1ey55E61ltigpAcmLlR28IwGODrQl4oU=";
                  };
                };
              };
              # The pinned manifest is the expected catalog: attribute names,
              # versions, per-target URLs and hashes, and archive binaries all
              # come from this data file, never from a network resolver.
              workerManifest = import ./overlays/iii-workers.nix;
              manifestWorkers = workerManifest.workers;
              manifestNames = builtins.attrNames manifestWorkers;
              manifestUrls = lib.unique (
                lib.concatLists (
                  lib.mapAttrsToList (
                    _: entry: lib.mapAttrsToList (_: target: target.url) entry.targets
                  ) manifestWorkers
                )
              );
              # Every registry entry outside the official binary catalog
              # (research.md § "Worker registry facts"): binary workers missing
              # a required target, the eight official and four third-party
              # bundles, the four engine-kind names, and the executable.
              excludedNames = [
                "harness-e2e"
                "voice"
                "ios-simulator"
                "claude-code"
                "cursor"
                "onboarding"
                "opencode"
                "opengantry"
                "openwiki"
                "pi"
                "vscode"
                "audit-log"
                "hello-node"
                "hello-python"
                "tabstack"
                "configuration"
                "iii-observability"
                "iii-sandbox"
                "iii-worker-manager"
                "registry-cli"
              ];
              # Assert one cataloged worker on one system against its manifest
              # entry, then return the report line. Every message names the
              # worker and the system.
              checkWorker =
                targetSystem: systemPkgs: name:
                let
                  entry = manifestWorkers.${name};
                  target = entry.targets.${targetSystem};
                  workerSet = systemPkgs.iii-workers or { };
                  worker = if builtins.hasAttr name workerSet then workerSet.${name} else null;
                  workerVersion = worker.version or "";
                  workerUrls = map builtins.unsafeDiscardStringContext (worker.src.urls or [ ]);
                  workerHash = builtins.unsafeDiscardStringContext (worker.src.outputHash or "");
                  workerBinary = worker.meta.mainProgram or "";
                  workerPlatforms = lib.sort (a: b: a < b) (worker.meta.platforms or [ ]);
                  workerEngineVersion = worker.passthru.iiiEngineVersion or "";
                  unpinnedUrls = builtins.filter (url: !(builtins.elem url manifestUrls)) workerUrls;
                in
                assert lib.assertMsg (worker != null)
                  "iii-packages: ${targetSystem} iii-workers.${name} is missing; every pinned manifest entry must be exposed as a package.";
                assert lib.assertMsg (workerVersion == entry.version)
                  "iii-packages: ${targetSystem} iii-workers.${name}.version must be \"${entry.version}\", got \"${workerVersion}\".";
                assert lib.assertMsg (workerUrls == [ target.url ])
                  "iii-packages: ${targetSystem} iii-workers.${name}.src.urls must be exactly [ ${target.url} ], got [ ${lib.concatStringsSep " " workerUrls} ].";
                assert lib.assertMsg (unpinnedUrls == [ ])
                  "iii-packages: ${targetSystem} iii-workers.${name}.src.urls contains URLs absent from the pinned manifest: [ ${lib.concatStringsSep " " unpinnedUrls} ]; no worker may fall back to an unpinned download.";
                assert lib.assertMsg (workerHash == target.hash)
                  "iii-packages: ${targetSystem} iii-workers.${name}.src.outputHash must be \"${target.hash}\", got \"${workerHash}\".";
                assert lib.assertMsg (workerBinary == entry.binary)
                  "iii-packages: ${targetSystem} iii-workers.${name}.meta.mainProgram must be the archive binary \"${entry.binary}\", got \"${workerBinary}\".";
                assert lib.assertMsg (workerPlatforms == expected.platforms)
                  "iii-packages: ${targetSystem} iii-workers.${name}.meta.platforms must be exactly [ ${lib.concatStringsSep " " expected.platforms} ], got [ ${lib.concatStringsSep " " workerPlatforms} ].";
                assert lib.assertMsg (workerEngineVersion == expected.version)
                  "iii-packages: ${targetSystem} iii-workers.${name}.passthru.iiiEngineVersion must be \"${expected.version}\", got \"${workerEngineVersion}\".";
                "${targetSystem} iii-workers.${name}: version=${workerVersion}; src=${lib.concatStringsSep " " workerUrls}; hash=${workerHash}; binary=${workerBinary}; platforms=[ ${lib.concatStringsSep " " workerPlatforms} ]; iiiEngineVersion=${workerEngineVersion}";
              checkSystem =
                system:
                let
                  systemPkgs = import nixpkgs {
                    inherit system;
                    overlays = [ outputs.overlays.custom-packages ];
                  };
                  engine = systemPkgs.iii;
                  version = engine.version or "";
                  sourceRevision = engine.passthru.sourceRevision or "";
                  platforms = lib.sort (a: b: a < b) (engine.meta.platforms or [ ]);
                  urls = map builtins.unsafeDiscardStringContext (engine.src.urls or [ ]);
                  hash = builtins.unsafeDiscardStringContext (engine.src.outputHash or "");
                  source = expected.sources.${system};
                  workerSet = systemPkgs.iii-workers or { };
                  workerNames = builtins.attrNames workerSet;
                  missingWorkers = builtins.filter (name: !(builtins.elem name workerNames)) manifestNames;
                  unexpectedWorkers = builtins.filter (name: !(builtins.elem name manifestNames)) workerNames;
                  presentExcluded = builtins.filter (name: builtins.elem name workerNames) excludedNames;
                in
                assert lib.assertMsg (builtins.hasAttr "iii" systemPkgs)
                  "iii-packages: ${system} pkgs.iii must be provided by the repository overlay chain.";
                assert lib.assertMsg (builtins.hasAttr "iii-workers" systemPkgs)
                  "iii-packages: ${system} pkgs.iii-workers must be provided by the repository overlay chain.";
                assert lib.assertMsg (
                  version == expected.version
                ) "iii-packages: ${system} iii.version must be \"${expected.version}\", got \"${version}\".";
                assert lib.assertMsg (sourceRevision == expected.sourceRevision)
                  "iii-packages: ${system} iii.passthru.sourceRevision must be \"${expected.sourceRevision}\", got \"${sourceRevision}\".";
                assert lib.assertMsg (platforms == expected.platforms)
                  "iii-packages: ${system} iii.meta.platforms must be exactly [ ${lib.concatStringsSep " " expected.platforms} ], got [ ${lib.concatStringsSep " " platforms} ].";
                assert lib.assertMsg (urls == [ source.url ])
                  "iii-packages: ${system} iii.src.urls must be exactly [ ${source.url} ], got [ ${lib.concatStringsSep " " urls} ].";
                assert lib.assertMsg (
                  hash == source.hash
                ) "iii-packages: ${system} iii.src.outputHash must be \"${source.hash}\", got \"${hash}\".";
                assert lib.assertMsg (builtins.length workerNames == expected.workerCount)
                  "iii-packages: ${system} pkgs.iii-workers must contain exactly ${toString expected.workerCount} worker packages, got ${toString (builtins.length workerNames)} (missing from the package set: [ ${lib.concatStringsSep " " missingWorkers} ]; not in the pinned manifest: [ ${lib.concatStringsSep " " unexpectedWorkers} ]).";
                assert lib.assertMsg (missingWorkers == [ ] && unexpectedWorkers == [ ])
                  "iii-packages: ${system} pkgs.iii-workers attribute names must equal the pinned manifest keys; missing from the package set: [ ${lib.concatStringsSep " " missingWorkers} ]; not in the pinned manifest: [ ${lib.concatStringsSep " " unexpectedWorkers} ].";
                assert lib.assertMsg (presentExcluded == [ ])
                  "iii-packages: ${system} pkgs.iii-workers must exclude the non-catalog registry entries [ ${lib.concatStringsSep " " excludedNames} ]; present: [ ${lib.concatStringsSep " " presentExcluded} ].";
                lib.concatStringsSep "\n" (
                  [
                    "${system}: iii ${version} (${sourceRevision}); platforms=[ ${lib.concatStringsSep " " platforms} ]; src=${source.url}; hash=${hash}"
                  ]
                  ++ map (checkWorker system systemPkgs) manifestNames
                );
            in
            pkgs.runCommand "iii-packages"
              {
                iiiPackageReport = lib.concatStringsSep "\n" (map checkSystem systems);
              }
              ''
                printf '%s\n' "$iiiPackageReport" > "$out"
              '';

          # Pure-evaluation isolation check keeping AgentMemory's pinned iii
          # 0.11.5 runtime untouched (spec iii-engine-on-the-fabro-host, task
          # 4.3; requirements 3.1–3.8, 7.5; design "C5: Verification" and
          # "Testing Strategy → AgentMemory isolation check"). It instantiates
          # the repository overlay chain for the two Darwin systems
          # AgentMemory's overlay supports and asserts iii-engine's pname,
          # version, and platform set are unchanged. On aarch64-darwin it also
          # asserts agentmemory still carries its iiiVersion/iiiRevision
          # passthru metadata, that pkgs.iii and pkgs.iii-workers are
          # attributes and derivations distinct from pkgs.iii-engine, that no
          # engine or worker source URL or output hash is shared with
          # iii-engine, that neither new package leaks the AgentMemory
          # iiiVersion/iiiRevision passthru keys, and that the
          # agentmemory-opencode-matrix check is still declared. The
          # x86_64-darwin package set is inspected for iii-engine metadata
          # only: pkgs.iii and pkgs.iii-workers intentionally throw there. The
          # report embeds plain metadata only, with store-path context
          # discarded, so the runCommand depends on no derivation and nothing
          # is built or fetched during evaluation.
          iii-agentmemory-isolation =
            let
              inherit (pkgs) lib;
              # Systems AgentMemory's overlays/agentmemory.nix supports (3.3).
              engineSystems = [
                "aarch64-darwin"
                "x86_64-darwin"
              ];
              # The only system where the new iii packages evaluate; the
              # overlay guard throws everywhere else (3.6).
              newPackageSystem = "aarch64-darwin";
              # Expected AgentMemory engine metadata (3.1–3.3). Keep this
              # table next to the assertions: a bump must update it here.
              expectedEngine = {
                pname = "iii-engine";
                version = "0.11.5";
                platforms = [
                  "aarch64-darwin"
                  "x86_64-darwin"
                ];
              };
              # Expected AgentMemory passthru metadata (3.8).
              expectedPassthru = {
                iiiVersion = "0.11.5";
                iiiRevision = "iii/v0.11.5";
              };
              # Mirror the checks package set: the overlay chain host configs
              # use, plus unfree packages.
              mkSystemPkgs =
                system:
                import nixpkgs {
                  inherit system;
                  config.allowUnfree = true;
                  overlays = [
                    outputs.overlays.unstable-packages
                    outputs.overlays.custom-packages
                  ];
                };
              # Assert one cataloged worker is its own derivation with a
              # source and output hash disjoint from iii-engine's and with no
              # AgentMemory metadata. Every message names the worker and the
              # system.
              checkWorker =
                system: packages: engineUrls: engineHash: engineOutPath: name:
                let
                  workers = packages.iii-workers;
                  worker = workers.${name};
                  workerOutPath = builtins.unsafeDiscardStringContext "${worker}";
                  workerUrls = map builtins.unsafeDiscardStringContext (worker.src.urls or [ ]);
                  workerHash = builtins.unsafeDiscardStringContext (worker.src.outputHash or "");
                  workerPassthru = worker.passthru or { };
                  sharedUrls = builtins.filter (url: builtins.elem url engineUrls) workerUrls;
                in
                assert lib.assertMsg (workerOutPath != engineOutPath)
                  "iii-agentmemory-isolation: ${system} iii-workers.${name} must resolve to its own derivation, not iii-engine's (${engineOutPath}).";
                assert lib.assertMsg (sharedUrls == [ ])
                  "iii-agentmemory-isolation: ${system} iii-workers.${name}.src.urls must not share a source with iii-engine; shared: [ ${lib.concatStringsSep " " sharedUrls} ].";
                assert lib.assertMsg (workerHash != engineHash)
                  "iii-agentmemory-isolation: ${system} iii-workers.${name}.src.outputHash must differ from iii-engine's \"${engineHash}\".";
                assert lib.assertMsg (!(builtins.hasAttr "iiiVersion" workerPassthru))
                  "iii-agentmemory-isolation: ${system} iii-workers.${name}.passthru must not carry AgentMemory's iiiVersion metadata.";
                assert lib.assertMsg (!(builtins.hasAttr "iiiRevision" workerPassthru))
                  "iii-agentmemory-isolation: ${system} iii-workers.${name}.passthru must not carry AgentMemory's iiiRevision metadata.";
                "${system} iii-workers.${name}: version=${worker.version or ""}; src=${lib.concatStringsSep " " workerUrls}; hash=${workerHash}; outPath=${workerOutPath}; passthru=[ ${lib.concatStringsSep " " (builtins.attrNames workerPassthru)} ]";
              # Assert the AgentMemory passthru keys, the new packages'
              # distinctness and source/hash disjointness, and the unchanged
              # host-matrix check on aarch64-darwin (3.4–3.8).
              checkNewPackages =
                system: packages: engineUrls: engineHash: engineOutPath:
                let
                  agentMemoryPackage = packages.agentmemory;
                  agentMemoryPassthru = agentMemoryPackage.passthru or { };
                  agentMemoryIiiVersion = agentMemoryPassthru.iiiVersion or "";
                  agentMemoryIiiRevision = agentMemoryPassthru.iiiRevision or "";
                  inherit (packages) iii;
                  iiiPname = iii.pname or "";
                  iiiVersion = iii.version or "";
                  iiiOutPath = builtins.unsafeDiscardStringContext "${iii}";
                  iiiUrls = map builtins.unsafeDiscardStringContext (iii.src.urls or [ ]);
                  iiiHash = builtins.unsafeDiscardStringContext (iii.src.outputHash or "");
                  iiiPassthru = iii.passthru or { };
                  workerNames = builtins.attrNames packages.iii-workers;
                  sharedUrls = builtins.filter (url: builtins.elem url engineUrls) iiiUrls;
                  hostMatrixChecks = self.checks.aarch64-darwin;
                in
                assert lib.assertMsg (builtins.hasAttr "iii" packages)
                  "iii-agentmemory-isolation: ${system} pkgs.iii must be provided by the repository overlay chain as an attribute distinct from pkgs.iii-engine.";
                assert lib.assertMsg (builtins.hasAttr "iii-workers" packages)
                  "iii-agentmemory-isolation: ${system} pkgs.iii-workers must be provided by the repository overlay chain as an attribute distinct from pkgs.iii-engine.";
                assert lib.assertMsg (agentMemoryIiiVersion == expectedPassthru.iiiVersion)
                  "iii-agentmemory-isolation: ${system} agentmemory.passthru.iiiVersion must be \"${expectedPassthru.iiiVersion}\", got \"${agentMemoryIiiVersion}\".";
                assert lib.assertMsg (agentMemoryIiiRevision == expectedPassthru.iiiRevision)
                  "iii-agentmemory-isolation: ${system} agentmemory.passthru.iiiRevision must be \"${expectedPassthru.iiiRevision}\", got \"${agentMemoryIiiRevision}\".";
                assert lib.assertMsg (iiiPname == "iii")
                  "iii-agentmemory-isolation: ${system} pkgs.iii.pname must be \"iii\" (distinct from iii-engine), got \"${iiiPname}\".";
                assert lib.assertMsg (iiiOutPath != engineOutPath)
                  "iii-agentmemory-isolation: ${system} pkgs.iii must resolve to its own derivation, not iii-engine's (${engineOutPath}).";
                assert lib.assertMsg (sharedUrls == [ ])
                  "iii-agentmemory-isolation: ${system} iii.src.urls must not share a source with iii-engine; shared: [ ${lib.concatStringsSep " " sharedUrls} ].";
                assert lib.assertMsg (iiiHash != engineHash)
                  "iii-agentmemory-isolation: ${system} iii.src.outputHash must differ from iii-engine's \"${engineHash}\".";
                assert lib.assertMsg (!(builtins.hasAttr "iiiVersion" iiiPassthru))
                  "iii-agentmemory-isolation: ${system} iii.passthru must not carry AgentMemory's iiiVersion metadata.";
                assert lib.assertMsg (!(builtins.hasAttr "iiiRevision" iiiPassthru))
                  "iii-agentmemory-isolation: ${system} iii.passthru must not carry AgentMemory's iiiRevision metadata.";
                assert lib.assertMsg (builtins.hasAttr "agentmemory-opencode-matrix" hostMatrixChecks)
                  "iii-agentmemory-isolation: aarch64-darwin self.checks must still declare agentmemory-opencode-matrix; the unchanged AgentMemory host-matrix check is the consumer-resolution proof.";
                [
                  "${system} agentmemory: iiiVersion=${agentMemoryIiiVersion}; iiiRevision=${agentMemoryIiiRevision}"
                  "${system} iii: pname=${iiiPname}; version=${iiiVersion}; src=${lib.concatStringsSep " " iiiUrls}; hash=${iiiHash}; outPath=${iiiOutPath}; passthru=[ ${lib.concatStringsSep " " (builtins.attrNames iiiPassthru)} ]; workers=${toString (builtins.length workerNames)}"
                ]
                ++ map (checkWorker system packages engineUrls engineHash engineOutPath) workerNames;
              # Assert iii-engine's unchanged metadata on its two supported
              # systems; force the new packages only where they exist.
              checkSystem =
                system:
                let
                  packages = mkSystemPkgs system;
                  engine = packages.iii-engine;
                  enginePname = engine.pname or "";
                  engineVersion = engine.version or "";
                  enginePlatforms = lib.sort (a: b: a < b) (engine.meta.platforms or [ ]);
                  engineUrls = map builtins.unsafeDiscardStringContext (engine.src.urls or [ ]);
                  engineHash = builtins.unsafeDiscardStringContext (engine.src.outputHash or "");
                  engineOutPath = builtins.unsafeDiscardStringContext "${engine}";
                  newPackageReport =
                    if system == newPackageSystem then
                      checkNewPackages system packages engineUrls engineHash engineOutPath
                    else
                      [ ];
                in
                assert lib.assertMsg (builtins.hasAttr "iii-engine" packages)
                  "iii-agentmemory-isolation: ${system} pkgs.iii-engine must be provided by the AgentMemory overlay.";
                assert lib.assertMsg (enginePname == expectedEngine.pname)
                  "iii-agentmemory-isolation: ${system} iii-engine.pname must be \"${expectedEngine.pname}\", got \"${enginePname}\".";
                assert lib.assertMsg (engineVersion == expectedEngine.version)
                  "iii-agentmemory-isolation: ${system} iii-engine.version must be \"${expectedEngine.version}\", got \"${engineVersion}\".";
                assert lib.assertMsg (enginePlatforms == expectedEngine.platforms)
                  "iii-agentmemory-isolation: ${system} iii-engine.meta.platforms must be exactly [ ${lib.concatStringsSep " " expectedEngine.platforms} ], got [ ${lib.concatStringsSep " " enginePlatforms} ].";
                [
                  "${system}: iii-engine pname=${enginePname}; version=${engineVersion}; platforms=[ ${lib.concatStringsSep " " enginePlatforms} ]; src=${lib.concatStringsSep " " engineUrls}; hash=${engineHash}; outPath=${engineOutPath}"
                ]
                ++ newPackageReport;
            in
            pkgs.runCommand "iii-agentmemory-isolation"
              {
                iiiAgentMemoryIsolationReport = lib.concatStringsSep "\n" (lib.concatMap checkSystem engineSystems);
              }
              ''
                printf '%s\n' "$iiiAgentMemoryIsolationReport" > "$out"
              '';

          # Eval assertions for the fabro NixOS guest (pure eval over
          # nixosConfigurations.fabro-vm + trivial runCommand; no Linux
          # builder needed — building packages.aarch64-linux.fabro-vm-image
          # does).
          fabro-vm-guest-eval =
            let
              vm = self.nixosConfigurations.fabro-vm.config;
              kernelConfig = builtins.readFile vm.boot.kernelPackages.kernel.configfile;

              # Rendered PostgreSQL values for the cluster invariants below.
              # Each assertMsg names the option, unit, role, or extension it
              # guards, so a regression fails evaluation with that name instead
              # of a module-internal error.
              pg = vm.services.postgresql;
              pgDeclaration = vm.fabro.postgres;
              pgDeclaredRoles = builtins.attrNames pgDeclaration.roles;
              pgDeclaredDatabases = builtins.attrNames pgDeclaration.databases;
              pgExtensions = pg.finalPackage.installedExtensions or [ ];
              pgExtension =
                name: pkgs.lib.findFirst (package: (package.pname or package.name or "") == name) null pgExtensions;
              pgMissingExtensions = builtins.filter (name: pgExtension name == null) [
                "pg_textsearch"
                "pgvector"
                "pg_uuidv7"
              ];
              pgvector = pgExtension "pgvector";
              # A server unit is one whose ExecStart token is the server binary
              # or whose `script` runs it: `postgresql-setup` and the
              # provisioning oneshots execute their own unit scripts, so they
              # stay out. A second cluster adds a second executing unit here.
              pgMentionsServer = text: builtins.match ".*/bin/postgres[^a-zA-Z0-9_-].*" text != null;
              pgServerUnits = builtins.filter (
                name:
                let
                  service = vm.systemd.services.${name};
                  tokens = builtins.filter (token: token != "") (
                    pkgs.lib.splitString " " (toString (service.serviceConfig.ExecStart or ""))
                  );
                in
                builtins.any (token: builtins.match ".*/bin/postgres" token != null) tokens
                || pgMentionsServer (service.script or "")
              ) (builtins.attrNames vm.systemd.services);
              pgAuthLines = builtins.filter (line: line != "") (
                pkgs.lib.splitString "\n" (pg.authentication or "")
              );
              pgAuthTokens = line: builtins.filter (token: token != "") (pkgs.lib.splitString " " line);
              pgNonLocalAuthLines = builtins.filter (line: !(pkgs.lib.hasPrefix "local " line)) pgAuthLines;
              # Token match, not substring: a role or system account may contain
              # `host` without being a network rule.
              pgNetworkAuthLines = builtins.filter (
                line:
                builtins.any (
                  token:
                  builtins.elem token [
                    "host"
                    "hostssl"
                    "hostnossl"
                    "md5"
                    "scram-sha-256"
                  ]
                ) (pgAuthTokens line)
              ) pgAuthLines;
              pgPort = pg.settings.port or 5432;
              pgFirewallOpensPort =
                builtins.elem pgPort (vm.networking.firewall.allowedTCPPorts or [ ])
                || builtins.any (
                  range:
                  builtins.length range == 2 && pgPort >= builtins.head range && pgPort <= builtins.elemAt range 1
                ) (vm.networking.firewall.allowedTCPPortRanges or [ ]);
              pgServeExpected = [
                "--service=svc:fabro --https=443 http://127.0.0.1:32276"
                "--service=svc:litellm --https=443 http://127.0.0.1:4000"
                "--service=svc:opencode --https=443 http://127.0.0.1:4096"
                "--service=svc:iii --https=443 http://127.0.0.1:49134"
                "--service=svc:iii-console --https=443 http://127.0.0.1:3113"
              ];
              pgServe = vm.systemd.services.tailscale-serve.serviceConfig.ExecStart or [ ];
              pgServeUnchanged =
                builtins.length pgServe == 5
                && builtins.all (
                  line: builtins.any (expected: pkgs.lib.hasSuffix expected line) pgServeExpected
                ) pgServe
                && !(builtins.any (line: builtins.match ".*(postgres|5432).*" line != null) pgServe);
              # `ensureClauses` is the module's freeform role-clause surface;
              # the cluster-admin clauses must stay unset so no workload role
              # can create databases or roles.
              pgPrivilegedClauses = builtins.filter (
                user:
                let
                  clauses = user.ensureClauses or { };
                in
                builtins.any (clause: builtins.hasAttr clause clauses) [
                  "superuser"
                  "createdb"
                  "createrole"
                ]
              ) pg.ensureUsers;
              # Peer authentication needs no credential, and the declaration
              # surface has no password option: a password anywhere on the
              # declaration or on a provisioned role fails the check.
              pgPasswordDeclarations =
                map (name: "fabro.postgres.roles.${name}") (
                  builtins.filter (name: pgDeclaration.roles.${name} ? password) pgDeclaredRoles
                )
                ++ map (name: "fabro.postgres.databases.${name}") (
                  builtins.filter (name: pgDeclaration.databases.${name} ? password) pgDeclaredDatabases
                )
                ++ map (grant: "fabro.postgres.grants.${grant.database}.${grant.role}.${grant.on}") (
                  builtins.filter (grant: grant ? password) pgDeclaration.grants
                )
                ++ map (user: "services.postgresql.ensureUsers.${user.name}") (
                  builtins.filter (
                    user: user ? password || builtins.hasAttr "password" (user.ensureClauses or { })
                  ) pg.ensureUsers
                );
              # No workload's declared database identity may be the cluster
              # superuser role.
              pgPostgresIdentities =
                map (name: "fabro.postgres.roles.${name}") (
                  builtins.filter (name: name == "postgres") pgDeclaredRoles
                )
                ++ map (name: "fabro.postgres.databases.${name}") (
                  builtins.filter (name: name == "postgres") pgDeclaredDatabases
                )
                ++ map (grant: "fabro.postgres.grants role ${grant.role}") (
                  builtins.filter (grant: grant.role == "postgres") pgDeclaration.grants
                );

              # Rendered LiteLLM database wiring (configurations/fabro-vm/
              # litellm-db.nix): the proxy's database identity, the package with
              # its generated Prisma client, the socket URL, and the
              # provisioning units that must precede the proxy. Each binding
              # falls back to a null/empty value, so a missing element fails the
              # matching assertion with its own message instead of a
              # module-internal error.
              litellm = vm.services.litellm;
              litellmUnit = vm.systemd.services.litellm;
              litellmDbInitUnit = vm.systemd.services.litellm-db-init or { };
              litellmBootstrapUnit = vm.systemd.services.postgres-bootstrap or { };
              litellmGrantsUnit = vm.systemd.services.postgres-grants or { };
              litellmCatalog =
                (import ./configurations/fabro-vm/litellm-catalog.nix {
                  inherit (pkgs) lib;
                }).catalog;
              litellmDatabaseName = "litellm";
              litellmAppRole = "litellm_app";
              litellmMigratorRole = "litellm_migrator";
              litellmDatabase =
                pgDeclaration.databases.${litellmDatabaseName} or {
                  owner = null;
                  extensions = [ ];
                };
              litellmUrl = litellm.environment.DATABASE_URL or "";
              litellmUrlUser = builtins.match "postgresql://([^:@/]+)@.*" litellmUrl;
              litellmUrlDatabase = builtins.match "postgresql://[^/]*/([^?]*)\\?.*" litellmUrl;
              litellmExecText = "${toString (litellmUnit.serviceConfig.ExecStart or "")} ${
                toString (litellmUnit.script or "")
              }";
              litellmChatgptRules = builtins.filter (
                rule: builtins.match ".*chatgpt.*" rule != null
              ) vm.systemd.tmpfiles.rules;
              litellmPassthru = litellm.package.passthru or { };
              litellmPrismaClient = litellmPassthru.prismaClient or null;
              litellmRouter = litellm.settings.router_settings or { };
              litellmDecisionDeployments = builtins.filter (
                deployment: (deployment.model_name or "") == "gpt-6-luna-decisions"
              ) (litellm.settings.model_list or [ ]);
              litellmDecisionDeployment =
                if litellmDecisionDeployments == [ ] then { } else builtins.head litellmDecisionDeployments;
              litellmJudgeTokenUnit = vm.systemd.services.litellm-chatgpt-token or { };
              litellmJudgeTokenRefreshUnit = vm.systemd.services.litellm-chatgpt-token-refresh or { };
              litellmJudgeTokenTimer = vm.systemd.timers.litellm-chatgpt-token-refresh or { };
              litellmMissingUnits = builtins.filter (name: !(builtins.hasAttr name vm.systemd.services)) [
                "postgresql-setup"
                "postgres-bootstrap"
                "litellm-db-init"
                "postgres-grants"
              ];
              # Grants compared as "<scope>:<sorted privileges>" so an assertion
              # checks scope and privilege sets instead of declaration order.
              litellmGrantEntries =
                grants:
                builtins.sort builtins.lessThan (
                  map (
                    grant:
                    "${grant.on}:${builtins.concatStringsSep " " (builtins.sort builtins.lessThan grant.privileges)}"
                  ) grants
                );
              litellmAppGrantEntries = litellmGrantEntries (
                builtins.filter (
                  grant: grant.database == litellmDatabaseName && grant.role == litellmAppRole
                ) pgDeclaration.grants
              );
              litellmMigratorGrantEntries = litellmGrantEntries (
                builtins.filter (
                  grant: grant.database == litellmDatabaseName && grant.role == litellmMigratorRole
                ) pgDeclaration.grants
              );
              litellmExpectedAppGrantEntries = [
                "all-sequences:SELECT USAGE"
                "all-tables:DELETE INSERT SELECT UPDATE"
                "database:CONNECT"
                "schema:USAGE"
              ];

              # Evaluated (not rendered) engine configuration and Serve handler
              # list for the task 4.5 assertions below: the values come from
              # the guest module evaluation, so the check never reads the
              # generated YAML derivation.
              iiiConfigWorkers = vm.fabro.iii.config.workers or [ ];
              iiiConfigWorker = builtins.head iiiConfigWorkers;
              iiiConfigSerialized = builtins.toJSON vm.fabro.iii.config;
              iiiConfigNameCount =
                builtins.length (
                  builtins.filter builtins.isString (builtins.split "iii-worker-manager" iiiConfigSerialized)
                )
                - 1;
              serveExecStart = vm.systemd.services.tailscale-serve.serviceConfig.ExecStart or [ ];
              serveText = builtins.concatStringsSep " " serveExecStart;
              serveEnginePortCount =
                builtins.length (builtins.filter builtins.isString (builtins.split "49134" serveText)) - 1;
              serveConsolePortCount =
                builtins.length (builtins.filter builtins.isString (builtins.split "3113" serveText)) - 1;
              reconcileUnit = vm.systemd.services.tailscale-reconcile or { };
              reconcileTimer = vm.systemd.timers.tailscale-reconcile or { };
              reconcileExec = toString ((reconcileUnit.serviceConfig or { }).ExecStart or "");
              reconcileTimerConfig = reconcileTimer.timerConfig or { };
              consoleExecStart = vm.systemd.services.iii-console.serviceConfig.ExecStart or "";
              consoleCompose = vm.fabro.iiiConsole.composeConfig or { };
              consoleContainer = consoleCompose.containers.ade or { };
              consoleRun = consoleContainer.scripts.run or "";
              expectedConsoleExecStart = pkgs.lib.escapeShellArgs [
                (pkgs.lib.getExe vm.fabro.iii.package)
                "compose"
                "--engine"
                vm.fabro.iiiConsole.engineUrl
                "--namespace"
                "console"
                "--up"
                "-f"
                "/var/lib/iii-console/console/worker-compose.yaml"
              ];
              factoryExecStart = vm.systemd.services.iii-software-factory.serviceConfig.ExecStart or "";
              factoryCompose = vm.fabro.iiiSoftwareFactory.composeConfig or { };
              factoryContainers = factoryCompose.containers or { };
              factoryRouter = factoryContainers.llm-router or { };
              factoryProvider = factoryContainers.provider-openai or { };
              factoryState = factoryContainers.state or { };
              factoryCron = factoryContainers.cron or { };
              factoryGithub = factoryContainers.github or { };
              factoryJudge = factoryContainers.judge or { };
              factoryJudgeOpenai = factoryContainers.judge-openai or { };
              factoryRouterOverride = factoryRouter.config_override or { };
              factoryRouterProviders = factoryRouterOverride.providers or { };
              factoryRouterOpenai = factoryRouterProviders.openai or { };
              factoryGithubOverride = factoryGithub.config_override or { };
              factoryJudgeOverride = factoryJudge.config_override or { };
              factoryJudgeOpenaiOverride = factoryJudgeOpenai.config_override or { };
              factoryStateAdapter = factoryState.config_override.adapter or { };
              expectedFactoryExecStart = pkgs.lib.escapeShellArgs [
                (pkgs.lib.getExe vm.fabro.iii.package)
                "compose"
                "--engine"
                vm.fabro.iiiSoftwareFactory.engineUrl
                "--namespace"
                "software-factory"
                "--up"
                "-f"
                "/var/lib/iii-software-factory/software-factory/worker-compose.yaml"
              ];
              guestReport =
                assert pkgs.lib.assertMsg vm.services.lima.enable
                  "fabro-vm: services.lima must be enabled (lima-init + guestagent).";
                assert pkgs.lib.assertMsg vm.services.openssh.enable
                  "fabro-vm: services.openssh must be enabled (Lima connects over SSH).";
                assert pkgs.lib.assertMsg (
                  !vm.security.sudo.wheelNeedsPassword
                ) "fabro-vm: the cidata user needs passwordless sudo for Lima provisioning.";
                assert pkgs.lib.assertMsg vm.users.mutableUsers
                  "fabro-vm: users.mutableUsers must stay true (lima-init creates the user imperatively).";
                # switch-to-configuration runs user activation for every
                # logind user; without a running user manager its child cannot
                # connect to /run/user/501/bus and nixos-rebuild exits 4.
                assert pkgs.lib.assertMsg
                  (
                    vm.systemd.services ? fabro-lima-user-manager
                    && builtins.elem "multi-user.target" vm.systemd.services.fabro-lima-user-manager.wantedBy
                    && vm.systemd.services.fabro-lima-user-manager.serviceConfig.RemainAfterExit
                    && vm.systemd.services.fabro-lima-user-manager.unitConfig.Upholds == "user@501.service"
                    && pkgs.lib.hasInfix "enable-linger brandonmcnama" vm.systemd.services.fabro-lima-user-manager.script
                    && pkgs.lib.hasInfix "user@" vm.systemd.services.fabro-lima-user-manager.script
                  )
                  "fabro-vm: fabro-lima-user-manager must enable linger, start the cidata user manager, and Uphold it (switch-to-configuration connects to its dbus).";
                assert pkgs.lib.assertMsg (builtins.elem "nix-command" (
                  vm.nix.settings.experimental-features or [ ]
                )) "fabro-vm: guest nix must enable the nix-command experimental feature.";
                assert pkgs.lib.assertMsg (builtins.elem "flakes" (
                  vm.nix.settings.experimental-features or [ ]
                )) "fabro-vm: guest nix must enable the flakes experimental feature.";
                # Store maintenance (nixpkgs' nix-gc / nix-optimise
                # modules): daily reaping with the repo's shared
                # --delete-older-than 7d retention, plus the optimiser.
                assert pkgs.lib.assertMsg
                  (
                    vm.nix.gc.automatic
                    && vm.nix.gc.dates == [ "daily" ]
                    && vm.nix.gc.options == "--delete-older-than 7d"
                    && vm.nix.optimise.automatic
                    && vm.nix.optimise.dates == [ "daily" ]
                  )
                  "fabro-vm: nix.gc must run daily with --delete-older-than 7d and nix.optimise must be enabled daily.";
                assert pkgs.lib.assertMsg (
                  vm.systemd.timers ? nix-gc
                  && vm.systemd.timers ? nix-optimise
                  && builtins.elem "daily" vm.systemd.timers.nix-gc.timerConfig.OnCalendar
                  && builtins.elem "daily" vm.systemd.timers.nix-optimise.timerConfig.OnCalendar
                  && vm.systemd.timers.nix-gc.timerConfig.Persistent
                  && vm.systemd.timers.nix-optimise.timerConfig.Persistent
                ) "fabro-vm: the generated nix-gc and nix-optimise timers must fire daily and persist missed runs.";
                assert pkgs.lib.assertMsg
                  (
                    vm.systemd.services ? nix-gc
                    && vm.systemd.services.nix-gc.serviceConfig.Type == "oneshot"
                    && pkgs.lib.hasInfix "--delete-older-than 7d" vm.systemd.services.nix-gc.script
                    && pkgs.lib.hasInfix "--optimise" vm.systemd.services.nix-optimise.serviceConfig.ExecStart
                  )
                  "fabro-vm: nix-gc must collect with --delete-older-than 7d and nix-optimise must run nix-store --optimise.";
                assert pkgs.lib.assertMsg vm.virtualisation.podman.enable
                  "fabro-vm: virtualisation.podman must be enabled (the container engine behind the docker sandbox provider).";
                assert pkgs.lib.assertMsg vm.virtualisation.podman.dockerSocket.enable
                  "fabro-vm: virtualisation.podman.dockerSocket must be enabled (fabro reaches the API via /run/docker.sock).";
                # The store reaper (virtualisation.podman.autoPrune): fabro
                # runs leak containers/images/volumes into the rootful store,
                # so the generated podman-prune oneshot+timer must stay
                # enabled and hourly; a dropped `-a` silently degrades it to
                # dangling-only, and a dropped `--volumes` leaves per-run
                # volumes to accumulate.
                assert pkgs.lib.assertMsg
                  (
                    vm.virtualisation.podman.autoPrune.enable
                    && vm.virtualisation.podman.autoPrune.dates == "hourly"
                    &&
                      vm.virtualisation.podman.autoPrune.flags == [
                        "-a"
                        "--volumes"
                      ]
                  )
                  "fabro-vm: virtualisation.podman.autoPrune must be enabled hourly with the -a --volumes flags (leftover sandbox containers/images/volumes fill the guest disk).";
                assert pkgs.lib.assertMsg
                  (
                    vm.systemd.services ? podman-prune
                    && vm.systemd.services.podman-prune.serviceConfig.Type == "oneshot"
                    && pkgs.lib.hasInfix "\"system\" \"prune\" \"-f\" \"-a\" \"--volumes\"" vm.systemd.services.podman-prune.serviceConfig.ExecStart
                  )
                  "fabro-vm: the generated podman-prune service must be a oneshot running `podman system prune -f -a --volumes`.";
                assert pkgs.lib.assertMsg
                  (
                    vm.systemd.timers ? podman-prune
                    && vm.systemd.timers.podman-prune.timerConfig.OnCalendar == [ "hourly" ]
                    && vm.systemd.timers.podman-prune.timerConfig.Persistent
                    && builtins.elem "timers.target" vm.systemd.timers.podman-prune.wantedBy
                  )
                  "fabro-vm: the generated podman-prune timer must fire hourly (persistent, enabled via timers.target).";
                assert pkgs.lib.assertMsg (builtins.any (p: (p.pname or p.name or "") == "fabro")
                  vm.environment.systemPackages
                ) "fabro-vm: environment.systemPackages must contain the fabro package.";
                assert pkgs.lib.assertMsg (builtins.any (p: (p.pname or p.name or "") == "litellm")
                  vm.environment.systemPackages
                ) "fabro-vm: environment.systemPackages must contain the litellm package.";
                assert pkgs.lib.assertMsg (
                  (self.nixosConfigurations.fabro-vm.pkgs.fabro.pname or "") == "fabro"
                ) "fabro-vm: pkgs.fabro must resolve through the repo's fabro overlay.";
                assert pkgs.lib.assertMsg vm.services.litellm.enable
                  "fabro-vm: services.litellm must be enabled (the loopback LLM gateway).";
                assert pkgs.lib.assertMsg (
                  vm.systemd.services ? fabro
                ) "fabro-vm: systemd.services.fabro must be defined.";
                assert pkgs.lib.assertMsg (builtins.elem "litellm.service" vm.systemd.services.fabro.requires)
                  "fabro-vm: systemd.services.fabro must require litellm.service.";
                assert pkgs.lib.assertMsg (builtins.elem "podman.socket" vm.systemd.services.fabro.requires)
                  "fabro-vm: systemd.services.fabro must require podman.socket.";
                assert pkgs.lib.assertMsg (builtins.elem "litellm.service" vm.systemd.services.fabro.after)
                  "fabro-vm: systemd.services.fabro must start after litellm.service.";
                assert pkgs.lib.assertMsg (builtins.elem "podman.socket" vm.systemd.services.fabro.after)
                  "fabro-vm: systemd.services.fabro must start after podman.socket.";
                assert pkgs.lib.assertMsg
                  (builtins.elem "podman" vm.systemd.services.fabro.serviceConfig.SupplementaryGroups)
                  "fabro-vm: the fabro service must hold the podman group (Docker-compatible socket access).";
                # Host hooks (`[[run.hooks]]` with `sandbox = false`) are
                # spawned by the server as `sh -c` against the unit PATH;
                # without a shell package every hook dies at spawn with
                # ENOENT and silently no-ops (non-blocking).
                assert pkgs.lib.assertMsg (builtins.any (p: (p.pname or p.name or "") == "bash-interactive")
                  vm.systemd.services.fabro.path
                ) "fabro-vm: the fabro service PATH must contain bashInteractive (the `sh` host hooks spawn).";
                # The state share must be a first-class fileSystems entry:
                # nixos-lima's lima-init re-appends its fstab block only at
                # boot, so a post-boot switch would otherwise regenerate
                # /etc/fstab without the share, stop var-lib-fabro.mount,
                # and strand the fabro service (see the default.nix
                # comment on the entry). Device must equal the host
                # config's computed Lima tag so the share's mount unit
                # text is stable across switches and boots.
                assert pkgs.lib.assertMsg
                  (
                    let
                      hostTags =
                        self.darwinConfigurations."Brandons-MacBook-Pro".config.home-manager.users."brandonmcnama".virtualisation.limaVM._mountTags;
                      hostTagForFabro = builtins.head (
                        map (m: m.tag) (builtins.filter (m: m.mountPoint == "/var/lib/fabro") hostTags)
                      );
                    in
                    vm.fileSystems ? "/var/lib/fabro"
                    && vm.fileSystems."/var/lib/fabro".device == hostTagForFabro
                    && vm.fileSystems."/var/lib/fabro".fsType == "virtiofs"
                    &&
                      vm.fileSystems."/var/lib/fabro".options == [
                        "rw"
                        "nofail"
                      ]
                  )
                  "fabro-vm: fileSystems.\"/var/lib/fabro\" must declare the Lima share (virtiofs, host config's mount tag, rw+nofail) so switches keep the state share mounted.";
                assert pkgs.lib.assertMsg (
                  vm.sops.age.keyFile == "/var/lib/sops-nix/key.txt"
                ) "fabro-vm: sops.age.keyFile must point at the guest's age key.";
                assert pkgs.lib.assertMsg
                  (
                    builtins.hasAttr "fabro-session-secret" vm.sops.secrets
                    && builtins.hasAttr "fabro-dev-token" vm.sops.secrets
                    && builtins.hasAttr "litellm-master-key" vm.sops.secrets
                    && builtins.hasAttr "github-token" vm.sops.secrets
                  )
                  "fabro-vm: sops.secrets must declare the fabro auth pair, the litellm master key, and the host GitHub PAT.";
                assert pkgs.lib.assertMsg (builtins.all (k: vm.sops.secrets ? "${k}") (
                  builtins.attrNames vm.fabro.onePasswordSecrets
                )) "fabro-vm: every fabro.onePasswordSecrets manifest key must be declared in sops.secrets.";
                assert pkgs.lib.assertMsg (
                  vm.systemd.services.fabro.serviceConfig.EnvironmentFile == vm.sops.templates."fabro-env".path
                ) "fabro-vm: the fabro service must consume the sops-rendered env file.";
                assert pkgs.lib.assertMsg (
                  !(vm.systemd.services.fabro.serviceConfig.DynamicUser or false)
                  && (vm.systemd.services.fabro.serviceConfig.User or "") == "brandonmcnama"
                ) "fabro-vm: the fabro service must run as the Lima cidata user (the state share's VZ identity).";
                assert pkgs.lib.assertMsg
                  (
                    builtins.elem "/var/lib/fabro" (vm.systemd.services.fabro.serviceConfig.ReadWritePaths or [ ])
                    && builtins.elem "/var/lib/fabro" (
                      let
                        rmf = vm.systemd.services.fabro.unitConfig.RequiresMountsFor or "";
                      in
                      if builtins.isString rmf then pkgs.lib.splitString " " rmf else rmf
                    )
                    # Render the actual unit file, so a misnested
                    # serviceConfig/unitConfig key (or any other
                    # set-coercion failure in the unit) fails the check
                    # instead of the guest at switch time.
                    && pkgs.lib.hasInfix "RequiresMountsFor=/var/lib/fabro" vm.systemd.units."fabro.service".text
                  )
                  "fabro-vm: the fabro service must get ReadWritePaths + RequiresMountsFor on /var/lib/fabro (the host state share).";
                assert pkgs.lib.assertMsg (builtins.elem "lima-init.service" (
                  vm.systemd.services.fabro.after or [ ]
                )) "fabro-vm: the fabro service must start after lima-init (which mounts the state share).";
                assert pkgs.lib.assertMsg
                  (
                    !builtins.any (p: p.name or "" == "virtio-fs") vm.boot.kernelPatches
                    # `lib.hasInfix` overflows the evaluator stack on the
                    # multi-hundred-KB kernel config, so use split instead.
                    && builtins.length (builtins.split "CONFIG_VIRTIO_FS=m" kernelConfig) > 1
                  )
                  "fabro-vm: the stock kernel config must set CONFIG_VIRTIO_FS=m (the state share needs virtiofs) and the guest must not override the kernel derivation (a patch/extraConfig forces an in-guest source compile instead of a cache substitution).";
                assert pkgs.lib.assertMsg
                  (
                    vm.systemd.services.litellm.serviceConfig.EnvironmentFile == [
                      vm.sops.templates."litellm-env".path
                      "-${vm.services.litellm.stateDir}/openai.env"
                    ]
                  )
                  "fabro-vm: the litellm service must load LITELLM_MASTER_KEY from the sops template and the optional ChatGPT token file materialized by litellm-chatgpt-token.service.";
                # systemd exports no $HOME for the fixed litellm account
                # either; litellm imports prisma eagerly and Path.home()
                # would abort startup.
                assert pkgs.lib.assertMsg
                  ((vm.systemd.services.litellm.environment.HOME or null) == vm.services.litellm.stateDir)
                  "fabro-vm: the litellm service must export HOME (its DynamicUser unit gets none, and litellm's eager prisma import calls Path.home()).";
                # The shared PostgreSQL cluster and its declaration surface
                # (configurations/fabro-vm/postgres.nix, litellm-db.nix). Each
                # assertMsg names the option, unit, role, or extension it
                # guards, so a regression fails pure evaluation (no guest
                # package is built) with that name.
                assert pkgs.lib.assertMsg
                  (
                    pg.enable
                    && pgDeclaration.enable
                    && builtins.elem "multi-user.target" (vm.systemd.targets.postgresql.wantedBy or [ ])
                  )
                  "fabro-vm: exactly one PostgreSQL cluster must be declared and enabled: fabro.postgres.enable and services.postgresql.enable must both be true, and postgresql.target must be wanted by multi-user.target.";
                assert pkgs.lib.assertMsg (pgServerUnits == [ "postgresql" ])
                  "fabro-vm: the guest must run exactly one PostgreSQL server unit (postgresql.service); the server binary is executed by [ ${pkgs.lib.concatStringsSep ", " pgServerUnits} ] instead.";
                assert pkgs.lib.assertMsg
                  (
                    (vm.systemd.services.postgresql.serviceConfig.User or "") == "postgres"
                    && (vm.systemd.services.postgresql.serviceConfig.Group or "") == "postgres"
                  )
                  "fabro-vm: systemd.services.postgresql must run the cluster as the fixed postgres system account; got '${
                    vm.systemd.services.postgresql.serviceConfig.User or "<unset>"
                  }'.";
                assert pkgs.lib.assertMsg (pg.package.version == "18.6" && pg.finalPackage.version == "18.6")
                  "fabro-vm: services.postgresql.package (fabro.postgres.package) must be PostgreSQL 18.6 from the pinned unstable package set; got ${pg.package.version} and ${pg.finalPackage.version}.";
                assert pkgs.lib.assertMsg (pg.dataDir == "/var/lib/postgresql/18")
                  "fabro-vm: services.postgresql.dataDir (fabro.postgres.dataDir) must be /var/lib/postgresql/18 so a switch preserves databases, roles, and rows; got '${pg.dataDir}'.";
                assert pkgs.lib.assertMsg ((pg.settings.listen_addresses or null) == "")
                  "fabro-vm: services.postgresql.settings.listen_addresses must be \"\" so the cluster binds no TCP address; got '${
                    toString (pg.settings.listen_addresses or "<unset>")
                  }'.";
                assert pkgs.lib.assertMsg (pgNonLocalAuthLines == [ ])
                  "fabro-vm: every services.postgresql.authentication rule must start with 'local' (only Unix socket connections are admitted); found '${builtins.head pgNonLocalAuthLines}'.";
                assert pkgs.lib.assertMsg (pgNetworkAuthLines == [ ])
                  "fabro-vm: services.postgresql.authentication must contain no host/md5/scram rule (socket peer authentication stays credential-free); found '${builtins.head pgNetworkAuthLines}'.";
                assert pkgs.lib.assertMsg (!pgFirewallOpensPort)
                  "fabro-vm: networking.firewall must leave the PostgreSQL port ${toString pgPort} closed (no allowedTCPPorts entry and no allowedTCPPortRanges range opens it).";
                assert pkgs.lib.assertMsg pgServeUnchanged
                  "fabro-vm: systemd.services.tailscale-serve must keep exactly the svc:fabro, svc:litellm, svc:opencode, svc:iii, and svc:iii-console tcp:443 advertisements and publish nothing for PostgreSQL; got [ ${pkgs.lib.concatStringsSep " | " pgServe} ].";
                assert pkgs.lib.assertMsg (pgMissingExtensions == [ ])
                  "fabro-vm: services.postgresql.finalPackage.installedExtensions must contain the pg_textsearch, pgvector (vector), and pg_uuidv7 extension packages; missing '${builtins.head pgMissingExtensions}'.";
                assert pkgs.lib.assertMsg (pgvector != null && pkgs.lib.versionAtLeast pgvector.version "0.8.6")
                  "fabro-vm: the pgvector extension package must be version 0.8.6 or later; got '${
                    if pgvector == null then "missing" else pgvector.version
                  }'.";
                assert pkgs.lib.assertMsg
                  (pkgs.lib.hasInfix "pg_textsearch" (pg.settings.shared_preload_libraries or ""))
                  "fabro-vm: services.postgresql.settings.shared_preload_libraries must preload pg_textsearch; got '${
                    toString (pg.settings.shared_preload_libraries or "<unset>")
                  }'.";
                assert pkgs.lib.assertMsg (pg.ensureDatabases == pgDeclaredDatabases)
                  "fabro-vm: services.postgresql.ensureDatabases must equal the fabro.postgres.databases names ([ ${pkgs.lib.concatStringsSep ", " pgDeclaredDatabases} ]); got [ ${pkgs.lib.concatStringsSep ", " pg.ensureDatabases} ].";
                assert pkgs.lib.assertMsg (map (user: user.name) pg.ensureUsers == pgDeclaredRoles)
                  "fabro-vm: services.postgresql.ensureUsers names must equal the fabro.postgres.roles names ([ ${pkgs.lib.concatStringsSep ", " pgDeclaredRoles} ]); got [ ${
                    pkgs.lib.concatStringsSep ", " (map (user: user.name) pg.ensureUsers)
                  } ].";
                assert pkgs.lib.assertMsg (pgPrivilegedClauses == [ ])
                  "fabro-vm: services.postgresql.ensureUsers.${(builtins.head pgPrivilegedClauses).name}.ensureClauses must not set superuser, createdb, or createrole; no workload role administers the cluster.";
                assert pkgs.lib.assertMsg (pgPasswordDeclarations == [ ])
                  "fabro-vm: the guest must declare no PostgreSQL password (socket peer authentication needs no credential); '${builtins.head pgPasswordDeclarations}' carries one.";
                assert pkgs.lib.assertMsg (pgPostgresIdentities == [ ])
                  "fabro-vm: fabro.postgres must not declare the postgres superuser identity for a workload; '${builtins.head pgPostgresIdentities}' does.";
                # LiteLLM's state store: the `litellm` database, its two
                # distinct roles, and the application role's exact grant set
                # (configurations/fabro-vm/litellm-db.nix). The migration role
                # owns the database and the schema-initialization unit creates
                # its objects; the application role holds only CONNECT, schema
                # USAGE, and table/sequence DML, so it can never create, alter,
                # or drop a persistent object.
                assert pkgs.lib.assertMsg (pgDeclaration.databases ? litellm)
                  "fabro-vm: fabro.postgres.databases.litellm must be declared (the proxy's state store); declared databases are [ ${pkgs.lib.concatStringsSep ", " pgDeclaredDatabases} ].";
                assert pkgs.lib.assertMsg
                  (pgDeclaration.roles ? litellm_app && pgDeclaration.roles ? litellm_migrator)
                  "fabro-vm: fabro.postgres.roles must declare both litellm_app (the proxy) and litellm_migrator (schema initialization); declared roles are [ ${pkgs.lib.concatStringsSep ", " pgDeclaredRoles} ].";
                assert pkgs.lib.assertMsg
                  (litellmDatabase.owner == litellmMigratorRole && litellmDatabase.owner != litellmAppRole)
                  "fabro-vm: fabro.postgres.databases.litellm.owner must be the migration role litellm_migrator and not the application role litellm_app (Requirement 5.5: one migration role and one separate application role); got '${toString litellmDatabase.owner}'.";
                assert pkgs.lib.assertMsg
                  (
                    pgDeclaration.roles.litellm_app.systemUser == "litellm"
                    && pgDeclaration.roles.litellm_migrator.systemUser == "litellm-migrator"
                    && pgDeclaration.roles.litellm_app.systemUser != pgDeclaration.roles.litellm_migrator.systemUser
                  )
                  "fabro-vm: fabro.postgres.roles.litellm_app.systemUser must be litellm and fabro.postgres.roles.litellm_migrator.systemUser must be litellm-migrator, as two distinct fixed accounts (peer authentication maps each to its own role); got '${pgDeclaration.roles.litellm_app.systemUser}' and '${pgDeclaration.roles.litellm_migrator.systemUser}'.";
                assert pkgs.lib.assertMsg (litellmAppGrantEntries == litellmExpectedAppGrantEntries)
                  "fabro-vm: fabro.postgres.grants for litellm_app on database litellm must be exactly [ ${pkgs.lib.concatStringsSep ", " litellmExpectedAppGrantEntries} ]: CONNECT on the database, USAGE on schema public, table DML, sequence USAGE/SELECT, and no DDL privilege; got [ ${pkgs.lib.concatStringsSep ", " litellmAppGrantEntries} ].";
                assert pkgs.lib.assertMsg (litellmMigratorGrantEntries == [ ])
                  "fabro-vm: fabro.postgres.grants must not target the migration role litellm_migrator on database litellm (it owns the database; the separate application role holds the object grants); got [ ${pkgs.lib.concatStringsSep ", " litellmMigratorGrantEntries} ].";
                assert pkgs.lib.assertMsg (pgDeclaration.schemaInitUnits == [ "litellm-db-init.service" ])
                  "fabro-vm: fabro.postgres.schemaInitUnits must be [ litellm-db-init.service ] so postgres-grants and the proxy wait for the schema-initialization step; got [ ${pkgs.lib.concatStringsSep ", " pgDeclaration.schemaInitUnits} ].";
                # The proxy package and environment: `litellm-db` carries the
                # client generated from the same schema the init unit pushes,
                # the socket URL names the application role with no credential,
                # and schema updates are disabled because `litellm-db-init`
                # owns `prisma db push`.
                assert pkgs.lib.assertMsg
                  (
                    toString litellm.package == toString self.nixosConfigurations.fabro-vm.pkgs.litellm-db-unstable
                    && (litellm.package.pname or "") == "litellm"
                    && (litellm.package.version or "") == "1.108.0"
                  )
                  "fabro-vm: services.litellm.package must be pkgs.litellm-db-unstable (LiteLLM 1.108.0 with the generated Prisma client); got '${toString litellm.package}'.";
                assert pkgs.lib.assertMsg (builtins.length litellmDecisionDeployments == 1)
                  "fabro-vm: LiteLLM's model_list must contain exactly one gpt-6-luna-decisions deployment for judge-openai; got ${toString (builtins.length litellmDecisionDeployments)}.";
                assert pkgs.lib.assertMsg
                  (
                    (litellmDecisionDeployment.model_info.mode or "") == "evaluation"
                    && (litellmDecisionDeployment.litellm_params.model or "") == "openai/gpt-6-luna"
                    && (litellmDecisionDeployment.litellm_params.api_key or "") == "os.environ/OPENAI_API_KEY"
                  )
                  "fabro-vm: the gpt-6-luna-decisions deployment must be an evaluation-mode openai/gpt-6-luna deployment authenticated by os.environ/OPENAI_API_KEY.";
                assert pkgs.lib.assertMsg
                  (
                    !(litellmCatalog.openCode.models ? gpt-6-luna-decisions)
                    && !(litellmCatalog.fabro.models ? gpt-6-luna-decisions)
                  )
                  "fabro-vm: gpt-6-luna-decisions is a gateway-only Decisions model and must not appear in the OpenCode or Fabro chat model projections.";
                assert pkgs.lib.assertMsg
                  (
                    vm.systemd.services ? litellm-chatgpt-token
                    && vm.systemd.services ? litellm-chatgpt-token-refresh
                    && vm.systemd.paths ? litellm-chatgpt-token-refresh
                    && builtins.elem "paths.target" (vm.systemd.paths.litellm-chatgpt-token-refresh.wantedBy or [ ])
                    && builtins.elem "litellm.service" (litellmJudgeTokenUnit.before or [ ])
                    && builtins.elem "litellm-chatgpt-token.service" (litellmUnit.wants or [ ])
                    && builtins.elem "litellm-chatgpt-token.service" (litellmUnit.after or [ ])
                    && builtins.elem "timers.target" (litellmJudgeTokenTimer.wantedBy or [ ])
                    && (litellmJudgeTokenRefreshUnit.serviceConfig.Type or "") == "oneshot"
                  )
                  "fabro-vm: the ChatGPT token helper and its hourly refresh timer must materialize /var/lib/litellm/openai.env before litellm.service starts.";
                assert pkgs.lib.assertMsg
                  (
                    litellmPassthru ? prismaClient
                    && (litellmPrismaClient.pname or "") == "litellm-prisma-client"
                    && (litellmPassthru.prismaVersion or "") == "5.17.0"
                  )
                  "fabro-vm: services.litellm.package.passthru.prismaClient must be the generated litellm-prisma-client at Prisma 5.17.0 (the proxy imports the client generated from its own schema, never a bare prisma package); got '${
                    if litellmPrismaClient == null then "<missing>" else toString litellmPrismaClient
                  }' at Prisma '${toString (litellmPassthru.prismaVersion or "<missing>")}'.";
                assert pkgs.lib.assertMsg
                  (builtins.any (package: toString package == toString litellm.package) vm.environment.systemPackages)
                  "fabro-vm: environment.systemPackages must install the litellm-db proxy package (${toString litellm.package}).";
                assert pkgs.lib.assertMsg
                  (
                    pkgs.lib.hasInfix "host=/run/postgresql" litellmUrl
                    && litellmUrlUser == [ litellmAppRole ]
                    && litellmUrlDatabase == [ litellmDatabaseName ]
                  )
                  "fabro-vm: services.litellm.environment.DATABASE_URL must connect as litellm_app to database litellm over the Unix socket (host=/run/postgresql, Requirement 6.3); rendered user '${toString litellmUrlUser}', database '${toString litellmUrlDatabase}'.";
                assert pkgs.lib.assertMsg
                  (
                    builtins.match "postgresql://[^/@]*:[^/@]*@.*" litellmUrl == null
                    && builtins.match ".*password=.*" litellmUrl == null
                  )
                  "fabro-vm: services.litellm.environment.DATABASE_URL must carry no password in its user-information section and no password parameter (peer authentication needs no credential, Requirement 9.1).";
                assert pkgs.lib.assertMsg ((litellm.environment.DISABLE_SCHEMA_UPDATE or "") == "true")
                  "fabro-vm: services.litellm.environment.DISABLE_SCHEMA_UPDATE must be \"true\" (the separate litellm-db-init unit owns prisma db push, Requirement 7.11); got '${
                    toString (litellm.environment.DISABLE_SCHEMA_UPDATE or "<unset>")
                  }'.";
                assert pkgs.lib.assertMsg
                  (
                    litellm.environment ? PRISMA_QUERY_ENGINE_BINARY
                    && pkgs.lib.hasInfix "litellm-prisma-engines" litellm.environment.PRISMA_QUERY_ENGINE_BINARY
                    && pkgs.lib.hasSuffix "/bin/query-engine" litellm.environment.PRISMA_QUERY_ENGINE_BINARY
                  )
                  "fabro-vm: services.litellm.environment.PRISMA_QUERY_ENGINE_BINARY must be the pinned litellm-prisma-engines query engine (so the proxy never downloads an engine); got '${
                    toString (litellm.environment.PRISMA_QUERY_ENGINE_BINARY or "<unset>")
                  }'.";
                assert pkgs.lib.assertMsg
                  (builtins.match ".*prisma[[:space:]]+db[[:space:]]+push.*" litellmExecText == null)
                  "fabro-vm: systemd.services.litellm must not run prisma db push (litellm-db-init owns schema initialization, Requirement 6.12); got '${litellmExecText}'.";
                # The proxy unit: the fixed `litellm` account (peer
                # authentication maps it to litellm_app) and hard dependencies
                # on the schema-initialization and grant units.
                assert pkgs.lib.assertMsg
                  (
                    (litellmUnit.serviceConfig.User or "") == "litellm"
                    && (litellmUnit.serviceConfig.Group or "") == "litellm"
                  )
                  "fabro-vm: systemd.services.litellm must run as the fixed litellm user and group (peer authentication maps that account to litellm_app); got '${
                    litellmUnit.serviceConfig.User or "<unset>"
                  }':'${litellmUnit.serviceConfig.Group or "<unset>"}'.";
                assert pkgs.lib.assertMsg (!(litellmUnit.serviceConfig.DynamicUser or false))
                  "fabro-vm: systemd.services.litellm.serviceConfig.DynamicUser must be false (a dynamic account cannot peer-authenticate as litellm_app, Requirement 8.9); got 'true'.";
                assert pkgs.lib.assertMsg ((litellmUnit.serviceConfig.PrivateUsers or false) == false)
                  "fabro-vm: systemd.services.litellm.serviceConfig.PrivateUsers must stay false (a user namespace rewrites the socket peer credentials, so the connection could not assume litellm_app); got 'true'.";
                assert pkgs.lib.assertMsg
                  (
                    builtins.elem "litellm-db-init.service" (litellmUnit.requires or [ ])
                    && builtins.elem "postgres-grants.service" (litellmUnit.requires or [ ])
                  )
                  "fabro-vm: systemd.services.litellm.requires must contain litellm-db-init.service and postgres-grants.service (Requirement 8.8: the proxy requires the schema-initialization step); got [ ${
                    pkgs.lib.concatStringsSep ", " (litellmUnit.requires or [ ])
                  } ].";
                assert pkgs.lib.assertMsg
                  (
                    builtins.elem "litellm-db-init.service" (litellmUnit.after or [ ])
                    && builtins.elem "postgres-grants.service" (litellmUnit.after or [ ])
                  )
                  "fabro-vm: systemd.services.litellm.after must contain litellm-db-init.service and postgres-grants.service (Requirement 7.10: the proxy starts only after the schema step); got [ ${
                    pkgs.lib.concatStringsSep ", " (litellmUnit.after or [ ])
                  } ].";
                # The provisioning chain the design's boot flow declares:
                # postgresql -> postgresql-setup -> postgres-bootstrap ->
                # litellm-db-init -> postgres-grants -> litellm. The two
                # provisioning oneshots run the cluster superuser account and
                # the schema-initialization oneshot its own migration account.
                assert pkgs.lib.assertMsg (litellmMissingUnits == [ ])
                  "fabro-vm: the provisioning chain must define postgresql-setup, postgres-bootstrap, litellm-db-init, and postgres-grants units; '${builtins.head litellmMissingUnits}' is missing.";
                assert pkgs.lib.assertMsg
                  (
                    ((litellmDbInitUnit.serviceConfig or { }).Type or "") == "oneshot"
                    && ((litellmDbInitUnit.serviceConfig or { }).RemainAfterExit or false)
                    && ((litellmDbInitUnit.serviceConfig or { }).User or "") == "litellm-migrator"
                    && ((litellmDbInitUnit.serviceConfig or { }).Group or "") == "litellm-migrator"
                  )
                  "fabro-vm: systemd.services.litellm-db-init must be a RemainAfterExit oneshot running as the litellm-migrator account (the schema-initialization role's system user); got Type='${
                    (litellmDbInitUnit.serviceConfig or { }).Type or "<unset>"
                  }' User='${(litellmDbInitUnit.serviceConfig or { }).User or "<unset>"}' Group='${
                    (litellmDbInitUnit.serviceConfig or { }).Group or "<unset>"
                  }' RemainAfterExit='${
                    toString ((litellmDbInitUnit.serviceConfig or { }).RemainAfterExit or false)
                  }'.";
                assert pkgs.lib.assertMsg
                  (
                    builtins.elem "postgres-bootstrap.service" (litellmDbInitUnit.requires or [ ])
                    && builtins.elem "postgres-bootstrap.service" (litellmDbInitUnit.after or [ ])
                    && builtins.elem "postgres-grants.service" (litellmDbInitUnit.before or [ ])
                    && builtins.elem "multi-user.target" (litellmDbInitUnit.wantedBy or [ ])
                  )
                  "fabro-vm: systemd.services.litellm-db-init must require and start after postgres-bootstrap.service, run before postgres-grants.service, and be wanted by multi-user.target (the chain is postgresql -> postgresql-setup -> postgres-bootstrap -> litellm-db-init -> postgres-grants -> litellm); got requires=[ ${
                    pkgs.lib.concatStringsSep ", " (litellmDbInitUnit.requires or [ ])
                  } ] before=[ ${pkgs.lib.concatStringsSep ", " (litellmDbInitUnit.before or [ ])} ].";
                assert pkgs.lib.assertMsg
                  (
                    ((litellmBootstrapUnit.serviceConfig or { }).Type or "") == "oneshot"
                    && ((litellmBootstrapUnit.serviceConfig or { }).RemainAfterExit or false)
                    && ((litellmBootstrapUnit.serviceConfig or { }).User or "") == "postgres"
                    && builtins.elem "postgresql.service" (litellmBootstrapUnit.requires or [ ])
                    && builtins.elem "postgresql-setup.service" (litellmBootstrapUnit.requires or [ ])
                    && builtins.elem "postgresql.service" (litellmBootstrapUnit.after or [ ])
                    && builtins.elem "postgresql-setup.service" (litellmBootstrapUnit.after or [ ])
                    && builtins.elem "litellm-db-init.service" (litellmBootstrapUnit.before or [ ])
                  )
                  "fabro-vm: systemd.services.postgres-bootstrap must be a RemainAfterExit oneshot running as postgres after postgresql.service and postgresql-setup.service and before litellm-db-init.service; got User='${
                    (litellmBootstrapUnit.serviceConfig or { }).User or "<unset>"
                  }' requires=[ ${pkgs.lib.concatStringsSep ", " (litellmBootstrapUnit.requires or [ ])} ] after=[ ${
                    pkgs.lib.concatStringsSep ", " (litellmBootstrapUnit.after or [ ])
                  } ] before=[ ${pkgs.lib.concatStringsSep ", " (litellmBootstrapUnit.before or [ ])} ].";
                assert pkgs.lib.assertMsg
                  (
                    ((litellmGrantsUnit.serviceConfig or { }).Type or "") == "oneshot"
                    && ((litellmGrantsUnit.serviceConfig or { }).RemainAfterExit or false)
                    && ((litellmGrantsUnit.serviceConfig or { }).User or "") == "postgres"
                    && builtins.elem "postgres-bootstrap.service" (litellmGrantsUnit.requires or [ ])
                    && builtins.elem "postgres-bootstrap.service" (litellmGrantsUnit.after or [ ])
                    && builtins.elem "litellm-db-init.service" (litellmGrantsUnit.requires or [ ])
                    && builtins.elem "litellm-db-init.service" (litellmGrantsUnit.after or [ ])
                  )
                  "fabro-vm: systemd.services.postgres-grants must be a RemainAfterExit oneshot running as postgres after postgres-bootstrap.service and every fabro.postgres.schemaInitUnits entry (litellm-db-init.service); got User='${
                    (litellmGrantsUnit.serviceConfig or { }).User or "<unset>"
                  }' requires=[ ${pkgs.lib.concatStringsSep ", " (litellmGrantsUnit.requires or [ ])} ] after=[ ${
                    pkgs.lib.concatStringsSep ", " (litellmGrantsUnit.after or [ ])
                  } ].";
                # The fixed account must inherit the existing ChatGPT
                # credential: the state directory keeps its path and the
                # tmpfiles rules re-own the `chatgpt` subdirectory (Requirement
                # 6.11).
                assert pkgs.lib.assertMsg
                  (
                    litellm.stateDir == "/var/lib/litellm"
                    && (litellm.environment.CHATGPT_TOKEN_DIR or "") == "/var/lib/litellm/chatgpt"
                  )
                  "fabro-vm: services.litellm.stateDir must stay /var/lib/litellm with CHATGPT_TOKEN_DIR=/var/lib/litellm/chatgpt so the fixed account reuses the existing ChatGPT credential (Requirement 6.11); got '${litellm.stateDir}' and '${
                    toString (litellm.environment.CHATGPT_TOKEN_DIR or "<unset>")
                  }'.";
                assert pkgs.lib.assertMsg
                  (
                    litellmChatgptRules == [
                      "d /var/lib/litellm/chatgpt 0700 litellm litellm - -"
                      "Z /var/lib/litellm/chatgpt 0700 litellm litellm - -"
                    ]
                  )
                  "fabro-vm: systemd.tmpfiles.rules must create and recursively re-own /var/lib/litellm/chatgpt 0700 to the fixed litellm user (the credential directory predates the dynamic-account removal); got [ ${pkgs.lib.concatStringsSep " | " litellmChatgptRules} ].";
                # The proxy's placement and failover policy is part of the
                # unchanged proxy contract (Requirement 6.9); `max_fallbacks`
                # stays bounded by the catalog's largest logical-model group.
                assert pkgs.lib.assertMsg
                  (
                    (litellmRouter.routing_strategy or "") == "simple-shuffle"
                    && (litellmRouter.optional_pre_call_checks or [ ]) == [ "session_affinity" ]
                    && (litellmRouter.deployment_affinity_ttl_seconds or null) == 21600
                    && (litellmRouter.num_retries or null) == 0
                    && (litellmRouter.enable_weighted_failover or false)
                    && (litellmRouter.allowed_fails or null) == 0
                    && (litellmRouter.cooldown_time or null) == 60
                    && (litellmRouter.max_fallbacks or null) == (litellmCatalog.maxGroupSize - 1)
                    && !(litellmRouter ? fallbacks)
                    && !(litellmRouter ? context_window_fallbacks)
                    && !(litellmRouter ? model_group_alias)
                  )
                  "fabro-vm: services.litellm.settings.router_settings must keep the pinned placement and failover policy (routing_strategy=simple-shuffle, session_affinity at 21600s, num_retries=0, weighted failover, allowed_fails=0, cooldown 60s, max_fallbacks=${
                    toString (litellmCatalog.maxGroupSize - 1)
                  }, and no cross-model fallback or alias); got ${builtins.toJSON litellmRouter}.";
                assert pkgs.lib.assertMsg (builtins.hasAttr "opencode-api-key" vm.sops.secrets)
                  "fabro-vm: sops.secrets must declare the opencode provider key.";
                assert pkgs.lib.assertMsg (
                  pkgs.lib.hasInfix "OPENCODE_API_KEY=" vm.sops.templates."litellm-env".content
                  && pkgs.lib.hasInfix vm.sops.placeholder."opencode-api-key" vm.sops.templates."litellm-env".content
                ) "fabro-vm: the litellm env template must export OPENCODE_API_KEY from the sops store.";
                assert pkgs.lib.assertMsg
                  (
                    let
                      inherit
                        (import ./configurations/fabro-vm/litellm-catalog.nix {
                          inherit (pkgs) lib;
                        })
                        catalog
                        ;
                      models = vm.services.litellm.settings.model_list;
                      forwarding =
                        vm.services.litellm.settings.litellm_settings.model_group_settings.forward_client_headers_to_llm_api;
                      ids = map (m: m.model_info.id) models;
                      badName = pkgs.lib.findFirst (m: builtins.match "[^/]+" m.model_name == null) null models;
                      badShape = pkgs.lib.findFirst (
                        m: builtins.match "[^/@]+@[^/@]+" m.model_info.id == null
                      ) null models;
                      duplicateId =
                        (pkgs.lib.foldl'
                          (
                            state: id:
                            if state.found != null then
                              state
                            else if builtins.elem id state.seen then
                              state // { found = id; }
                            else
                              state // { seen = state.seen ++ [ id ]; }
                          )
                          {
                            seen = [ ];
                            found = null;
                          }
                          ids
                        ).found;
                      badWeight = pkgs.lib.findFirst (m: !(builtins.isInt (m.litellm_params.weight or null))) null models;
                      expectedById = builtins.listToAttrs (
                        map (m: {
                          name = m.model_info.id;
                          value = m;
                        }) catalog.modelList
                      );
                      actualById = builtins.listToAttrs (
                        map (m: {
                          name = m.model_info.id;
                          value = m;
                        }) models
                      );
                      missing = builtins.filter (id: !(builtins.hasAttr id actualById)) (builtins.attrNames expectedById);
                      extra = builtins.filter (id: !(builtins.hasAttr id expectedById)) (builtins.attrNames actualById);
                      mismatch = pkgs.lib.findFirst (id: actualById.${id} != expectedById.${id}) null (
                        builtins.attrNames expectedById
                      );
                    in
                    if badName != null then
                      throw "fabro-vm: litellm model_list contains a provider-scoped model_name '${badName.model_name}'"
                    else if badShape != null then
                      throw "fabro-vm: litellm deployment id '${badShape.model_info.id}' must have the form <logical>@<provider>"
                    else if duplicateId != null then
                      throw "fabro-vm: litellm deployment id '${duplicateId}' is not unique"
                    else if badWeight != null then
                      throw "fabro-vm: litellm model '${badWeight.model_name}' must carry an integer weight"
                    else if missing != [ ] then
                      throw "fabro-vm: litellm model_list is missing '${builtins.head missing}'"
                    else if extra != [ ] then
                      throw "fabro-vm: litellm model_list serves unknown deployment '${builtins.head extra}'"
                    else if mismatch != null then
                      throw "fabro-vm: litellm deployment '${mismatch}' disagrees with the catalog"
                    else if forwarding != catalog.forwardClientHeaders then
                      throw "fabro-vm: litellm forwarding list must equal the catalog projection; got ${builtins.toJSON forwarding}"
                    else
                      true
                  )
                  "fabro-vm: litellm model_list must serve every catalog deployment under a provider-free model_name with a unique <logical>@<provider> id and an integer weight, and must forward client headers exactly for the catalog's OpenCode-served groups; iceman-contributor-free must stay absent.";
                assert pkgs.lib.assertMsg
                  (
                    pkgs.lib.hasInfix "GITHUB_TOKEN=" vm.sops.templates."fabro-env".content
                    && pkgs.lib.hasInfix vm.sops.placeholder."github-token" vm.sops.templates."fabro-env".content
                  )
                  "fabro-vm: the fabro env template must export GITHUB_TOKEN from the sops store (the token-strategy GitHub integration).";
                assert pkgs.lib.assertMsg (
                  vm.sops.templates."fabro-env".restartUnits == [ "fabro.service" ]
                  && vm.sops.templates."litellm-env".restartUnits == [ "litellm.service" ]
                ) "fabro-vm: sops templates must restart their consumers when the rendered values change.";
                # iii engine (spec `iii-engine-on-the-fabro-host`, tasks 4.4,
                # 6.2, 6.3; design C3 "Unit field contract" and C5 "Guest
                # assertions"; requirements 4.1–4.19, 7.6–7.8, 7.16–7.18).
                # Each assertion reads the evaluated guest configuration only:
                # no `builtins.readFile` of the rendered config and no image
                # build. Every message starts with `fabro-vm:` and names the
                # missing unit or field so a regression fails evaluation with
                # the element.
                assert pkgs.lib.assertMsg
                  (builtins.any (p: (p.pname or p.name or "") == "iii") vm.environment.systemPackages)
                  "fabro-vm: environment.systemPackages must contain the iii engine package (pname \"iii\", requirement 4.1).";
                assert pkgs.lib.assertMsg (
                  vm.systemd.services ? iii
                ) "fabro-vm: systemd.services.iii must be defined (the supervised engine unit, requirement 4.2).";
                assert pkgs.lib.assertMsg (builtins.elem "multi-user.target" vm.systemd.services.iii.wantedBy)
                  "fabro-vm: iii.service must be wantedBy multi-user.target (enabled across reboots, requirement 4.5).";
                assert pkgs.lib.assertMsg
                  (
                    (vm.systemd.services.iii.serviceConfig.DynamicUser or false)
                    && !(vm.systemd.services.iii.serviceConfig ? User)
                    && !(vm.systemd.services.iii.serviceConfig ? Group)
                  )
                  "fabro-vm: iii.service must run as a DynamicUser with no static User or Group (requirements 4.7–4.8).";
                assert pkgs.lib.assertMsg
                  (
                    builtins.elem "iii" (vm.systemd.services.iii.serviceConfig.StateDirectory or [ ])
                    && (vm.systemd.services.iii.serviceConfig.WorkingDirectory or "") == "/var/lib/iii"
                    && builtins.elem "HOME=/var/lib/iii" (vm.systemd.services.iii.serviceConfig.Environment or [ ])
                    && builtins.elem "III_TELEMETRY_ENABLED=false" (
                      vm.systemd.services.iii.serviceConfig.Environment or [ ]
                    )
                  )
                  "fabro-vm: iii.service must keep state in /var/lib/iii (StateDirectory \"iii\", WorkingDirectory /var/lib/iii, Environment HOME=/var/lib/iii and III_TELEMETRY_ENABLED=false); requirements 4.10–4.11.";
                assert pkgs.lib.assertMsg
                  (
                    (vm.systemd.services.iii.serviceConfig.Restart or "") == "always"
                    && (vm.systemd.services.iii.serviceConfig.RestartSec or null) == 2
                  )
                  "fabro-vm: iii.service must restart on unexpected exit (Restart \"always\" and RestartSec 2, requirement 4.6).";
                assert pkgs.lib.assertMsg
                  (
                    (vm.systemd.services.iii.unitConfig.StartLimitIntervalSec or null) == 120
                    && (vm.systemd.services.iii.unitConfig.StartLimitBurst or null) == 5
                  )
                  "fabro-vm: iii.service must bound its start limit (StartLimitIntervalSec 120, StartLimitBurst 5) so a permanently broken start reaches failed instead of restarting forever at the RestartSec=2 boundary (requirement 4.14).";
                assert pkgs.lib.assertMsg
                  (
                    (vm.systemd.services.iii.serviceConfig.NoNewPrivileges or false)
                    && (vm.systemd.services.iii.serviceConfig.PrivateTmp or false)
                    && (vm.systemd.services.iii.serviceConfig.ProtectSystem or "") == "strict"
                    && (vm.systemd.services.iii.serviceConfig.ProtectHome or false)
                    &&
                      (vm.systemd.services.iii.serviceConfig.RestrictAddressFamilies or [ ]) == [
                        "AF_UNIX"
                        "AF_INET"
                        "AF_INET6"
                      ]
                    && (vm.systemd.services.iii.serviceConfig.ReadWritePaths or [ ]) == [ "/var/lib/iii" ]
                  )
                  "fabro-vm: iii.service must carry the C3 hardening (NoNewPrivileges, PrivateTmp, ProtectSystem=strict, ProtectHome, RestrictAddressFamilies AF_UNIX/AF_INET/AF_INET6, ReadWritePaths=/var/lib/iii).";
                # Notify/watchdog supervisor contract (requirements 4.15–4.19,
                # 7.16–7.18). Each field is a separate assertion so a dropped
                # field fails with its own name; the timeouts are derived from
                # the module options (start/stop are twice the readiness/stop
                # options so the supervisor's own timeouts win).
                assert pkgs.lib.assertMsg (
                  (vm.systemd.services.iii.serviceConfig.Type or "") == "notify"
                ) "fabro-vm: iii.service Type must be \"notify\" (readiness is explicit; requirement 4.16).";
                assert pkgs.lib.assertMsg ((vm.systemd.services.iii.serviceConfig.NotifyAccess or "") == "main")
                  "fabro-vm: iii.service NotifyAccess must be \"main\" so only the supervisor notifies (requirements 4.15–4.16).";
                assert pkgs.lib.assertMsg
                  ((vm.systemd.services.iii.serviceConfig.WatchdogSec or null) == toString vm.fabro.iii.watchdogSec)
                  "fabro-vm: iii.service WatchdogSec must equal fabro.iii.watchdogSec (${toString vm.fabro.iii.watchdogSec}s; requirements 4.16, 4.18).";
                assert pkgs.lib.assertMsg
                  (
                    (vm.systemd.services.iii.serviceConfig.TimeoutStartSec or null)
                    == toString (vm.fabro.iii.readinessTimeoutSec * 2)
                  )
                  "fabro-vm: iii.service TimeoutStartSec must be twice fabro.iii.readinessTimeoutSec (${
                    toString (vm.fabro.iii.readinessTimeoutSec * 2)
                  }s) so the supervisor's readiness timeout is the one that fails the start (requirement 4.14).";
                assert pkgs.lib.assertMsg
                  (
                    (vm.systemd.services.iii.serviceConfig.TimeoutStopSec or null)
                    == toString (vm.fabro.iii.stopTimeoutSec * 2)
                  )
                  "fabro-vm: iii.service TimeoutStopSec must be twice fabro.iii.stopTimeoutSec (${
                    toString (vm.fabro.iii.stopTimeoutSec * 2)
                  }s) so the supervisor's SIGTERM→SIGKILL escalation completes (requirement 4.19).";
                assert pkgs.lib.assertMsg (!(vm.systemd.services.iii.serviceConfig ? NotifySocket))
                  "fabro-vm: iii.service must not configure a NotifySocket; sd-notify uses systemd's default filesystem notify socket (requirement 7.18).";
                assert pkgs.lib.assertMsg ((vm.fabro.iii.supervisorPackage.pname or "") == "iii-supervisor")
                  "fabro-vm: fabro.iii.supervisorPackage must be the local iii-supervisor package (pname \"iii-supervisor\"; requirements 4.15, 7.16).";
                assert pkgs.lib.assertMsg
                  (
                    (vm.systemd.services.iii.serviceConfig.ProtectProc or "default") != "invisible"
                    && (vm.systemd.services.iii.serviceConfig.ProcSubset or "all") != "pid"
                  )
                  "fabro-vm: iii.service must keep ProtectProc and ProcSubset at their defaults so the readiness gate can read /proc/<child>/fd and /proc/net/tcp{,6} (design C3 implementation notes).";
                assert pkgs.lib.assertMsg
                  (
                    let
                      configFile = builtins.unsafeDiscardStringContext (toString vm.fabro.iii.configFile);
                      expectedExecStart = pkgs.lib.escapeShellArgs [
                        (pkgs.lib.getExe vm.fabro.iii.supervisorPackage)
                        "--listen"
                        "${vm.fabro.iii.host}:${toString vm.fabro.iii.port}"
                        "--ready-timeout"
                        (toString vm.fabro.iii.readinessTimeoutSec)
                        "--stop-timeout"
                        (toString vm.fabro.iii.stopTimeoutSec)
                        "--"
                        (pkgs.lib.getExe vm.fabro.iii.package)
                        "--config"
                        configFile
                        "--no-update-check"
                      ];
                    in
                    vm.systemd.services.iii.serviceConfig.ExecStart == expectedExecStart
                  )
                  "fabro-vm: iii.service ExecStart must run the supervisor with `--listen <host>:<port>`, the readiness and stop timeouts, then the `iii` engine with `--config <fabro.iii.configFile>` and `--no-update-check` (requirements 4.4, 4.9, 4.12, 4.15, 4.17).";
                assert pkgs.lib.assertMsg
                  (pkgs.lib.hasPrefix "/nix/store/" (
                    builtins.unsafeDiscardStringContext (toString vm.fabro.iii.configFile)
                  ))
                  "fabro-vm: fabro.iii.configFile must be a /nix/store path (the unit reads its engine configuration from a read-only store path, requirements 4.9 and 7.8).";
                assert pkgs.lib.assertMsg (!(vm.systemd.services.iii.serviceConfig ? EnvironmentFile))
                  "fabro-vm: iii.service must not declare an EnvironmentFile (the unit carries no secret material).";
                # Rendered engine configuration (spec
                # `iii-engine-on-the-fabro-host`, task 4.5; design C3
                # "Rendered configuration" and C5 "Guest assertions";
                # requirements 5.1, 5.3–5.7, 7.9–7.11). Reads the evaluated
                # `fabro.iii.config` value only — never the rendered YAML — so
                # the check stays pure and needs no Linux builder.
                assert pkgs.lib.assertMsg (builtins.length iiiConfigWorkers == 1)
                  "fabro-vm: fabro.iii.config.workers must declare exactly one engine-lifecycle entry (iii-worker-manager, no project worker), got ${toString (builtins.length iiiConfigWorkers)} entries (requirements 5.1, 5.7, 7.9).";
                assert pkgs.lib.assertMsg ((iiiConfigWorker.name or "") == "iii-worker-manager")
                  "fabro-vm: fabro.iii.config.workers[0].name must be \"iii-worker-manager\", got \"${
                    toString (iiiConfigWorker.name or null)
                  }\" (requirements 5.1, 5.7).";
                assert pkgs.lib.assertMsg ((iiiConfigWorker.config.host or "") == "127.0.0.1")
                  "fabro-vm: fabro.iii.config.workers[0].config.host must be the loopback address \"127.0.0.1\", got \"${
                    toString (iiiConfigWorker.config.host or null)
                  }\" (requirements 5.3–5.5, 7.10).";
                assert pkgs.lib.assertMsg ((iiiConfigWorker.config.port or null) == 49134)
                  "fabro-vm: fabro.iii.config.workers[0].config.port must be 49134, got ${
                    toString (iiiConfigWorker.config.port or null)
                  } (requirements 5.3–5.4, 7.10).";
                assert pkgs.lib.assertMsg (builtins.attrNames vm.fabro.iii.config == [ "workers" ])
                  "fabro-vm: fabro.iii.config must declare only the `workers` key (no iii-stream, http-functions, sandbox, or module entry), got [ ${pkgs.lib.concatStringsSep " " (builtins.attrNames vm.fabro.iii.config)} ] (requirements 5.1, 5.6–5.7).";
                assert pkgs.lib.assertMsg (iiiConfigNameCount == 1)
                  "fabro-vm: the serialized fabro.iii.config must name iii-worker-manager exactly once (no added project worker), got ${toString iiiConfigNameCount} occurrences (requirements 5.1, 7.9).";
                assert pkgs.lib.assertMsg (
                  !(pkgs.lib.hasInfix "0.0.0.0" iiiConfigSerialized)
                ) "fabro-vm: the serialized fabro.iii.config must not bind 0.0.0.0 (requirement 5.5).";
                assert pkgs.lib.assertMsg (!(pkgs.lib.hasInfix ".ts.net" iiiConfigSerialized))
                  "fabro-vm: the serialized fabro.iii.config must not bind a tailnet (.ts.net) address (requirements 5.4–5.5, 7.11).";
                assert pkgs.lib.assertMsg (!(pkgs.lib.hasInfix "3112" iiiConfigSerialized))
                  "fabro-vm: the serialized fabro.iii.config must not reference a non-engine port (3112) (requirements 5.4, 7.10).";
                assert pkgs.lib.assertMsg vm.services.tailscale.enable
                  "fabro-vm: services.tailscale must be enabled (tailnet node + service host).";
                assert pkgs.lib.assertMsg (
                  builtins.hasAttr "tailscale-oauth-secret" vm.sops.secrets
                  && vm.services.tailscale.authKeyFile == vm.sops.secrets."tailscale-oauth-secret".path
                ) "fabro-vm: the tailscale auth key must come from the sops store (tailscale-oauth-secret).";
                assert pkgs.lib.assertMsg ((vm.services.tailscale.authKeyParameters.ephemeral or false) == true)
                  "fabro-vm: tailscale must register the guest as an ephemeral node (a disconnected guest must not leave a stale tailnet record).";
                assert pkgs.lib.assertMsg (
                  vm.services.tailscale.extraUpFlags == [ "--advertise-tags=tag:fabro" ]
                ) "fabro-vm: tailscale must register the guest as tag:fabro (the OAuth client's granted tag).";
                assert pkgs.lib.assertMsg (
                  builtins.elem "tailscaled-autoconnect.service" vm.systemd.services.tailscale-serve.after
                  && builtins.elem "tailscaled-autoconnect.service" vm.systemd.services.tailscale-serve.requires
                ) "fabro-vm: tailscale-serve must run after tailscaled registration completes.";
                assert pkgs.lib.assertMsg
                  (
                    (vm.systemd.services.tailscale-serve.serviceConfig.Type or "") == "oneshot"
                    && builtins.elem "multi-user.target" vm.systemd.services.tailscale-serve.wantedBy
                  )
                  "fabro-vm: tailscale-serve must stay a boot-enabled oneshot so the five handlers re-apply and converge on every boot (requirement 6.3).";
                assert pkgs.lib.assertMsg (builtins.length serveExecStart == 5)
                  "fabro-vm: tailscale-serve ExecStart must carry five serve entries (svc:fabro, svc:litellm, svc:opencode, svc:iii, then svc:iii-console), got ${toString (builtins.length serveExecStart)} (requirements 6.1, 6.4, 7.13).";
                assert pkgs.lib.assertMsg
                  (pkgs.lib.hasInfix "--service=svc:fabro --https=443 http://127.0.0.1:32276" serveText)
                  "fabro-vm: tailscale-serve must keep the svc:fabro handler verbatim (--service=svc:fabro --https=443 http://127.0.0.1:32276; requirement 6.4).";
                assert pkgs.lib.assertMsg
                  (pkgs.lib.hasInfix "--service=svc:litellm --https=443 http://127.0.0.1:4000" serveText)
                  "fabro-vm: tailscale-serve must keep the svc:litellm handler verbatim (--service=svc:litellm --https=443 http://127.0.0.1:4000; requirement 6.4).";
                assert pkgs.lib.assertMsg
                  (pkgs.lib.hasInfix "--service=svc:opencode --https=443 http://127.0.0.1:4096" serveText)
                  "fabro-vm: tailscale-serve must keep the svc:opencode handler verbatim (--service=svc:opencode --https=443 http://127.0.0.1:4096; requirement 6.4).";
                assert pkgs.lib.assertMsg
                  (pkgs.lib.hasInfix "--service=svc:iii --https=443 http://127.0.0.1:49134" serveText)
                  "fabro-vm: tailscale-serve must advertise the svc:iii handler at --https=443 http://127.0.0.1:49134 (requirements 6.1, 6.2, 6.8, 7.12).";
                assert pkgs.lib.assertMsg
                  (pkgs.lib.hasInfix "--service=svc:iii-console --https=443 http://127.0.0.1:3113" serveText)
                  "fabro-vm: tailscale-serve must advertise the svc:iii-console handler at --https=443 http://127.0.0.1:3113.";
                assert pkgs.lib.assertMsg
                  (pkgs.lib.hasInfix "--service=svc:iii-console" (pkgs.lib.last serveExecStart))
                  "fabro-vm: the svc:iii-console serve entry must be the last tailscale-serve ExecStart entry, after svc:fabro, svc:litellm, svc:opencode, and svc:iii.";
                assert pkgs.lib.assertMsg (serveEnginePortCount == 1)
                  "fabro-vm: tailscale-serve ExecStart must reference port 49134 exactly once (the svc:iii handler), got ${toString serveEnginePortCount} (requirements 6.1, 6.8, 7.12).";
                assert pkgs.lib.assertMsg (serveConsolePortCount == 1)
                  "fabro-vm: tailscale-serve ExecStart must reference port 3113 exactly once (the svc:iii-console handler), got ${toString serveConsolePortCount}.";
                assert pkgs.lib.assertMsg
                  (vm.systemd.services ? tailscale-reconcile && vm.systemd.timers ? tailscale-reconcile)
                  "fabro-vm: tailscale-reconcile must define both the oneshot service and its timer (the ephemeral node can be reaped while the guest stays up).";
                assert pkgs.lib.assertMsg
                  (
                    (reconcileUnit.serviceConfig.Type or "") == "oneshot"
                    && builtins.elem "tailscaled.service" (reconcileUnit.after or [ ])
                    && builtins.elem "tailscaled.service" (reconcileUnit.wants or [ ])
                  )
                  "fabro-vm: tailscale-reconcile.service must be a oneshot that starts after and wants tailscaled.service.";
                assert pkgs.lib.assertMsg (pkgs.lib.hasInfix "fabro-tailscale-reconcile" reconcileExec)
                  "fabro-vm: tailscale-reconcile.service must run the fabro-tailscale-reconcile script.";
                assert pkgs.lib.assertMsg (
                  pkgs.lib.hasInfix "--auth-key-file ${vm.sops.secrets."tailscale-oauth-secret".path}" reconcileExec
                  && pkgs.lib.hasInfix "--tag tag:fabro" reconcileExec
                ) "fabro-vm: tailscale-reconcile.service must re-register with the sops OAuth key and tag:fabro.";
                assert pkgs.lib.assertMsg (
                  (reconcileTimerConfig.Unit or "") == "tailscale-reconcile.service"
                  && (reconcileTimerConfig.OnBootSec or "") == "2min"
                  && (reconcileTimerConfig.OnUnitInactiveSec or "") == "2min"
                  && (reconcileTimerConfig.AccuracySec or "") == "30s"
                  && builtins.elem "timers.target" (reconcileTimer.wantedBy or [ ])
                ) "fabro-vm: tailscale-reconcile.timer must run at boot and every two minutes from timers.target.";
                # The console project unit (configurations/fabro-vm/
                # iii-console.nix): one Compose project named `console` with the
                # pinned ade worker, connected to the existing loopback engine
                # and bound to loopback with state under /var/lib/iii-console.
                assert pkgs.lib.assertMsg (
                  vm.systemd.services ? iii-console
                ) "fabro-vm: systemd.services.iii-console must be defined (the ADE console project).";
                assert pkgs.lib.assertMsg
                  (
                    builtins.elem "iii.service" (vm.systemd.services.iii-console.requires or [ ])
                    && builtins.elem "iii.service" (vm.systemd.services.iii-console.after or [ ])
                    && builtins.elem "iii.service" (vm.systemd.services.iii-console.partOf or [ ])
                  )
                  "fabro-vm: iii-console.service must require, start after, and restart with iii.service (the engine it connects to).";
                assert pkgs.lib.assertMsg (vm.systemd.services.iii-console.serviceConfig.DynamicUser or false
                ) "fabro-vm: the iii-console service must run as a DynamicUser.";
                assert pkgs.lib.assertMsg (
                  vm.systemd.services.iii-console.serviceConfig.StateDirectory or [ ] == [ "iii-console" ]
                ) "fabro-vm: the iii-console service must own /var/lib/iii-console via StateDirectory.";
                assert pkgs.lib.assertMsg (consoleExecStart == expectedConsoleExecStart)
                  "fabro-vm: iii-console ExecStart must run `iii compose --engine <loopback> --namespace console --up -f /var/lib/iii-console/console/worker-compose.yaml` against the existing engine, got '${consoleExecStart}'.";
                assert pkgs.lib.assertMsg
                  (pkgs.lib.hasInfix
                    (builtins.unsafeDiscardStringContext "${vm.fabro.iiiConsole.projectDirectory}/console")
                    (builtins.unsafeDiscardStringContext (vm.systemd.services.iii-console.preStart or ""))
                  )
                  "fabro-vm: iii-console must copy the generated project out of the read-only store before Compose writes its lock file.";
                assert pkgs.lib.assertMsg ((vm.fabro.iiiConsole.host or "") == "127.0.0.1")
                  "fabro-vm: fabro.iiiConsole.host must be the loopback address 127.0.0.1, got '${
                    toString (vm.fabro.iiiConsole.host or null)
                  }'.";
                assert pkgs.lib.assertMsg ((vm.fabro.iiiConsole.port or null) == 3113)
                  "fabro-vm: fabro.iiiConsole.port must be 3113, got '${
                    toString (vm.fabro.iiiConsole.port or null)
                  }'.";
                assert pkgs.lib.assertMsg ((consoleCompose.namespace or "") == "console")
                  "fabro-vm: the iii console Compose project must be named/namespace `console`, got '${
                    toString (consoleCompose.namespace or null)
                  }'.";
                assert pkgs.lib.assertMsg (
                  (consoleContainer.worker or "") == "path://."
                  && (consoleContainer.required or false)
                  && (consoleContainer.restart or "") == "always"
                ) "fabro-vm: the console project must declare the ade path worker as required with restart=always.";
                assert pkgs.lib.assertMsg
                  (
                    pkgs.lib.hasInfix "--http-host 127.0.0.1" consoleRun
                    && pkgs.lib.hasInfix "--http-port 3113" consoleRun
                    && pkgs.lib.hasInfix "--url ${vm.fabro.iiiConsole.engineUrl}" consoleRun
                  )
                  "fabro-vm: the ade worker must bind loopback 127.0.0.1:3113 and connect to ${vm.fabro.iiiConsole.engineUrl}, got '${consoleRun}'.";
                assert pkgs.lib.assertMsg
                  (
                    toString vm.fabro.iiiConsole.package
                    == toString self.nixosConfigurations.fabro-vm.pkgs.iii-workers.ade
                  )
                  "fabro-vm: fabro.iiiConsole.package must be the pinned pkgs.iii-workers.ade package, got '${toString vm.fabro.iiiConsole.package}'.";
                assert pkgs.lib.assertMsg (pkgs.lib.hasInfix "III_COMPOSE_STATE_DIR=/var/lib/iii-console" (
                  pkgs.lib.concatStringsSep " " (vm.systemd.services.iii-console.serviceConfig.Environment or [ ])
                )) "fabro-vm: iii-console must keep Compose state under /var/lib/iii-console.";
                assert pkgs.lib.assertMsg (builtins.any
                  (package: pkgs.lib.hasPrefix "bash" (package.pname or package.name or ""))
                  (vm.systemd.services.iii-console.path or [ ])
                ) "fabro-vm: iii-console must put bash on PATH so Compose can run scripts.run through sh -c.";
                # The software-factory Compose project (configurations/fabro-vm/
                # iii-software-factory.nix): llm-router + provider-openai +
                # state + cron + github + the judge pair, connected to the
                # existing loopback engine and routed through the loopback
                # LiteLLM proxy.
                assert pkgs.lib.assertMsg (
                  vm.systemd.services ? iii-software-factory
                ) "fabro-vm: systemd.services.iii-software-factory must be defined (the llm-router project).";
                assert pkgs.lib.assertMsg
                  (
                    builtins.elem "iii.service" (vm.systemd.services.iii-software-factory.requires or [ ])
                    && builtins.elem "iii.service" (vm.systemd.services.iii-software-factory.after or [ ])
                    && builtins.elem "iii.service" (vm.systemd.services.iii-software-factory.partOf or [ ])
                  )
                  "fabro-vm: iii-software-factory.service must require, start after, and restart with iii.service (the engine it connects to).";
                assert pkgs.lib.assertMsg
                  (
                    builtins.elem "litellm.service" (vm.systemd.services.iii-software-factory.after or [ ])
                    && builtins.elem "litellm.service" (vm.systemd.services.iii-software-factory.wants or [ ])
                  )
                  "fabro-vm: iii-software-factory.service must start after and want litellm.service (the gateway it routes to).";
                assert pkgs.lib.assertMsg (vm.systemd.services.iii-software-factory.serviceConfig.DynamicUser
                  or false
                ) "fabro-vm: the iii-software-factory service must run as a DynamicUser.";
                assert pkgs.lib.assertMsg
                  (
                    (vm.systemd.services.iii-software-factory.serviceConfig.StateDirectory or [ ])
                    == [ "iii-software-factory" ]
                  )
                  "fabro-vm: the iii-software-factory service must own /var/lib/iii-software-factory via StateDirectory.";
                assert pkgs.lib.assertMsg
                  (
                    vm.systemd.services.iii-software-factory.serviceConfig.EnvironmentFile
                    == vm.sops.templates."iii-software-factory-env".path
                  )
                  "fabro-vm: iii-software-factory.service must consume the sops iii-software-factory-env template (OPENAI_API_KEY for provider-openai/judge-openai and GH_TOKEN for the github worker).";
                assert pkgs.lib.assertMsg (factoryExecStart == expectedFactoryExecStart)
                  "fabro-vm: iii-software-factory ExecStart must run `iii compose --engine <loopback> --namespace software-factory --up -f /var/lib/iii-software-factory/software-factory/worker-compose.yaml` against the existing engine, got '${factoryExecStart}'.";
                assert pkgs.lib.assertMsg
                  (pkgs.lib.hasInfix
                    (builtins.unsafeDiscardStringContext "${vm.fabro.iiiSoftwareFactory.projectDirectory}/software-factory")
                    (builtins.unsafeDiscardStringContext (vm.systemd.services.iii-software-factory.preStart or ""))
                  )
                  "fabro-vm: iii-software-factory must copy the generated project out of the read-only store before Compose writes its lock file.";
                assert pkgs.lib.assertMsg ((factoryCompose.namespace or "") == "software-factory")
                  "fabro-vm: the iii software-factory Compose project must be named/namespace `software-factory`, got '${
                    toString (factoryCompose.namespace or null)
                  }'.";
                assert pkgs.lib.assertMsg ((factoryRouter.worker or "") == "path://./llm-router")
                  "fabro-vm: the software-factory project must declare llm-router as the path worker path://./llm-router.";
                assert pkgs.lib.assertMsg ((factoryProvider.worker or "") == "path://./provider-openai")
                  "fabro-vm: the software-factory project must declare provider-openai as the path worker path://./provider-openai.";
                assert pkgs.lib.assertMsg (
                  (factoryState.worker or "") == "path://./state"
                ) "fabro-vm: the software-factory project must declare state as the path worker path://./state.";
                assert pkgs.lib.assertMsg (
                  (factoryCron.worker or "") == "path://./cron"
                ) "fabro-vm: the software-factory project must declare cron as the path worker path://./cron.";
                assert pkgs.lib.assertMsg (
                  (factoryGithub.worker or "") == "path://./github"
                ) "fabro-vm: the software-factory project must declare github as the path worker path://./github.";
                assert pkgs.lib.assertMsg (
                  (factoryJudge.worker or "") == "path://./judge"
                ) "fabro-vm: the software-factory project must declare judge as the path worker path://./judge.";
                assert pkgs.lib.assertMsg ((factoryJudgeOpenai.worker or "") == "path://./judge-openai")
                  "fabro-vm: the software-factory project must declare judge-openai as the path worker path://./judge-openai.";
                assert pkgs.lib.assertMsg (
                  (factoryRouter.required or false)
                  && (factoryProvider.required or false)
                  && (factoryState.required or false)
                  && (factoryCron.required or false)
                  && (factoryGithub.required or false)
                  && (factoryJudge.required or false)
                  && (factoryJudgeOpenai.required or false)
                  && (factoryRouter.restart or "") == "always"
                  && (factoryProvider.restart or "") == "always"
                  && (factoryState.restart or "") == "always"
                  && (factoryCron.restart or "") == "always"
                  && (factoryGithub.restart or "") == "always"
                  && (factoryJudge.restart or "") == "always"
                  && (factoryJudgeOpenai.restart or "") == "always"
                ) "fabro-vm: the software-factory workers must be required with restart=always.";
                assert pkgs.lib.assertMsg ((factoryRouter.config_name or "") == "llm-router")
                  "fabro-vm: the llm-router container must own the `llm-router` configuration entry (config_name), got '${
                    toString (factoryRouter.config_name or null)
                  }'.";
                assert pkgs.lib.assertMsg ((factoryJudge.config_name or "") == "judge")
                  "fabro-vm: the judge container must own the `judge` configuration entry (config_name), got '${
                    toString (factoryJudge.config_name or null)
                  }'.";
                assert pkgs.lib.assertMsg ((factoryJudgeOpenai.config_name or "") == "judge-openai")
                  "fabro-vm: the judge-openai container must own the `judge-openai` configuration entry (config_name), got '${
                    toString (factoryJudgeOpenai.config_name or null)
                  }'.";
                assert pkgs.lib.assertMsg ((factoryGithub.config_name or "") == "github")
                  "fabro-vm: the github container must own the `github` configuration entry (config_name), got '${
                    toString (factoryGithub.config_name or null)
                  }'.";
                assert pkgs.lib.assertMsg
                  (
                    (factoryGithubOverride.gh_executable or "") == pkgs.lib.getExe vm.fabro.iiiSoftwareFactory.ghPackage
                  )
                  "fabro-vm: the github container must pin gh_executable to lib.getExe ghPackage, got '${
                    toString (factoryGithubOverride.gh_executable or null)
                  }'.";
                assert pkgs.lib.assertMsg ((factoryRouterOverride.default_provider or "") == "openai")
                  "fabro-vm: the llm-router entry override must default to the `openai` provider (provider-openai behind LiteLLM).";
                assert pkgs.lib.assertMsg ((factoryJudgeOverride.provider or "") == "openai")
                  "fabro-vm: the judge entry override must default to the `openai` provider (judge-openai behind LiteLLM).";
                assert pkgs.lib.assertMsg ((factoryJudgeOpenaiOverride.model or "") == "gpt-6-luna-decisions")
                  "fabro-vm: the judge-openai entry override must select the gateway-only gpt-6-luna-decisions model, got '${
                    toString (factoryJudgeOpenaiOverride.model or null)
                  }'.";
                assert pkgs.lib.assertMsg
                  ((vm.fabro.iiiSoftwareFactory.litellmDecisionsApiUrl or "") == "http://127.0.0.1:4000/v1/decisions")
                  "fabro-vm: litellmDecisionsApiUrl must be LiteLLM's Decisions endpoint http://127.0.0.1:4000/v1/decisions, got '${
                    toString (vm.fabro.iiiSoftwareFactory.litellmDecisionsApiUrl or null)
                  }'.";
                assert pkgs.lib.assertMsg
                  ((factoryRouterOpenai.api_url or "") == "http://127.0.0.1:4000/v1/chat/completions")
                  "fabro-vm: the llm-router openai provider slice must point at LiteLLM's Chat Completions endpoint http://127.0.0.1:4000/v1/chat/completions, got '${
                    toString (factoryRouterOpenai.api_url or null)
                  }'.";
                assert pkgs.lib.assertMsg (!(factoryRouterOpenai ? api_key))
                  "fabro-vm: the llm-router openai provider slice must not embed an api_key; the LiteLLM master key arrives as OPENAI_API_KEY from the sops template.";
                assert pkgs.lib.assertMsg
                  (
                    (factoryStateAdapter.name or "") == "kv"
                    && (factoryStateAdapter.config.store_method or "") == "file_based"
                    && (factoryStateAdapter.config.file_path or "") == "/var/lib/iii-software-factory/state"
                  )
                  "fabro-vm: the state worker must persist its kv store at /var/lib/iii-software-factory/state (not the per-start project copy).";
                assert pkgs.lib.assertMsg
                  (
                    toString vm.fabro.iiiSoftwareFactory.llmRouterPackage
                    == toString self.nixosConfigurations.fabro-vm.pkgs.iii-workers.llm-router
                    &&
                      toString vm.fabro.iiiSoftwareFactory.providerOpenaiPackage
                      == toString self.nixosConfigurations.fabro-vm.pkgs.iii-workers.provider-openai
                    &&
                      toString vm.fabro.iiiSoftwareFactory.statePackage
                      == toString self.nixosConfigurations.fabro-vm.pkgs.iii-workers.state
                    &&
                      toString vm.fabro.iiiSoftwareFactory.cronPackage
                      == toString self.nixosConfigurations.fabro-vm.pkgs.iii-workers.cron
                    &&
                      toString vm.fabro.iiiSoftwareFactory.githubPackage
                      == toString self.nixosConfigurations.fabro-vm.pkgs.iii-workers.github
                    &&
                      toString vm.fabro.iiiSoftwareFactory.ghPackage == toString self.nixosConfigurations.fabro-vm.pkgs.gh
                    &&
                      toString vm.fabro.iiiSoftwareFactory.judgePackage
                      == toString self.nixosConfigurations.fabro-vm.pkgs.iii-workers.judge
                    &&
                      toString vm.fabro.iiiSoftwareFactory.judgeOpenaiPackage
                      == toString self.nixosConfigurations.fabro-vm.pkgs.judgeOpenAiLitellm
                  )
                  "fabro-vm: fabro.iiiSoftwareFactory must use the pinned pkgs.iii-workers.{llm-router,provider-openai,state,cron,github,judge} packages, pkgs.gh, and the source-built pkgs.judgeOpenAiLitellm.";
                assert pkgs.lib.assertMsg
                  (pkgs.lib.hasInfix "GH_TOKEN=" vm.sops.templates."iii-software-factory-env".content)
                  "fabro-vm: the iii-software-factory-env template must export GH_TOKEN for the github worker's child gh processes.";
                assert pkgs.lib.assertMsg (pkgs.lib.hasInfix "III_COMPOSE_STATE_DIR=/var/lib/iii-software-factory" (
                  pkgs.lib.concatStringsSep " " (
                    vm.systemd.services.iii-software-factory.serviceConfig.Environment or [ ]
                  )
                )) "fabro-vm: iii-software-factory must keep Compose state under /var/lib/iii-software-factory.";
                assert pkgs.lib.assertMsg
                  (builtins.any (package: pkgs.lib.hasPrefix "bash" (package.pname or package.name or "")) (
                    vm.systemd.services.iii-software-factory.path or [ ]
                  ))
                  "fabro-vm: iii-software-factory must put bash on PATH so Compose can run scripts.run through sh -c.";
                # OpenCode v1 web console (configurations/fabro-vm/opencode.nix).
                assert pkgs.lib.assertMsg (
                  vm.systemd.services ? opencode
                ) "fabro-vm: systemd.services.opencode must be defined (the web console).";
                assert pkgs.lib.assertMsg (vm.systemd.services.opencode.serviceConfig.DynamicUser or false
                ) "fabro-vm: the opencode service must run as a DynamicUser.";
                assert pkgs.lib.assertMsg (builtins.elem "opencode" (
                  vm.systemd.services.opencode.serviceConfig.StateDirectory or [ ]
                )) "fabro-vm: the opencode service must own /var/lib/opencode via StateDirectory.";
                assert pkgs.lib.assertMsg (
                  vm.systemd.services.opencode.serviceConfig.EnvironmentFile == vm.sops.templates."opencode-env".path
                ) "fabro-vm: the opencode service must consume the sops-rendered env file.";
                assert pkgs.lib.assertMsg
                  (builtins.all
                    (name: builtins.any (p: (p.pname or p.name or "") == name) vm.systemd.services.opencode.path)
                    [
                      "git"
                      "gh"
                      "nix"
                    ]
                  )
                  "fabro-vm: the opencode service PATH must provide git, gh, and nix (there is no git-mcp on the guest).";
                assert pkgs.lib.assertMsg
                  (pkgs.lib.hasInfix vm.sops.secrets."opencode-signing-key".path (
                    vm.systemd.services.opencode.serviceConfig.LoadCredential or ""
                  ))
                  "fabro-vm: the opencode service must load the signing key from the sops store as a systemd credential.";
                assert pkgs.lib.assertMsg
                  (
                    builtins.hasAttr "opencode-github-token" vm.sops.secrets
                    && builtins.hasAttr "opencode-server-password" vm.sops.secrets
                    && builtins.hasAttr "opencode-signing-key" vm.sops.secrets
                  )
                  "fabro-vm: sops.secrets must declare the opencode GitHub token, server password, and signing key.";
                assert pkgs.lib.assertMsg
                  (
                    pkgs.lib.hasInfix "GITHUB_TOKEN=" vm.sops.templates."opencode-env".content
                    && pkgs.lib.hasInfix "OPENCODE_SERVER_PASSWORD=" vm.sops.templates."opencode-env".content
                    &&
                      pkgs.lib.hasInfix vm.sops.placeholder."opencode-github-token"
                        vm.sops.templates."opencode-env".content
                    &&
                      pkgs.lib.hasInfix vm.sops.placeholder."opencode-server-password"
                        vm.sops.templates."opencode-env".content
                  )
                  "fabro-vm: the opencode env template must export the GitHub token and server password from the sops store.";
                assert pkgs.lib.assertMsg (
                  vm.sops.templates."opencode-env".restartUnits == [ "opencode.service" ]
                ) "fabro-vm: the opencode env template must restart opencode when the rendered values change.";
                assert pkgs.lib.assertMsg (
                  !(vm.systemd.services ? mcpproxy)
                ) "fabro-vm: no mcpproxy unit in the guest (the gateway is deliberately not installed).";
                assert pkgs.lib.assertMsg (
                  !builtins.any (p: (p.pname or p.name or "") == "mcpproxy-go") vm.environment.systemPackages
                ) "fabro-vm: mcpproxy-go must not be in the guest systemPackages.";
                # Sandbox image and its guest wiring (nix-built-container-for-
                # default-fabro-environmen spec, task 7.2; design "Repository
                # Checks → Implementation Notes"; requirements 6.1, 6.2). Each
                # assertion names the missing or misconfigured element, so a
                # regression fails evaluation with an actionable message.
                assert pkgs.lib.assertMsg vm.fabro.sandboxImage.enable
                  "fabro-vm: fabro.sandboxImage.enable must be true (the repo-owned sandbox image is the default environment image).";
                assert pkgs.lib.assertMsg (vm.systemd.services ? "fabro-sandbox-image-load")
                  "fabro-vm: systemd.services.\"fabro-sandbox-image-load\" must be defined (the sandbox image loader).";
                assert pkgs.lib.assertMsg (
                  vm.systemd.services."fabro-sandbox-image-load".serviceConfig.Type == "oneshot"
                ) "fabro-vm: the sandbox image loader must be a oneshot unit.";
                assert pkgs.lib.assertMsg
                  (
                    let
                      execStart = toString vm.systemd.services."fabro-sandbox-image-load".serviceConfig.ExecStart;
                      archive = builtins.unsafeDiscardStringContext (toString vm.fabro.sandboxImage.archive);
                      digest = builtins.unsafeDiscardStringContext (toString vm.fabro.sandboxImage.digest);
                    in
                    pkgs.lib.hasInfix archive execStart && pkgs.lib.hasInfix digest execStart
                  )
                  "fabro-vm: the sandbox image loader's ExecStart must embed the archive and digest store paths (so a contents change reloads the image).";
                assert pkgs.lib.assertMsg
                  (builtins.elem "fabro-sandbox-image-load.service" vm.systemd.services.fabro.after)
                  "fabro-vm: fabro.service must start after the sandbox image loader.";
                assert pkgs.lib.assertMsg
                  (builtins.elem "fabro-sandbox-image-load.service" vm.systemd.services.fabro.wants)
                  "fabro-vm: fabro.service must want the sandbox image loader (the image is loaded before Fabro uses it).";
                # The keeper container re-pins the loaded image against the
                # hourly `podman system prune -af --volumes` reaper (autoPrune
                # above): the image is only referenced transiently while Fabro
                # creates sandbox containers, so without a running reference
                # the reaper deletes it between runs and the next run's docker
                # provider fails pulling `localhost/fabro-sandbox`.
                assert pkgs.lib.assertMsg (vm.systemd.services ? "fabro-sandbox-image-keep")
                  "fabro-vm: systemd.services.\"fabro-sandbox-image-keep\" must be defined (the keeper that pins the loaded sandbox image).";
                assert pkgs.lib.assertMsg
                  (
                    vm.systemd.services."fabro-sandbox-image-keep".serviceConfig.Type == "simple"
                    && vm.systemd.services."fabro-sandbox-image-keep".serviceConfig.Restart == "always"
                  )
                  "fabro-vm: the sandbox image keeper must be a restarting service (a running container pins the image against `podman system prune -a --volumes`).";
                assert pkgs.lib.assertMsg (
                  builtins.elem "fabro-sandbox-image-load.service"
                    vm.systemd.services."fabro-sandbox-image-keep".after
                  &&
                    builtins.elem "fabro-sandbox-image-load.service"
                      vm.systemd.services."fabro-sandbox-image-keep".requires
                ) "fabro-vm: the sandbox image keeper must start after and require the sandbox image loader.";
                assert pkgs.lib.assertMsg
                  (
                    let
                      execStart = toString vm.systemd.services."fabro-sandbox-image-keep".serviceConfig.ExecStart;
                      digest = builtins.unsafeDiscardStringContext (toString vm.fabro.sandboxImage.digest);
                    in
                    pkgs.lib.hasInfix digest execStart
                  )
                  "fabro-vm: the sandbox image keeper's ExecStart must embed the digest store path (so a contents change restarts the keeper on the new digest).";
                assert pkgs.lib.assertMsg (vm.systemd.services ? "fabro-sandbox-env")
                  "fabro-vm: systemd.services.\"fabro-sandbox-env\" must be defined (the default-environment reconciler).";
                assert pkgs.lib.assertMsg (
                  vm.systemd.services."fabro-sandbox-env".serviceConfig.Type == "oneshot"
                ) "fabro-vm: the default-environment reconciler must be a oneshot unit.";
                assert pkgs.lib.assertMsg
                  (
                    builtins.elem "fabro.service" vm.systemd.services."fabro-sandbox-env".after
                    && builtins.elem "fabro-sandbox-image-load.service" vm.systemd.services."fabro-sandbox-env".after
                  )
                  "fabro-vm: the default-environment reconciler must start after fabro.service and the sandbox image loader.";
                assert pkgs.lib.assertMsg
                  (
                    builtins.elem "fabro.service" vm.systemd.services."fabro-sandbox-env".requires
                    && builtins.elem "fabro-sandbox-image-load.service" vm.systemd.services."fabro-sandbox-env".requires
                  )
                  "fabro-vm: the default-environment reconciler must require fabro.service and the sandbox image loader.";
                assert pkgs.lib.assertMsg
                  (
                    vm.systemd.services."fabro-sandbox-env".serviceConfig.EnvironmentFile
                    == vm.sops.templates."fabro-env".path
                  )
                  "fabro-vm: the default-environment reconciler must consume the sops fabro-env template (FABRO_DEV_TOKEN).";
                assert pkgs.lib.assertMsg
                  (
                    let
                      mounts = vm.virtualisation.containers.containersConf.settings.containers.mounts;
                    in
                    builtins.elem "type=bind,source=/nix/store,destination=/nix/store,ro" mounts
                    && builtins.elem "type=bind,source=/nix/var/nix/daemon-socket,destination=/nix/var/nix/daemon-socket" mounts
                    && builtins.elem "type=tmpfs,destination=/tmp" mounts
                  )
                  "fabro-vm: containers.conf mounts must bind the host /nix/store read-only, the Nix daemon socket, and mount a /tmp tmpfs into every container.";
                assert pkgs.lib.assertMsg (pkgs.lib.hasInfix ''environment.id = "default"'' (
                  builtins.readFile ./configurations/fabro-vm/fabro.nix
                )) "fabro-vm: run.environment.id must be \"default\" (the sandbox image's Fabro environment).";
                "fabro-vm (aarch64-linux): services.lima=true; openssh=true; podman=true (dockerSocket+dockerCompat; autoPrune hourly -a --volumes → generated podman-prune oneshot+timer reaps leaked sandbox containers/images/volumes); nix store maintenance via the nix-gc and nix-optimise daily timers (GC retains 7 days of generations); litellm+fabro+opencode systemd services with fabro→{litellm,podman.socket} requires+after; sops store secrets/fabro.fabro.yaml decrypted to /run/secrets via the guest age key (nine keys; fabro.onePasswordSecrets maps each to its 1Password source and drives fabro-sync-from-1password); fabro consumes sops.templates.\"fabro-env\", litellm LITELLM_MASTER_KEY via sops.templates.\"litellm-env\" (its state store is the shared cluster's litellm database: owner litellm_migrator, a separate litellm_app role with CONNECT/USAGE/table-DML/sequence-USAGE grants and no DDL, the proxy as the fixed litellm account with DynamicUser=false on litellm-db-unstable (LiteLLM 1.108.0) plus the generated Prisma 5.17.0 client, DATABASE_URL host=/run/postgresql with no password, DISABLE_SCHEMA_UPDATE=true, an hourly litellm-chatgpt-token-refresh timer materializing the ChatGPT OAuth token as /var/lib/litellm/openai.env for the Decisions deployment (litellm.service reads it as an optional EnvironmentFile), and the chain postgresql→postgresql-setup→postgres-bootstrap→litellm-db-init→postgres-grants→litellm with /var/lib/litellm/chatgpt re-owned 0700 litellm:litellm), opencode consumes sops.templates.\"opencode-env\" (GITHUB_TOKEN/GH_TOKEN + LITELLM_MASTER_KEY + OPENCODE_SERVER_PASSWORD) and the sops signing key via LoadCredential; opencode runs as a DynamicUser (StateDirectory /var/lib/opencode incl. workspace) with git/gh/nix on PATH; tailscale registered from the sops OAuth secret (tag:fabro, preauthorized, ephemeral) with svc:fabro tcp:443→127.0.0.1:32276, svc:litellm tcp:443→127.0.0.1:4000, and svc:opencode tcp:443→127.0.0.1:4096 advertised after registration; tailscale-reconcile re-runs tailscale up with the sops OAuth key on a two-minute timer whenever the ephemeral node is reaped (Self.Online=false, AuthURL set, or BackendState NeedsLogin/NeedsMachineAuth/Stopped); fabro state lives on the host via the VZ virtiofs share /var/lib/fabro←~/.local/state/fabro (stock kernel provides VIRTIO_FS=m, no kernel override); service runs as the Lima cidata user with ReadWritePaths+RequiresMountsFor; sudo.wheelNeedsPassword=false; mutableUsers=true; fabro-lima-user-manager enables linger and starts the cidata user manager for switch-to-configuration; nix experimental-features=[nix-command flakes]; systemPackages has fabro+litellm; overlays=[fabro unstable-packages custom-packages]; sandbox: fabro.sandboxImage enabled (pinned nix-snapshotter OCI archive + manifest-digest derivation); fabro-sandbox-image-load oneshot embeds the archive+digest store paths (fabro.service after+wants it); fabro-sandbox-image-keep restarting service runs a keeper container from the loaded image (pins it against the hourly prune -af --volumes); fabro-sandbox-env oneshot after+requires fabro.service+loader and consumes sops.templates.\"fabro-env\"; containers.conf mounts /nix/store read-only, the Nix daemon socket, and a /tmp tmpfs for every container; run.environment.id=default; iii engine: ${vm.fabro.iii.package.pname} ${vm.fabro.iii.package.version} installed as iii.service (DynamicUser, read-only rendered config with the single iii-worker-manager entry on loopback 127.0.0.1:49134 and no project worker), supervised by ${vm.fabro.iii.supervisorPackage.pname} (Type=notify/NotifyAccess=main, WatchdogSec ${toString vm.fabro.iii.watchdogSec}s, readiness gate ${toString vm.fabro.iii.readinessTimeoutSec}s on the engine-owned loopback listener, stop timeout ${toString vm.fabro.iii.stopTimeoutSec}s with SIGTERM→SIGKILL escalation); iii console: ${vm.fabro.iiiConsole.package.pname} ${vm.fabro.iiiConsole.package.version} installed as iii-console.service (DynamicUser, state in /var/lib/iii-console, generated console Compose project running the ade path worker on loopback 127.0.0.1:3113 and connected to ws://127.0.0.1:49134); iii software-factory: ${vm.fabro.iiiSoftwareFactory.llmRouterPackage.pname} ${vm.fabro.iiiSoftwareFactory.llmRouterPackage.version} + ${vm.fabro.iiiSoftwareFactory.providerOpenaiPackage.pname} ${vm.fabro.iiiSoftwareFactory.providerOpenaiPackage.version} + ${vm.fabro.iiiSoftwareFactory.statePackage.pname} ${vm.fabro.iiiSoftwareFactory.statePackage.version} + ${vm.fabro.iiiSoftwareFactory.cronPackage.pname} ${vm.fabro.iiiSoftwareFactory.cronPackage.version} + ${vm.fabro.iiiSoftwareFactory.githubPackage.pname} ${vm.fabro.iiiSoftwareFactory.githubPackage.version} (gh ${vm.fabro.iiiSoftwareFactory.ghPackage.version}) + ${vm.fabro.iiiSoftwareFactory.judgePackage.pname} ${vm.fabro.iiiSoftwareFactory.judgePackage.version} + ${vm.fabro.iiiSoftwareFactory.judgeOpenaiPackage.pname} ${vm.fabro.iiiSoftwareFactory.judgeOpenaiPackage.version} installed as iii-software-factory.service (DynamicUser, state in /var/lib/iii-software-factory incl. the file-backed state worker store, generated software-factory Compose project on ws://127.0.0.1:49134 with the llm-router entry pointed at LiteLLM's http://127.0.0.1:4000/v1/chat/completions, the github entry pinning gh and reading its GH_TOKEN credential from sops, the judge entry defaulting to the judge-openai provider compiled against LiteLLM's http://127.0.0.1:4000/v1/decisions and its gateway-only gpt-6-luna-decisions model, and the master key via sops OPENAI_API_KEY); tailscale-serve advertises svc:iii tcp:443→127.0.0.1:49134 and svc:iii-console tcp:443→127.0.0.1:3113 after the unchanged svc:fabro, svc:litellm, and svc:opencode handlers";

            in
            pkgs.runCommand "fabro-vm-guest-eval"
              {
                inherit guestReport;
              }
              ''
                printf '%s\n' "$guestReport" > "$out"
              '';

          # Regression gate for the aarch64-linux dev shell: `nix develop` on
          # the fabro VM must expose prek (the canonical hooks) and the pinned
          # fabro CLI (`fabro validate`), or Kiro/oneshot runs are blocked.
          aarch64-linux-devshell =
            let
              inputNames = map (p: p.name or "") self.devShells.aarch64-linux.default.buildInputs;
              hasPackage = prefix: pkgs.lib.any (name: pkgs.lib.hasPrefix prefix name) inputNames;
              missing = builtins.filter (p: !(hasPackage p)) [
                "prek-"
                "fabro-"
              ];
            in
            assert pkgs.lib.assertMsg (missing == [ ])
              "aarch64-linux-devshell: `nix develop` is missing [ ${pkgs.lib.concatStringsSep ", " missing} ]; the fabro guest cannot run prek or fabro validate.";
            pkgs.runCommand "aarch64-linux-devshell" { } ''
              touch $out
            '';

          # Pinned-input check for the sandbox image (nix-built-container-for-
          # default-fabro-environmen spec, task 7.1; design "Repository Checks
          # → Implementation Notes"; requirements 2.2, 2.3, 6.1, 6.2). The
          # check reads flake.lock and fails evaluation unless the root
          # `nix-snapshotter` input edge resolves to a node carrying
          # locked.rev + locked.narHash, so an unpinned image input cannot
          # ship. The logic lives in scripts/fabro-sandbox-pinned.nix so the
          # fixture-based assertion in tests/fabro-sandbox can evaluate the
          # same function.
          fabro-sandbox-pinned = import ./scripts/fabro-sandbox-pinned.nix {
            inherit pkgs;
            lockFile = ./flake.lock;
          };

          # Node test harness for the sandbox image and its guest wiring
          # (nix-built-container-for-default-fabro-environmen spec, task 7.3;
          # design "Repository Checks → Implementation Notes" and "Testing
          # Strategy"; requirements 6.1, 6.2). The suite evaluates the guest
          # configuration through the flake (`fabro.sandboxImage`'s OCI config,
          # contents, archive, and digest derivation; the loader/reconciler
          # unit shape and ordering; the containers.conf mounts; the reconciler
          # GET/compare/If-Match flow), so a regression fails the check with a
          # named assertion. Mirrors the `fabro-service` check: the source is
          # copied into the sandbox and `nix` + `nodejs` run the tests there.
          fabro-sandbox-tests =
            pkgs.runCommand "fabro-sandbox-tests"
              {
                nativeBuildInputs = [
                  pkgs.nix
                  pkgs.nodejs
                ];
              }
              ''
                export HOME=$(mktemp -d)
                export NIX_CONFIG="experimental-features = nix-command flakes"
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                node --test tests/fabro-sandbox/
                touch $out
              '';

          litellm-service =
            pkgs.runCommand "litellm-service"
              {
                nativeBuildInputs = [
                  pkgs.nix
                  pkgs.nodejs
                ];
              }
              ''
                export HOME=$(mktemp -d)
                export NIX_CONFIG="experimental-features = nix-command flakes"
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                node --test tests/litellm-service/
                touch $out
              '';

          litellm-routing =
            pkgs.runCommand "litellm-routing"
              {
                nativeBuildInputs = [
                  pkgs.nix
                  pkgs.nodejs
                ];
              }
              ''
                export HOME=$(mktemp -d)
                export NIX_CONFIG="experimental-features = nix-command flakes"
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                node --test tests/litellm-routing/
                touch $out
              '';

          litellm-affinity-bridge =
            pkgs.runCommand "litellm-affinity-bridge"
              {
                nativeBuildInputs = [ pkgs.python3 ];
              }
              ''
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                export PYTHONPATH=configurations/fabro-vm
                export PYTHONDONTWRITEBYTECODE=1
                python3 -m unittest discover -s tests/litellm-affinity-bridge
                touch $out
              '';

          rtk-opencode-tests =
            pkgs.runCommand "rtk-opencode-tests"
              {
                nativeBuildInputs = [
                  pkgs.nix
                  pkgs.nodejs
                ];
              }
              ''
                export HOME=$(mktemp -d)
                export NIX_CONFIG="experimental-features = nix-command flakes"
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                node --experimental-strip-types --test tests/rtk-opencode/*.test.js tests/rtk-opencode/*.test.ts
                touch $out
              '';

          opencode-nono-audit-tests =
            pkgs.runCommand "opencode-nono-audit-tests"
              {
                nativeBuildInputs = [
                  pkgs.nodejs_22
                ];
              }
              ''
                export HOME=$(mktemp -d)
                # Resolve `require('better-sqlite3')` (and the SqliteReader
                # reused from scripts/opencode-cost-report.js) against the
                # vendored deps tree. The cost-report library is required
                # via its relative path from the copied source, so only
                # NODE_PATH is needed here.
                export NODE_PATH=${pkgs.opencode-cost-diagnosis-deps}/lib/node_modules
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                node --test tests/opencode-nono-audit/
                touch $out
              '';

          inherit (pkgs) github-mcp-server;

          grep-app-mcp =
            pkgs.runCommand "grep-app-mcp"
              {
                nativeBuildInputs = [
                  pkgs.nix
                  pkgs.nodejs
                ];
              }
              ''
                export HOME=$(mktemp -d)
                export NIX_CONFIG="experimental-features = nix-command flakes"
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                node --test tests/grep-app-mcp/
                touch $out
              '';

          ast-grep-mcp =
            pkgs.runCommand "ast-grep-mcp"
              {
                nativeBuildInputs = [
                  pkgs.nix
                  pkgs.nodejs
                ];
              }
              ''
                export HOME=$(mktemp -d)
                export NIX_CONFIG="experimental-features = nix-command flakes"
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                node --test tests/ast-grep-mcp/
                touch $out
              '';

          # Renderer + syntax-gate verification for hammerspoon-keybindings
          # (Task 8.2). System-agnostic — pure `nix eval` of render.nix over
          # fixtures.nix plus `luac -p` (the exact gate checked-config.nix
          # runs), so it needs no Hammerspoon bundle or host (Req 4.4) and lives
          # here rather than the aarch64-gated `hammerspoonChecks`. The node
          # tests assert render content per action type (4.2), eval-abort on
          # malformed sets (4.3), and luac accept/reject on valid/broken Lua
          # (5.1/5.3). `pkgs.lua5_4` supplies the `luac` parser binary.
          hammerspoon-keybindings =
            pkgs.runCommand "hammerspoon-keybindings"
              {
                nativeBuildInputs = [
                  pkgs.nix
                  pkgs.nodejs
                  pkgs.lua5_4
                ];
              }
              ''
                export HOME=$(mktemp -d)
                export NIX_CONFIG="experimental-features = nix-command flakes"
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                node --test tests/hammerspoon-keybindings/
                touch $out
              '';

          opencode-turn-timestamps-tests =
            pkgs.runCommand "opencode-turn-timestamps-tests"
              {
                nativeBuildInputs = [
                  pkgs.nodejs
                ];
              }
              ''
                export HOME=$(mktemp -d)
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                node --test tests/opencode-turn-timestamps/patch-contract.test.js
                touch $out
              '';

          opencode-turn-timestamps-package = pkgs.runCommand "opencode-turn-timestamps-package" { } ''
            export HOME=$(mktemp -d)
            export XDG_CACHE_HOME="$HOME/.cache"
            export XDG_CONFIG_HOME="$HOME/.config"
            export XDG_DATA_HOME="$HOME/.local/share"
            ${pkgs.opencode-pinned}/bin/opencode --version > version.txt
            test -s version.txt
            touch $out
          '';

          git-cache-clone-package = pkgs.runCommand "git-cache-clone-package" { } ''
            export HOME=$(mktemp -d)
            export XDG_CACHE_HOME="$HOME/.cache"
            export XDG_CONFIG_HOME="$HOME/.config"
            export XDG_DATA_HOME="$HOME/.local/share"
            export XDG_STATE_HOME="$HOME/.local/state"

            ${gitCacheClone}/bin/git-cache-clone --help > help.txt
            test -s help.txt

            ${gitCacheClone}/bin/git-cache-clone --version > version.txt
            read -r version < version.txt
            test "$version" = "git-cache-clone 0.1.0"

            PATH="${gitCacheClone}/bin:$PATH" ${pkgs.git}/bin/git cache-clone --version > git-version.txt
            read -r git_version < git-version.txt
            test "$git_version" = "git-cache-clone 0.1.0"

            test ! -e "$XDG_STATE_HOME/git-clone-isolation"
            touch $out
          '';

          git-clone-isolation-package = git-cache-clone-package;

          git-cache-clone =
            pkgs.runCommand "git-cache-clone"
              {
                nativeBuildInputs = [
                  pkgs.git
                  pkgs.git-lfs
                  pkgs.nix
                  pkgs.nodejs
                ];
              }
              ''
                export HOME=$(mktemp -d)
                export XDG_CACHE_HOME="$HOME/.cache"
                export XDG_CONFIG_HOME="$HOME/.config"
                export XDG_DATA_HOME="$HOME/.local/share"
                export XDG_STATE_HOME="$HOME/.local/state"
                export NIX_CONFIG="experimental-features = nix-command flakes"
                export GIT_CACHE_CLONE_BIN="${gitCacheClone}/bin/git-cache-clone"

                cp -R ${./.} source
                chmod -R u+w source
                cd source

                node --test tests/git-clone-isolation/
                touch $out
              '';

          git-clone-isolation = git-cache-clone;

          # Phase B operator validator builds + `--help` is non-empty
          # (rtk-install spec task 6.1). The script's full end-to-end
          # path requires a switched host (real metadata.json, real
          # plugin file, real opencode-stable.db); this check proves
          # that on the build host the derivation evaluates, the
          # shellcheck pass embedded in writeShellApplication accepts
          # the body, and `--help` short-circuits before any
          # discovery, exiting 0 with a non-empty usage block.
          rtk-opencode-validate-check =
            let
              validate = pkgs.callPackage ./scripts/rtk-opencode-validate.nix {
                rtk-opencode-smoke-test = pkgs.callPackage ./scripts/rtk-opencode-smoke-test.nix { };
                opencode-cost-report = pkgs.callPackage ./scripts/opencode-cost-report.nix { };
              };
            in
            pkgs.runCommand "rtk-opencode-validate-check" { } ''
              # Exit 0 + non-empty stdout proves the help short-circuit
              # works without touching $HOME, $XDG_CONFIG_HOME, or the
              # cost-report subprocess — the contract the operator
              # relies on when running the script unsure-of-state.
              ${validate}/bin/rtk-opencode-validate --help > help.txt
              test -s help.txt
              ${validate}/bin/rtk-opencode-validate --version > /dev/null
              touch $out
            '';

          # Builds the opencode-nono-audit CLI wrapper (Task 1.2) and
          # exercises its `--help`/`--version` short-circuits. Proves the
          # writeShellApplication body passes shellcheck and the wrapper
          # resolves its NODE_PATH/library env without a switched host or
          # live audit sources.
          opencode-nono-audit-validate-check =
            let
              cli = pkgs.callPackage ./scripts/opencode-nono-audit.nix { };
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

          # Builds the opencode-nono-validate CLI (Task 5.1) and exercises
          # its `--help`/`--version` short-circuits. Proves the
          # writeShellApplication body passes shellcheck and the wrapper's
          # help/version paths exit 0 without a switched host, rendered nono
          # profiles, or a live launcher — both short-circuit before any
          # profile/launcher discovery (R6.1, R7.5). The script writes usage
          # and the version banner to stderr (mirroring its `fail()`
          # diagnostic convention), so capture stderr to assert non-empty
          # help output.
          opencode-nono-validate-check =
            let
              validate = pkgs.callPackage ./scripts/opencode-nono-validate.nix { };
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

          # Agent workflows inherit the runner's deepseek-v4.1-flash default;
          # ensure a saturated OpenCode Go cell fails over to the
          # ChatGPT-backed gpt-6-luna target instead of ending the run. The
          # same offline check also runs the oneshot workflow unit tests.
          fabro-workflows-model-fallbacks =
            pkgs.runCommand "fabro-workflows-model-fallbacks"
              {
                nativeBuildInputs = [
                  pkgs.git
                  pkgs.python3
                ];
              }
              ''
                export HOME=$(mktemp -d)
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                python3 tests/fabro-workflows/model-fallbacks.test.py
                python3 tests/fabro-workflows/oneshot-salvage.test.py
                python3 tests/fabro-workflows/oneshot-triage.test.py
                python3 tests/fabro-workflows/oneshot-typed-result.test.py
                python3 tests/fabro-workflows/oneshot-rate-limit.test.py
                python3 tests/fabro-workflows/routing.test.py
                python3 tests/oneshot-workflow.test.py
                touch $out
              '';

          # Dependency-release cooldown policy (issue #241): every package
          # manager in use here must refuse versions published less than seven
          # days ago. The test is offline and reads the manifests, the
          # per-project npm configs, `uv.toml`, and `.github/dependabot.yml`
          # (the only release-age control Cargo, Go, Nix, and Actions have).
          dependency-cooldown =
            pkgs.runCommand "dependency-cooldown"
              {
                nativeBuildInputs = [ pkgs.python3 ];
              }
              ''
                export HOME=$(mktemp -d)
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                python3 tests/dependency-cooldown/cooldown.test.py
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
                  stockLock = (builtins.fromJSON (builtins.readFile ./flake.lock)).nodes.nix-stock.locked;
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
                      builders = builtins.substring 0 1 host.nix.settings.builders;
                      buildersUseSubstitutes = host.nix.settings.builders-use-substitutes;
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
                compat = ./flake/compat.nix;
                flake = ./flake.nix;
              }
              ''
                cp -R ${./tests/flake-layout} tests
                chmod -R u+w tests
                export PYTHONDONTWRITEBYTECODE=1
                python3 tests/baseline.test.py
                python3 tests/compat.test.py \
                  --nix ${pkgs.nix}/bin/nix \
                  --compat "$compat" \
                  --flake "$flake"
                python3 tests/baseline_check.py check \
                  --baseline tests/baseline.json \
                  --inventory "$inventory" \
                  --output "$out"
              '';

          pre-commit-check = inputs.git-hooks.lib.${system}.run {
            src = ./.;
            package = pkgs.prek;

            hooks = {
              # Formatting
              nixfmt.enable = true;

              # Linters
              statix = {
                enable = true;
                settings.config = "./.statix.toml";
              };

              deadnix.enable = true;

              markdownlint = {
                enable = true;
                files = "^\\.fabro/.*\\.md$";
                settings.configuration = {
                  # Workflow prompts are templates with intentional long lines,
                  # unspaced heading interpolations, continued list numbering,
                  # inline HTML in {{ ... }} interpolations, and padded code
                  # spans. Lint everything else.
                  MD013 = false;
                  MD018 = false;
                  MD029 = false;
                  MD031 = false;
                  MD033 = false;
                  MD038 = false;
                };
              };

              shellcheck = {
                enable = true;
                files = "^scripts/pin-workflow-versions\\.sh$";
              };

              shfmt = {
                enable = true;
                files = "^scripts/pin-workflow-versions\\.sh$";
                settings = {
                  language-dialect = "bash";
                  indent = 2;
                };
              };

              gitleaks = {
                enable = true;
                name = "gitleaks";
                # git-hooks.nix already appends
                # `git --pre-commit --redact --staged --verbose` as args.
                entry = "${pkgs.gitleaks}/bin/gitleaks";
                language = "system";
                pass_filenames = false;
              };

              dependency-cooldown = {
                enable = true;
                name = "dependency-cooldown";
                entry = "${pkgs.python3}/bin/python3 tests/dependency-cooldown/cooldown.test.py";
                language = "system";
                pass_filenames = false;
              };

              flake-checker = {
                enable = true;
                # flake-checker 0.2.11 (shipped by both nixpkgs 25.11 and
                # 26.05) carries a baked-in allowlist of "supported" nixpkgs
                # branches that predates 26.05, so it false-flags the
                # nixpkgs-26.05-darwin input as unsupported and fails the hook.
                # Disable ONLY that sub-check via its env toggle, and relax the
                # built-in 30-day outdated-input threshold to 90 days via CEL
                # while retaining the owner check. Drop this override once a
                # flake-checker that recognizes 26.05 lands in nixpkgs.
                entry = pkgs.lib.mkForce "${pkgs.writeShellScript "flake-checker-skip-supported" ''
                  export NIX_FLAKE_CHECKER_CHECK_SUPPORTED=false
                  exec ${pkgs.flake-checker}/bin/flake-checker -f -c 'numDaysOld < 90 && owner == "NixOS"' "$@"
                ''}";
              };

              # Custom guards
              no-tmp-paths = {
                enable = true;
                name = "No /tmp/ paths in nix files";
                entry = "${pkgs.gnugrep}/bin/grep -rn '/tmp/' --include='*.nix'";
                language = "system";
                files = "\\.nix$";
                pass_filenames = false;
              };

              no-builtins-fetch = {
                enable = true;
                name = "No builtins.fetchGit/fetchTarball";
                entry = "${pkgs.bash}/bin/bash -c '${pkgs.gnugrep}/bin/grep -rn \"builtins\\.fetchGit\\|builtins\\.fetchTarball\\|builtins\\.fetchurl\" --include=\"*.nix\" --exclude=flake.nix && exit 1 || exit 0'";
                language = "system";
                pass_filenames = false;
              };

              no-hardcoded-users = {
                enable = true;
                name = "No hardcoded /Users/ in module code";
                entry = "${pkgs.bash}/bin/bash -c '${pkgs.gnugrep}/bin/grep -rn \"/Users/\" --include=\"*.nix\" --exclude=flake.nix | ${pkgs.gnugrep}/bin/grep -v \"\\$\\{\" && exit 1 || exit 0'";
                language = "system";
                pass_filenames = false;
              };
            };
          };
            /*nixfmt:enable*/
          };
          origins = {
            # Area scope/lock gate (tasks 5 and 9; Requirements 2.4, 2.5, 5.1,
            # 5.2, 5.4, 6.5). Named origin so nixfmt and duplicate-origin
            # detection cover it. The first real area supplies its check and
            # sibling-DAG inventories so the validator compares the manifest's
            # supported systems with the actual area checks.
            layout = {
              flake-layout-scope =
                let
                  checks = pkgs.writeText "flake-layout-checks.json" (
                    builtins.toJSON {
                      fly = {
                        aarch64-linux = [
                          "fly-app-consumer"
                          "fly-app-image"
                          "fly-app-module"
                        ];
                      };
                    }
                  );
                  dag = pkgs.writeText "flake-layout-dag.json" (
                    builtins.toJSON {
                      fly = [ ];
                    }
                  );
                in
                pkgs.runCommand "flake-layout-scope-${system}"
                  {
                    nativeBuildInputs = [ pkgs.python3 ];
                  }
                  ''
                    export HOME=$(mktemp -d)
                    export PYTHONDONTWRITEBYTECODE=1
                    cp -R ${./.} source
                    chmod -R u+w source
                    cd source
                    python3 tests/flake-layout/flake_scope.test.py
                    python3 scripts/flake-scope.py validate --root . --checks ${checks} --dag ${dag} --output "$out"
                  '';
            };
            nixvim = nixvimTests;
            hammerspoon = hammerspoonChecks;
            deskflow = deskflowChecks;
            agentmemory = agentMemoryChecks;
            gh-stack = ghStackMcpChecks;
            # Trailing system-gated check groups are named origins too, so a
            # name claimed by both a gated group and an area export fails
            # duplicate detection instead of being silently shadowed.
            darwin = pkgs.lib.optionalAttrs (builtins.elem system darwinSystems) {
            /*nixfmt:disable*/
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
              }
              ''
                export HOME=$(mktemp -d)
                export NIX_CONFIG="experimental-features = nix-command flakes"
                export GIT_MCP_CHECK_RUNTIME=1
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                go -C scripts/git-mcp-secure-enclave-signer test ./...
                go -C tests/git-mcp/fixtures test ./...
                # The signer suite owns a fixed real-time worker deadline, so
                # run each contract suite in a fresh Node process.
                node --test tests/git-mcp/fixtures/signing-tools.test.js
                node --test tests/git-mcp/signer-adapter.test.js
                node --test tests/git-mcp/hm-render.test.js
                node --test tests/git-mcp/admin-contract.test.js
                node --test tests/git-mcp/upstream-isolation.test.js
                node --test tests/git-mcp/acceptance-client.test.js
                touch $out
              '';

          # The host report resolves `pkgs.opencode-pinned` for the current
          # system and compares it against the Darwin host config, so the
          # store paths only line up on aarch64-darwin.
          opencode-turn-timestamps-hosts =
            pkgs.runCommand "opencode-turn-timestamps-hosts"
              {
                hostReport = opencodeTurnTimestampHostReport;
              }
              ''
                printf '%s\n' "$hostReport" > $out
              '';

          # The opencode-nono render assertions evaluate
          # `darwinConfigurations."Brandons-MacBook-Pro"` (launchd, /Users
          # paths, and a Darwin nodejs derivation), so this check only builds
          # where that host does. Running it on aarch64-linux failed with
          # "platform mismatch / Required system: 'aarch64-darwin'".
          opencode-nono-tests =
            pkgs.runCommand "opencode-nono-tests"
              {
                nativeBuildInputs = [
                  pkgs.nix
                  pkgs.nodejs
                ];
                OPENCODE_NONO_HOSTS = agentMemoryHostMatrix;
              }
              ''
                export HOME=$(mktemp -d)
                export NIX_CONFIG="experimental-features = nix-command flakes"
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                node --test tests/opencode-nono/
                touch $out
              '';

          # home.sqliteBackup only implements the Darwin platforms.
          sqlite-backup-tests = import ./tests/sqlite-backup {
            inherit pkgs;
            inherit (inputs) home-manager;
            realLitestream = if system == "aarch64-darwin" then pkgs.litestream else null;
          };

          # Schema-validate the personal host's rendered Lima YAML with the
          # same limactl the launchd service uses (`limactl validate` is
          # offline; no VM or Linux builder needed). The config comes from an
          # aarch64-darwin host configuration, so the check stays Darwin-only.
          lima-vm-config-validate =
            let
              limaConfigYaml =
                self.darwinConfigurations."Brandons-MacBook-Pro".config.home-manager.users.brandonmcnama.virtualisation.limaVM._configYaml;
            in
            assert pkgs.lib.assertMsg (limaConfigYaml != null)
              "lima-vm-config-validate: the personal host's virtualisation.limaVM._configYaml is null (module disabled?).";
            pkgs.runCommand "lima-vm-config-validate"
              {
                configYaml = limaConfigYaml;
                nativeBuildInputs = [ pkgs.unstable.lima ];
              }
              ''
                export HOME=$(mktemp -d)
                export USER=nix
                limactl validate "$configYaml"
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
          # changes. Neither check sets KIRO_SPEC_CORPUS or touches the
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
                cp -R ${./.kiro}/. "$root/.kiro/"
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
                  local first_status=0
                  local second_status=0

                  kiro-spec --root "$root" --spec "$spec" "$command" \
                    >"$first_out" 2>"$first_err" || first_status=$?
                  kiro-spec --root "$root" --spec "$spec" "$command" \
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

                specs=0
                for spec_dir in "$root"/.kiro/specs/*/; do
                  [ -d "$spec_dir" ] || continue
                  spec="$(basename "$spec_dir")"
                  for command in tasks next status validate; do
                    run_read_twice "$spec" "$command"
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

          # Host and sandbox-image wiring proof (spec
          # rust-based-cli-for-interacting-with-kiro-specs, task 9.5;
          # requirements 1.1, 1.2, 1.3; design "Testing Strategy → Packaging
          # and Nix Checks"). Every host that imports the common Home Manager
          # tree must carry a `kiro-spec` package whose pname and version match
          # the overlay crate, and the fabro-vm sandbox image `contents` must
          # carry the same linux package, down to the derivation the
          # `packages.aarch64-linux.kiro-spec` output exposes. Hosts without a
          # Home Manager import (mac-builder, the build machine) are named
          # exclusions in the report, never silent passes. Each assertion runs
          # at eval time with the host/user or image name in the message, so
          # `nix eval .#checks.aarch64-darwin.kiro-spec-wiring.drvPath` fails
          # too.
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

              guestContents = self.nixosConfigurations.fabro-vm.config.fabro.sandboxImage.contents;
              linuxPackage = self.packages.aarch64-linux.kiro-spec;
              imageMatches = builtins.filter (
                p: (p.pname or "") == expectedPname && (p.version or "") == expectedVersion
              ) guestContents;

              imageReport =
                assert pkgs.lib.assertMsg (imageMatches != [ ])
                  "kiro-spec-wiring: fabro-vm sandbox image contents do not contain ${expectedPname}-${expectedVersion}; the sandbox-image contents entry is missing (Req 1.2).";
                assert pkgs.lib.assertMsg (builtins.any (p: p.drvPath == linuxPackage.drvPath) imageMatches)
                  "kiro-spec-wiring: fabro-vm sandbox image contents contain ${expectedPname}-${expectedVersion} but not the packaged linux derivation (expected drvPath ${linuxPackage.drvPath}) (Req 1.2).";
                "fabro-vm image contents=${expectedPname}-${expectedVersion}; drvPath=${builtins.unsafeDiscardStringContext linuxPackage.drvPath}";
            in
            pkgs.runCommand "kiro-spec-wiring"
              {
                inherit hostReport imageReport;
                excludedHosts = pkgs.lib.concatStringsSep " " excludedHosts;
              }
              ''
                printf 'kiro-spec-wiring: hosts=%s\n' "$hostReport" > "$out"
                printf 'kiro-spec-wiring: excluded hosts without a Home Manager import=%s\n' "$excludedHosts" >> "$out"
                printf 'kiro-spec-wiring: %s\n' "$imageReport" >> "$out"
              '';
            /*nixfmt:enable*/
            };
            fabro = pkgs.lib.optionalAttrs (builtins.elem system fabroSystems) {
            /*nixfmt:disable*/
          # Offline parse/validate of every committed workflow package. The
          # pinned fabro overlay ships artifacts for aarch64-darwin and
          # aarch64-linux; the x86_64 systems keep the check absent rather
          # than failing evaluation.
          fabro-workflows-validate =
            let
              inherit ((pkgs.extend outputs.overlays.fabro)) fabro;
            in
            pkgs.runCommand "fabro-workflows-validate" { nativeBuildInputs = [ fabro ]; } ''
              export HOME=$(mktemp -d)
              cp -R ${./.fabro} .fabro
              chmod -R u+w .fabro
              for workflow in .fabro/workflows/*/workflow.fabro; do
                fabro validate --quiet --no-upgrade-check "$workflow"
              done
              touch $out
            '';
            /*nixfmt:enable*/
            };
            linux = pkgs.lib.optionalAttrs (system == "aarch64-linux") {
            /*nixfmt:disable*/
          # Fly app checks (spec nix-module-for-fly-io-app, task 5.4;
          # Requirements 3.2, 4.1, 4.2, 4.4). The pinned nix-snapshotter
          # builder and the deployment runtime only exist on Linux, so these
          # checks stay absent on the Darwin systems instead of claiming a
          # native Darwin publisher. The module and image entries alias the
          # Fly area checks under the root pin context; the generator entry
          # builds the consumer fixture and the deploy entry runs the
          # deployment suite:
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

          # The consumer fixture consumes the repository's public `lib` and
          # `packages.<system>.fly-app-deploy` outputs, exactly as an external
          # flake would. Evaluating its `outputs` here keeps `nix flake check`
          # pure (a `path:` flake reference is unlocked) while still building
          # the fixture's two-app selection check.
          fly-app-generator =
            ((import ./tests/fly-app/fixture/flake.nix).outputs {
              inherit self;
              inherit (inputs) nixpkgs;
              repo = self;
            }).checks.${system}.fly-app-generator;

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
              # The fixture's nixpkgs leaf is intentionally the same pin as the
              # root input; the harness imports the explicit root source path
              # rather than fetching the fixture directory. Keep the assertion
              # so a future fixture pin divergence fails by name instead of
              # silently substituting the root input.
              fixtureLock = builtins.fromJSON (
                builtins.readFile ./tests/fly-app/fixture/flake.lock
              );
              fixturePin = fixtureLock.nodes.nixpkgs.locked;
              fixturePinMatches =
                fixturePin.rev == inputs.nixpkgs.rev
                && fixturePin.narHash == inputs.nixpkgs.narHash;
            in
            assert
              pkgs.lib.assertMsg fixturePinMatches
                "fly-app-deploy: tests/fly-app/fixture/flake.lock pins nixpkgs ${fixturePin.rev} (${fixturePin.narHash}) but inputs.nixpkgs is ${inputs.nixpkgs.rev} (${inputs.nixpkgs.narHash})";
            pkgs.runCommand "fly-app-deploy"
              {
                nativeBuildInputs = [
                  pkgs.nix
                  pkgs.nodejs
                ];
                FLY_APP_FIXTURE_NIXPKGS = "${inputs.nixpkgs}";
                FLY_APP_FIXTURE_NIXPKGS_REV = fixturePin.rev;
                FLY_APP_FIXTURE_NIXPKGS_NARHASH = fixturePin.narHash;
              }
              ''
                export HOME=$(mktemp -d)
                export NIX_CONFIG="experimental-features = nix-command flakes"
                cp -R ${./.} source
                chmod -R u+w source
                cd source
                export FLY_APP_DEPLOY_SCRIPT="$PWD/flakes/fly/scripts/fly-app-deploy.nix"
                export FLY_APP_PUBLISH_SCRIPT="$PWD/flakes/fly/scripts/fly-app-publish.nix"
                export FLY_APP_RECONCILE_SCRIPT="$PWD/flakes/fly/scripts/fly-app-reconcile.nix"
                node --test tests/fly-app/stub-inputs.test.js tests/fly-app/deploy.test.js
                touch $out
              '';

          # Scratch-cluster contract check (spec
          # postgres-cluster-on-the-fabro-host-for-litellm-a, task 5.3;
          # Requirements 2.8, 3.3-3.4, 3.6, 4.6, 4.7, 8.10-8.15). It starts the
          # guest's own `services.postgresql.finalPackage` (the pinned 18.6
          # server with pg_textsearch, pgvector, and pg_uuidv7) on a temporary
          # Unix socket directory and a non-default port, asserts socket-only
          # reachability plus the extension contract, and applies the guest's
          # generated `fabro.postgres` bootstrap and grant SQL twice against
          # the declared fixture identities. Both the server and the SQL come
          # from `nixosConfigurations.fabro-vm`, so an extension or declaration
          # that leaves the guest fails here. The check builds on a Linux
          # builder and stays absent elsewhere, where initdb cannot run.
          postgres-scratch =
            let
              guest = self.nixosConfigurations.fabro-vm.config;
            in
            import ./tests/postgres-scratch/default.nix {
              inherit pkgs;
              postgresql = guest.services.postgresql.finalPackage;
              bootstrapSql = guest.fabro.postgres.bootstrapSqlFile;
              objectGrantsSql = guest.fabro.postgres.objectGrantsSqlFile;
              databaseNames = pkgs.lib.attrNames guest.fabro.postgres.databases;
              roleNames = pkgs.lib.attrNames guest.fabro.postgres.roles;
            };

          # Schema-initialization contract check (spec
          # postgres-cluster-on-the-fabro-host-for-litellm-a, task 5.4;
          # Requirements 5.6-5.10, 7.4, 7.5, 7.8, 7.12, 8.15). It starts the
          # same scratch cluster as `postgres-scratch`, creates the guest's
          # declared `litellm` database and both roles, applies the guest's
          # generated `fabro.postgres` bootstrap and grant SQL, and runs the
          # installed `litellm-db-init` script twice. The script and the schema
          # both come from `nixosConfigurations.fabro-vm`, so a script, schema,
          # view, or grant change that leaves the guest fails here. The check
          # builds on a Linux builder and stays absent elsewhere, where initdb
          # cannot run.
          litellm-db-init =
            let
              guest = self.nixosConfigurations.fabro-vm.config;
              declaration = guest.fabro.postgres;
            in
            import ./tests/litellm-db-init/default.nix {
              inherit pkgs;
              postgresql = guest.services.postgresql.finalPackage;
              litellmDbInit = guest.systemd.services.litellm-db-init.serviceConfig.ExecStart;
              litellmSchema = guest.services.litellm.package.passthru.schemaPath;
              bootstrapSql = declaration.bootstrapSqlFile;
              objectGrantsSql = declaration.objectGrantsSqlFile;
              databaseNames = pkgs.lib.attrNames declaration.databases;
              roleNames = pkgs.lib.attrNames declaration.roles;
            };
            /*nixfmt:enable*/
            };
          };
        }
      );

      devShells = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          preCommitCheck = self.checks.${system}.pre-commit-check;
          # The generated .pre-commit-config.yaml nix store path
          preCommitConfig = preCommitCheck.config.configFile;
          sopsNixSudo = pkgs.writeShellApplication {
            name = "sops-nix-sudo";
            text = ''
              exec /usr/bin/sudo SOPS_AGE_KEY_FILE=/var/lib/sops-nix/key.txt ${pkgs.sops}/bin/sops "$@"
            '';
          };
          # The upstream fabro release ships aarch64-darwin and aarch64-linux
          # artifacts (overlays/fabro.nix). Provide it on both so the dev
          # shell can run `fabro validate` on the fabro Lima guest; the
          # x86_64 systems keep an evaluable shell without the CLI.
          fabroPackages =
            if builtins.elem system fabroSystems then
              [
                (pkgs.extend self.overlays.fabro).fabro
              ]
            else
              [ ];
        in
        {
          default = pkgs.mkShell {
            buildInputs =
              preCommitCheck.enabledPackages
              ++ fabroPackages
              ++ [
                pkgs.graphviz
                pkgs.jq
                pkgs.markdownlint-cli
                pkgs.nodejs
                # Run the git-hooks-generated config directly in this shell,
                # e.g. `nix develop -c prek run --all-files`, which is what CI
                # does. The shellHook above only symlinks the config for the
                # globally installed hooks.
                pkgs.prek
                pkgs.shellcheck
                pkgs.shfmt
                # Available in-shell so operators can decrypt/edit secrets/*.yaml
                # with the root-owned sops-nix age key. The wrapper invokes the
                # pinned sops binary under sudo with SOPS_AGE_KEY_FILE set; see
                # secrets/README.md for the operator runbook.
                sopsNixSudo
              ];

            # Symlink .pre-commit-config.yaml for the global prek hook to find.
            # We do NOT run prek install — hooks are installed globally via
            # home-manager's git-hooks.nix module.
            shellHook = ''
              GIT_WC=$(${pkgs.git}/bin/git rev-parse --show-toplevel 2>/dev/null)
              if [ -n "$GIT_WC" ]; then
                config="${preCommitConfig}"
                if [ -e "$config" ]; then
                  if ! readlink "''${GIT_WC}/.pre-commit-config.yaml" >/dev/null 2>&1 \
                    || [ "$(readlink "''${GIT_WC}/.pre-commit-config.yaml")" != "$config" ]; then
                    [ -L "''${GIT_WC}/.pre-commit-config.yaml" ] && unlink "''${GIT_WC}/.pre-commit-config.yaml"
                    ln -s "$config" "''${GIT_WC}/.pre-commit-config.yaml"
                  fi
                fi
              fi
            '';
          };
        }
      );

      overlays = import ./overlays { inherit inputs; };

      # Host configurations. `Brandons-MacBook-Pro` runs nix-darwin; the
      # fabro host is the NixOS guest of its Lima VM (branch: other top-level
      # configurations would go here for e.g. a physical fabro box).
      #
      # fabro-vm uses the flake's nixpkgs, the stationary `nixpkgs-image`
      # kernel pin, and nixos-lima's guest module.
      # aarch64-linux only: the VZ driver requires a native-architecture
      # guest and the Lima hosts here run Apple Silicon. Evaluable anywhere;
      # building packages.aarch64-linux.fabro-vm-image needs a Linux
      # builder. The fabro overlay applies so the guest gets the same
      # release-binary package the mac had.
      nixosConfigurations.fabro-vm = inputs.nixpkgs.lib.nixosSystem {
        system = "aarch64-linux";
        modules = [
          inputs.nixos-lima.nixosModules.lima
          # Encrypted store wiring: configurations/fabro-vm declares
          # `sops.secrets` from secrets/fabro.fabro.yaml (guest owns the
          # `&host_fabro` recipient; private key at
          # /var/lib/sops-nix/key.txt in the guest).
          inputs.sops-nix.nixosModules.default
          {
            # The guest needs the repo's custom packages (opencode-pinned,
            # cc-sdd-skills, gh-stack's vendored deps) and the
            # nixpkgs-unstable re-exports on top of the fabro overlay; all
            # three are lazy, so nothing new is fetched unless referenced.
            # Mirrors the darwin host's overlay set. The nix-snapshotter
            # overlay supplies the guest's `pkgs.nix-snapshotter` (the
            # sandbox image builder), replacing nixpkgs' package whose
            # `buildImage` passthru is not wired up (see the input comment).
            nixpkgs.overlays = [
              outputs.overlays.fabro
              outputs.overlays.unstable-packages
              outputs.overlays.custom-packages
              inputs.nix-snapshotter.overlays.default
            ];
          }
          ./configurations/fabro-vm
        ];
        specialArgs = {
          inherit (inputs) rsync34;
          # Every locked flake input source, threaded through so the guest
          # can root the repository's input closure in its store for the
          # sandbox prewarm (configurations/fabro-vm/sandbox.nix).
          inherit flakeInputSources;
          # The pinned nix-snapshotter flake, threaded through so the guest
          # modules can reference its `buildImage`/archive derivations
          # without re-deriving them from nixpkgs (configurations/fabro-vm
          # imports its overlay above).
          nixSnapshotter = inputs.nix-snapshotter;
          # Stationary kernel: imported (overlays-free) from the nixpkgs rev
          # the booted release image was built from, so the eval's kernel drv
          # hash equals the one baked into the image. See the boot comment in
          # configurations/fabro-vm/default.nix.
          imageNixpkgs = import inputs.nixpkgs-image { system = "aarch64-linux"; };
          # Lima virtiofs mount tags, computed by the HOST's lima-vm module
          # from its declared mounts (see {option}`_mountTags`). The guest's
          # fileSystems entry for /var/lib/fabro needs the same tag Lima
          # assigns at share time, or the declared mount stops matching the
          # share when lima-init re-derives its fstab block. Host config
          # reference is lazy; the darwin eval does not depend on this guest.
          limaVirtiofsTags =
            self.darwinConfigurations."Brandons-MacBook-Pro".config.home-manager.users."brandonmcnama".virtualisation.limaVM._mountTags;
        };
      };

      nixosConfigurations.linux-builder = inputs.nixpkgs.lib.nixosSystem {
        system = "aarch64-linux";
        modules = [
          # This builder does not import the common overlay chain; apply the
          # Tailscale pin directly (overlays/tailscale.nix).
          { nixpkgs.overlays = [ outputs.overlays.tailscale ]; }
          # Preserve Lima's guest initialization and guest-agent services when
          # this system replaces the base nixos-lima image configuration.
          inputs.nixos-lima.nixosModules.lima
          inputs.sops-nix.nixosModules.default
          ./configurations/linux-builder
        ];
      };

      # qcow-efi boot image for the fabro Lima VM guest (`system.build.qcow-efi`
      # on nixosConfigurations.fabro-vm), the same format nixos-lima builds its
      # release images with. The personal host boots the pinned upstream
      # RELEASE image by default (home-manager/common/lima-vm.nix `image`
      # default); switch that module's `image.location` to this output's
      # `nixos.qcow2` store path (digest null) once the image can be built.
      packages.aarch64-linux.fabro-vm-image =
        self.nixosConfigurations.fabro-vm.config.system.build.qcow-efi;

      # Sandbox image artifacts for the fabro-vm guest (spec
      # nix-built-container-for-default-fabro-environmen, task 7.4;
      # requirements 2.6, 6.3). Bound to the guest's own derivations so the
      # flake exposes exactly what the guest loads and runs:
      #   - fabro-sandbox-image: the pinned nix-snapshotter OCI archive
      #     (fabro.sandboxImage.archive); aarch64-linux, built on the guest.
      #   - fabro-sandbox-image-digest: the manifest-digest text file
      #     (fabro.sandboxImage.digest) that identifies the archive contents.
      #   - fabro-sandbox-smoke: the runtime smoke check, resolved through the
      #     same script module (same guest pkgs + image name) the guest
      #     installs into environment.systemPackages, so both bind to one
      #     derivation.
      packages.aarch64-linux.fabro-sandbox-image =
        self.nixosConfigurations.fabro-vm.config.fabro.sandboxImage.archive;

      packages.aarch64-linux.fabro-sandbox-image-digest =
        self.nixosConfigurations.fabro-vm.config.fabro.sandboxImage.digest;

      packages.aarch64-linux.fabro-sandbox-smoke =
        let
          vm = self.nixosConfigurations.fabro-vm;
        in
        import ./scripts/fabro-sandbox-smoke.nix {
          inherit (vm) pkgs;
          inherit (vm.config.fabro.sandboxImage) name;
        };

      # Operator-facing end-to-end verification harness (spec
      # nix-built-container-for-default-fabro-environmen, task 7.5; Requirements
      # 2.1, 3.1, 4.2, 6.3, 6.4). Bound to the guest's own archive, digest, and
      # smoke derivations, so `nix run .#fabro-sandbox-verify -- all` on the
      # guest rebuilds the exact image the loader loaded, confirms the persisted
      # `default` environment references its digest, and runs the smoke check.
      packages.aarch64-linux.fabro-sandbox-verify =
        let
          vm = self.nixosConfigurations.fabro-vm;
          cfg = vm.config.fabro.sandboxImage;
        in
        vm.pkgs.callPackage ./scripts/fabro-sandbox-verify.nix {
          inherit (cfg) name archive digest;
          smoke = import ./scripts/fabro-sandbox-smoke.nix {
            inherit (vm) pkgs;
            inherit (cfg) name;
          };
        };

      # kiro-spec Linux build (spec rust-based-cli-for-interacting-with-kiro-
      # specs, task 9.4; requirements 11.6; design "Testing Strategy →
      # Packaging and Nix Checks"). Bound to the guest's overlay package so
      # `nix build .#packages.aarch64-linux.kiro-spec` builds the Linux binary
      # (and runs its `doCheck` cargo tests) without a `checks` entry; the
      # design gates the flake checks to the darwin systems.
      packages.aarch64-linux.kiro-spec = self.nixosConfigurations.fabro-vm.pkgs.kiro-spec;

      # Per-app Fly deployment runtime (spec nix-module-for-fly-io-app).
      # `lib.mkFlyApps` wraps this package as one `deploy-<app>` flake app per
      # declared app; the wrapper fixes the selected app specification while
      # this package reads the runtime `FLY_API_TOKEN` and orchestrates the
      # publisher and reconciler. The Fly area owns the runtime; root re-exports
      # the package so the app generator and downstream consumers keep their
      # existing selector. The pinned nix-snapshotter overlay supplies the
      # publisher's `nix2container`; no token is part of the derivation.
      packages.aarch64-linux.fly-app-deploy = inputs.area-fly.packages.aarch64-linux.fly-app-deploy;

      darwinConfigurations = {
        "Brandons-MacBook-Pro" = inputs.darwin.lib.darwinSystem {
          specialArgs = {
            inherit inputs outputs;
            username = "brandonmcnama";
          };

          modules = [
            ./configurations/personal
          ];
        };

        "mac-builder" = inputs.darwin.lib.darwinSystem {
          specialArgs = {
            inherit inputs outputs;
            username = "nix-builder";
          };

          modules = [
            # mac-builder does not import configurations/common-darwin, so
            # apply the Tailscale pin directly (overlays/tailscale.nix).
            { nixpkgs.overlays = [ outputs.overlays.tailscale ]; }
            ./configurations/mac-builder
          ];
        };
      };
    };
}
