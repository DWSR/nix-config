# Prebuilt fixture environment for the offline Git MCP suites. The area and
# root checks build every package here, then pass the resulting paths to the
# Node tests. The tests must not invoke `nix build` (or a writable `nix eval`)
# themselves: the area derivation runs without a daemon or build user.
{ pkgs }:
let
  inherit (pkgs) lib;

  fixture = import ./fixtures/signing-tools.nix { inherit pkgs; };

  signer = pkgs.callPackage ../../scripts/git-mcp-secure-enclave-signer.nix fixture.nativeToolArgs;
  admin = pkgs.callPackage ../../scripts/git-mcp-secure-enclave-admin.nix fixture.nativeToolArgs;

  defaultAdmin = pkgs.callPackage ../../scripts/git-mcp-secure-enclave-admin.nix { };
  acceptance = pkgs.callPackage ../../scripts/git-mcp-secure-enclave-acceptance.nix {
    adminPackage = defaultAdmin;
  };

  probeSignerPackage =
    { nativeToolPaths, ... }:
    pkgs.writeShellApplication {
      name = "fixture-signer-probe";
      text = ''
        printf '%s\n' ${builtins.toJSON nativeToolPaths.scAuth}
        printf '%s\n' ${builtins.toJSON nativeToolPaths.provider}
        printf '%s\n' ${builtins.toJSON nativeToolPaths.sshKeygen}
      '';
    };

  probeAdminPackage =
    { nativeToolPaths, ... }:
    pkgs.writeShellApplication {
      name = "fixture-admin-probe";
      text = ''
        printf '%s\n' ${builtins.toJSON nativeToolPaths.scAuth}
        printf '%s\n' ${builtins.toJSON nativeToolPaths.provider}
        printf '%s\n' ${builtins.toJSON nativeToolPaths.sshKeygen}
      '';
    };

  probeFixture = import ./fixtures/signing-tools.nix {
    inherit pkgs;
    signerPackage = probeSignerPackage;
    adminPackage = probeAdminPackage;
  };

  adminWithOverrides =
    overrides:
    pkgs.callPackage ../../scripts/git-mcp-secure-enclave-admin.nix (
      fixture.nativeToolArgs // overrides
    );

  renameFailureCoreutils = pkgs.runCommand "git-mcp-admin-failing-mv-coreutils" { } ''
    mkdir -p $out/bin
    cp -R ${pkgs.coreutils}/bin/. $out/bin/
    rm -f $out/bin/mv
    cat > $out/bin/mv <<'EOF'
    #!/bin/sh
    counter="$GIT_MCP_SIGNING_FIXTURE_ROOT/mv-count"
    fail_at="''${GIT_MCP_SIGNING_FAIL_MV_AT:-2}"
    fail_once="''${GIT_MCP_SIGNING_FAIL_MV_ONCE:-0}"
    count=0
    if [ -r "$counter" ]; then
      count="$(cat "$counter")"
    fi
    count=$((count + 1))
    printf '%s\n' "$count" > "$counter"
    if [ "$count" -eq "$fail_at" ] || { [ "$fail_once" != 1 ] && [ "$count" -gt "$fail_at" ]; }; then
      printf '%s\n' 'fixture forced mv failure' >&2
      exit 75
    fi
    exec ${pkgs.coreutils}/bin/mv "$@"
    EOF
    chmod +x $out/bin/mv
  '';

  acceptanceFailureCoreutils = pkgs.runCommand "git-mcp-admin-acceptance-failing-mv-coreutils" { } ''
    mkdir -p $out/bin
    cp -R ${pkgs.coreutils}/bin/. $out/bin/
    rm -f $out/bin/mv
    cat > $out/bin/mv <<'EOF'
    #!/bin/sh
    printf '%s\n' 'fixture forced acceptance mv failure' >&2
    exit 75
    EOF
    chmod +x $out/bin/mv
  '';

  acceptanceFixture = pkgs.callPackage ../../scripts/git-mcp-secure-enclave-acceptance.nix {
    adminPackage = pkgs.writeShellApplication {
      name = "git-mcp-secure-enclave-admin";
      text = ''
        exit 0;
      '';
    };
    curl = pkgs.writeShellApplication {
      name = "curl";
      text = ''
        printf '%s\n' '{"status":"ok"}';
      '';
    };
    git = pkgs.writeShellApplication {
      name = "git";
      runtimeInputs = [
        pkgs.coreutils
        pkgs.gnugrep
      ];
      text = ''
        repo="";
        if [[ "''${1:-}" == "-C" ]]; then
          repo="$2";
          shift 2;
        fi
        case "''${1:-}" in
          rev-parse)
            if [[ "''${2:-}" == "--show-toplevel" ]]; then
              printf '%s\n' "$repo";
            elif [[ "''${2:-}" == "HEAD" ]]; then
              [[ -f "$repo/.fake-commit-count" ]] || exit 1;
              printf '%040d\n' "$(<"$repo/.fake-commit-count")";
            fi
            ;;
          config)
            case "''${3:-}" in
              user.name) printf '%s\n' 'Fixture Operator' ;;
              user.email) printf '%s\n' 'fixture@example.test' ;;
            esac
            ;;
          diff-tree)
            printf '%s\n' '.git-mcp-secure-enclave-acceptance/unlocked.txt';
            ;;
          verify-commit)
            allowed_signers="";
            for argument in "$@"; do
              case "$argument" in
                gpg.ssh.allowedSignersFile=*) allowed_signers="''${argument#gpg.ssh.allowedSignersFile=}" ;;
              esac
            done
            grep -Fx 'git-mcp-test-host namespaces="git" sk-ecdsa-sha2-nistp256@openssh.com AAAAtest' "$allowed_signers" >/dev/null \
              || exit 1
            printf '%s\n' 'Good "git" signature for git-mcp-test-host with ED25519 key SHA256:test-fingerprint';
            ;;
          show)
            if [[ " $* " == *'%cI'* ]]; then
              printf '%s\n' '2026-09-14T12:00:00+00:00';
            else
              printf '%s\n' 'Fixture Operator <fixture@example.test>';
            fi
            ;;
          *)
            ;;
        esac
      '';
    };
    mcpproxy-go = pkgs.writeShellApplication {
      name = "mcpproxy";
      runtimeInputs = [ pkgs.jq ];
      text = ''
        invocation=" $* ";
        [[ "$invocation" == *" --data-dir "* ]] \
          || { printf '%s\n' 'missing mcpproxy data-dir' >&2; exit 2; }
        [[ "$invocation" == *" call tool-write --config $HOME/.mcpproxy/runtime-config/mcp_config.json "* ]] \
          || { printf '%s\n' 'missing mcpproxy runtime config' >&2; exit 2; }
        [[ "$invocation" == *" --tool-name=git-mcp:git_commit "* ]] \
          || { printf '%s\n' 'missing git-mcp commit tool' >&2; exit 2; }
        [[ "$invocation" == *" --timeout=75s "* ]] \
          || { printf '%s\n' 'missing mcpproxy timeout' >&2; exit 2; }
        json_args="";
        for argument in "$@"; do
          case "$argument" in
            --json_args=*) json_args="''${argument#--json_args=}" ;;
          esac
        done
        jq -e '.path and .message and (.filesToStage | length == 1)' <<< "$json_args" >/dev/null
        repo="$(jq -r .path <<< "$json_args")";
        count_file="$repo/.fake-commit-count";
        count=0;
        if [[ -f "$count_file" ]]; then count="$(<"$count_file")"; fi
        printf '%s\n' "$((count + 1))" > "$count_file";
        printf '%s\n' '{}';
      '';
    };
  };

  summary = pkgs.writeText "git-mcp-fixture-summary.json" (
    builtins.toJSON {
      inherit (fixture)
        agentTrapExecutable
        interceptorPaths
        nativeToolPaths
        scenarios
        ;
      nativeToolNames = lib.mapAttrs (_: package: package.name) fixture.nativeTools;
    }
    + "\n"
  );

  environment = pkgs.writeText "git-mcp-fixture-environment.json" (
    builtins.toJSON {
      fixtureSummary = "${summary}";
      fixtureBundle = "${fixture.packages}";
      probeFixtureBundle = "${probeFixture.packages}";
      signer = "${signer}";
      admin = "${admin}";
      defaultAdmin = "${defaultAdmin}";
      adminRenameFailure = "${adminWithOverrides { coreutils = renameFailureCoreutils; }}";
      adminAcceptanceFailure = "${adminWithOverrides { coreutils = acceptanceFailureCoreutils; }}";
      adminMissingProvider = "${adminWithOverrides {
        providerPath = "/nonexistent/git-mcp-admin-provider";
      }}";
      adminMissingScAuth = "${adminWithOverrides { scAuthPath = "/nonexistent/git-mcp-admin-sc-auth"; }}";
      adminMissingSshKeygen = "${adminWithOverrides {
        sshKeygenPath = "/nonexistent/git-mcp-admin-ssh-keygen";
      }}";
      acceptance = "${acceptance}";
      acceptanceFixture = "${acceptanceFixture}";
      gitMcpServer = "${pkgs.git-mcp-server}";
    }
    + "\n"
  );
in
{
  inherit environment summary;
}
