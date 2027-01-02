{
  inputs,
  self,
  ...
}:
let
  inherit (inputs) nixpkgs;
  compat = import ../../flake/compat.nix;
  systems = [
    "aarch64-darwin"
    "aarch64-linux"
  ];
  darwinSystems = [
    "aarch64-darwin"
  ];
  forAllSystems = nixpkgs.lib.genAttrs systems;
  inherit (nixpkgs) lib;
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
in
{
  config.repo.exports.agents = {
    apps = forAllSystems (
      system:
      let
        mcpPackages = inputs.area-mcp.packages.${system};
      in
      {
        mcp-verify-secrets = {
          type = "app";
          program = "${mcpPackages.mcp-verify-secrets}/bin/mcp-verify-secrets";
        };
        git-mcp-secure-enclave-acceptance = {
          type = "app";
          program = "${mcpPackages.git-mcp-secure-enclave-acceptance}/bin/git-mcp-secure-enclave-acceptance";
        };
      }
    );

    checks = forAllSystems (
      system:
      let
        pkgs = pkgsFor system;
        agentMemoryPackage = pkgs.agentmemory;
        rootGitMcpSigningIntegration = import ../../checks/integration/root-git-mcp-signing.nix {
          inherit pkgs;
          inherit (inputs) nixtest;
        };
        rootAgentMemoryMatrixIntegration = import ../../checks/integration/root-agentmemory-matrix.nix {
          inherit pkgs;
          inherit (inputs) nixtest;
        };
        rootPiIntegration = import ../../checks/integration/root-pi.nix {
          inherit pkgs;
          inherit (inputs) nixtest;
        };
        rootGhStackIntegration = import ../../checks/integration/root-gh-stack.nix {
          inherit pkgs;
          inherit (inputs) nixtest;
        };
        rootGrepAppIntegration = import ../../checks/integration/root-grep-app.nix {
          inherit pkgs;
          inherit (inputs) nixtest;
        };
        rootAstGrepIntegration = import ../../checks/integration/root-ast-grep.nix {
          inherit pkgs;
          inherit (inputs) nixtest;
        };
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
              cp -R ${../..} source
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
            }
            ''
              export HOME=$(mktemp -d)
              export NIX_CONFIG="experimental-features = nix-command flakes"
              cp -R ${../..} source
              chmod -R u+w source
              cd source
              node --test tests/ast-grep-mcp/hm-render.test.js
              touch $out
            '';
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
              src = ../..;
            };
        };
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
                cp -R ${../..} source
                chmod -R u+w source
                mkdir -p source/flakes/mcp/pkgs/gh-stack-mcp/vendor
                cp -R "$goModules"/. source/flakes/mcp/pkgs/gh-stack-mcp/vendor/
                chmod -R u+w source/flakes/mcp/pkgs/gh-stack-mcp/vendor
                (
                  cd source/flakes/mcp/pkgs/gh-stack-mcp
                  go test -mod=vendor ./...
                )
                cd source
                node --test \
                  tests/gh-stack-mcp/hm-render.test.js \
                  flakes/mcp/tests/gh-stack-mcp/proxy-contract.test.js \
                  tests/gh-stack-mcp/runbook.test.js
                touch "$out"
              '';
        };
      in
      {
        inherit grep-app-mcp ast-grep-mcp;
      }
      // agentMemoryChecks
      // ghStackMcpChecks
      // (lib.optionalAttrs (system == "aarch64-darwin") {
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
      })
      // (lib.optionalAttrs (system == "aarch64-darwin") {
        nixtest-root-gh-stack =
          let
            personalHost = self.darwinConfigurations."Brandons-MacBook-Pro";
          in
          rootGhStackIntegration {
            personal = personalHost.config.home-manager.users.brandonmcnama;
            src = ../..;
          };
      })
      // {
        nixtest-root-grep-app =
          let
            personalHost = self.darwinConfigurations."Brandons-MacBook-Pro";
          in
          rootGrepAppIntegration {
            personal = personalHost.config.home-manager.users.brandonmcnama;
          };
        nixtest-root-ast-grep =
          let
            personalHost = self.darwinConfigurations."Brandons-MacBook-Pro";
          in
          rootAstGrepIntegration {
            personal = personalHost.config.home-manager.users.brandonmcnama;
            astGrepPackage = pkgs.ast-grep-mcp;
            src = ../..;
          };
      }
      // (compat.reExport {
        origin = "mcp";
        names = [ "github-mcp-server" ];
        source = inputs.area-mcp.checks.${system};
      })
      // (lib.optionalAttrs (builtins.elem system darwinSystems) {
        nixtest-root-git-mcp-signing =
          let
            personalHost = self.darwinConfigurations."Brandons-MacBook-Pro";
          in
          rootGitMcpSigningIntegration {
            personal = personalHost.config.home-manager.users.brandonmcnama;
            withSigningFixture =
              {
                case,
                sshPublicKey ? null,
              }:
              (personalHost.extendModules {
                modules = [
                  (import ../../tests/nixtest-migration/root/fixtures/git-mcp-signing/declaration.nix {
                    inherit case sshPublicKey;
                  })
                ];
              }).config.home-manager.users.brandonmcnama;
          };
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
                (import ../../flakes/mcp/tests/git-mcp/fixture-env.nix { inherit pkgs; }).environment;
            }
            ''
              export HOME=$(mktemp -d)
              export NIX_CONFIG="experimental-features = nix-command flakes"
              export GIT_MCP_CHECK_RUNTIME=1
              cp -R ${../..} source
              chmod -R u+w source
              cd source
              go -C flakes/mcp/scripts/git-mcp-secure-enclave-signer test ./...
              go -C flakes/mcp/tests/git-mcp/fixtures test ./...
              # The signer suite owns a fixed real-time worker deadline, so
              # run each contract suite in a fresh Node process.
              node --test flakes/mcp/tests/git-mcp/fixtures/signing-tools.test.js
              node --test flakes/mcp/tests/git-mcp/signer-adapter.test.js
              node --test tests/git-mcp/hm-render.test.js
              node --test flakes/mcp/tests/git-mcp/admin-contract.test.js
              node --test flakes/mcp/tests/git-mcp/upstream-isolation.test.js
              node --test flakes/mcp/tests/git-mcp/acceptance-client.test.js
              touch $out
            '';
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
              cp -R ${../../.kiro}/. "$root/.kiro/"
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
      })
    );
  };

  config.repo.features.agents = {
    darwin."Brandons-MacBook-Pro" = {
      imports = [
        inputs.area-mcp.darwinModules.mcp-sops-bridge
      ];
    };

    home."Brandons-MacBook-Pro" =
      { config, ... }:
      {
        imports = [
          inputs.area-agentmemory.homeManagerModules.agentmemory
          inputs.area-sdd.homeManagerModules.cc-sdd
          inputs.area-sdd.homeManagerModules.kiro-spec
          inputs.area-pi.homeManagerModules.pi
          inputs.area-mcp.homeManagerModules.mcp
          ../../home-manager/common/fly-skill.nix
        ];

        programs.cc-sdd.enable = true;

        programs.agentmemory = {
          enable = true;
          dataDir = "${config.xdg.dataHome}/agentmemory";
          runtimeDir = "${config.home.homeDirectory}/.agentmemory";
          logDir = "${config.home.homeDirectory}/Library/Logs/agentmemory";
          bearerReference = "agentmemory-bearer";
        };
      };
  };
}
