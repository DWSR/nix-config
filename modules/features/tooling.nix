{
  inputs,
  self,
  ...
}:
let
  inherit (inputs) nixpkgs;
  systems = [
    "aarch64-darwin"
    "aarch64-linux"
  ];
  fabroSystems = [
    "aarch64-darwin"
    "aarch64-linux"
  ];
  forAllSystems = nixpkgs.lib.genAttrs systems;
  pkgsFor =
    system:
    import nixpkgs {
      inherit system;
      config.allowUnfree = true;
      overlays = [
        self.overlays.unstable-packages
        self.overlays.custom-packages
      ];
    };
  appsPkgsFor =
    system:
    import nixpkgs {
      inherit system;
      config.allowUnfree = true;
      overlays = [ self.overlays.custom-packages ];
    };
  treefmtEval = forAllSystems (
    system:
    inputs.treefmt-nix.lib.evalModule nixpkgs.legacyPackages.${system} {
      projectRootFile = "flake.nix";
      programs.nixfmt.enable = true;
    }
  );
in
{
  config.repo.exports.tooling = {
    formatter = forAllSystems (system: treefmtEval.${system}.config.build.wrapper);

    overlays = import ../../overlays { inherit inputs; };

    devShells = forAllSystems (
      system:
      import ../../flake/dev.nix {
        inherit system fabroSystems;
        pkgs = nixpkgs.legacyPackages.${system};
        checks = self.checks.${system};
        fabroOverlay = self.overlays.fabro;
      }
    );

    apps = forAllSystems (
      system:
      let
        pkgs = appsPkgsFor system;
        rootNixtest = import ../../checks/lib/nixtest-root.nix {
          inherit pkgs;
          adapter = inputs.area-nixtest-support.lib.adapter {
            inherit pkgs;
            inherit (inputs) nixtest;
          };
          companionPackage = inputs.area-nixtest-support.packages.${system}.nixtest-companion;
          inherit (import ../../tests/nixtest-migration/root/families.nix) cases companions;
        };
        rootLitellmCatalog = import ../../checks/lib/nixtest-root-litellm-catalog.nix {
          inherit pkgs;
        };
        rootLitellmService = import ../../checks/lib/nixtest-root-litellm-service.nix {
          inherit pkgs;
        };
        rootGitMcpSigning = import ../../checks/lib/nixtest-root-git-mcp-signing.nix {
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
        sync-sops-nix-from-1password = {
          type = "app";
          program = "${
            self.packages.${system}.sync-sops-nix-from-1password
          }/bin/sync-sops-nix-from-1password";
        };
      }
    );

    packages = forAllSystems (system: {
      nix-config =
        (import ../../flake/test-cli/default.nix { pkgs = nixpkgs.legacyPackages.${system}; }).package;
      sync-sops-nix-from-1password = import ../../scripts/sync-sops-nix-from-1password/package.nix {
        pkgs = import nixpkgs {
          inherit system;
          config.allowUnfree = true;
        };
      };
    });

    checks = forAllSystems (
      system:
      let
        pkgs = pkgsFor system;
        repoChecks = import ../../checks/repo.nix {
          inherit pkgs system self;
          src = ../..;
          fabroSrc = ../../.fabro;
          treefmtEval = treefmtEval.${system};
          gitHooks = inputs.git-hooks;
          fabroOverlay = self.overlays.fabro;
          inherit (inputs) nixtest;
        };
        sysupdateRsyncIngressHostWiring = import ../../checks/integration/sysupdate-rsync-ingress.nix {
          inherit pkgs;
          inherit (self) nixosConfigurations;
        };
      in
      repoChecks
      // {
        sync-sops-nix-from-1password = self.packages.${system}.sync-sops-nix-from-1password;
        no-direct-sops-unit-paths = import ../../checks/integration/systemd-credentials {
          inherit pkgs nixpkgs;
          inherit (pkgs) lib;
          inherit (self) nixosConfigurations;
          sopsModule = inputs.sops-nix.nixosModules.default;
        };
        sops-single-file-per-config = import ../../checks/integration/sops-single-file-per-config.nix {
          inherit pkgs self;
          inherit (pkgs) lib;
        };
        sops-store-closure = import ../../checks/integration/sops-store-closure.nix {
          inherit pkgs self;
          inherit (pkgs) lib;
        };
      }
      // {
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
            cli = import ../../flake/test-cli/default.nix {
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
              nix-config flake-scope validate --root ${../..} --checks ${checks} --dag ${dag} --policy ${../..}/.github/ci-area-policy.json --output "$out"
            '';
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
                overlays = builtins.attrNames self.overlays;
                lib = builtins.attrNames self.lib;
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
                stockLock = (builtins.fromJSON (builtins.readFile ../../flake.lock)).nodes.nix-stock.locked;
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
              compat = ../../flake/compat.nix;
              composition = ../../modules/publish.nix;
              modules = ../../modules;
              rootFlake = ../../flake.nix;
            }
            ''
              cp -R ${../../tests/flake-layout} tests
              chmod -R u+w tests
              export PYTHONDONTWRITEBYTECODE=1
              python3 tests/baseline.test.py
              python3 tests/registry_isolation.test.py
              python3 tests/compat.test.py \
                --nix ${pkgs.nix}/bin/nix \
                --compat "$compat" \
                --flake "$composition" \
                --modules "$modules" \
                --root-flake "$rootFlake"
              python3 tests/baseline_check.py check \
                --baseline tests/baseline.json \
                --inventory "$inventory" \
                --output "$out"
            '';
        sysupdate-rsync-ingress-host-wiring = sysupdateRsyncIngressHostWiring;
      }
    );
  };
  config.repo.features.tooling = {
    darwin = { };
    nixos = { };
    home = { };
  };

}
