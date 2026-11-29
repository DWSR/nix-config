# MCP area checks: package-surface proof, neutral Home Manager render
# fixtures for the reusable module, and the offline Git/Stack suites.
{
  pkgs,
  home-manager,
  nix-darwin,
  sops-nix,
  system,
}:
let
  inherit (pkgs) lib;

  mcpOverlay = import ../pkgs/mcp-servers.nix;
  surface = mcpOverlay pkgs pkgs;

  expected = lib.mapAttrs (name: value: value // { pname = name; }) {
    ast-grep-mcp = {
      version = "0.1.0";
      mainProgram = "ast-grep-mcp";
    };
    chrome-devtools-mcp = {
      version = "1.7.0";
      mainProgram = "chrome-devtools-mcp";
    };
    buildkite-mcp-server = {
      version = "1.0.0";
      mainProgram = "buildkite-mcp-server";
    };
    gh-stack-mcp = {
      version = "0.1.0";
      mainProgram = "gh-stack-mcp";
    };
    github-mcp-server = {
      version = "1.11.0";
      mainProgram = "github-mcp-server";
    };
    slack-mcp-server = {
      version = "1.2.3";
      mainProgram = null;
    };
    grep-app-mcp = {
      version = "1.0.0";
      mainProgram = "grep-app-mcp";
    };
    git-mcp-server = {
      version = "2.15.1";
      mainProgram = "git-mcp-server";
    };
    fastmail-mcp = {
      version = "1.8.2";
      mainProgram = "fastmail-mcp";
    };
    mcp-server-time = {
      version = "2026.1.26";
      mainProgram = "mcp-server-time";
    };
    mcpproxy-go = {
      version = "0.67.0";
      mainProgram = "mcpproxy";
    };
    mcpproxy-purge-tool-calls = {
      version = "1";
      mainProgram = "mcpproxy-purge-tool-calls";
    };
    gcloud-mcp = {
      version = "0.5.3";
      mainProgram = "gcloud-mcp";
    };
    observability-mcp = {
      version = "0.2.3";
      mainProgram = "observability-mcp";
    };
    storage-mcp = {
      version = "0.3.3";
      mainProgram = "storage-mcp";
    };
  };

  names = builtins.attrNames expected;

  # nixpkgs-unstable dropped x86_64-darwin; gh-stack is the one moved package
  # that resolves through it, so its checks stay on the supported systems.
  hasGhStack = system != "x86_64-darwin";

  versionMismatches =
    name:
    lib.optional (!(surface ? ${name}) || (surface.${name}.version or null) != expected.${name}.version)
      "${name}: expected version ${expected.${name}.version}, got ${
        surface.${name}.version or "missing"
      }";
  pnameMismatches =
    name:
    lib.optional (
      !(surface ? ${name}) || (surface.${name}.pname or null) != expected.${name}.pname
    ) "${name}: expected pname ${expected.${name}.pname}";
  mainProgramMismatches =
    name:
    lib.optional
      (!(surface ? ${name}) || (surface.${name}.meta.mainProgram or null) != expected.${name}.mainProgram)
      "${name}: expected mainProgram ${toString expected.${name}.mainProgram}, got ${
        toString (surface.${name}.meta.mainProgram or null)
      }";
  problemNames = if hasGhStack then names else builtins.filter (name: name != "gh-stack-mcp") names;
  problems =
    lib.optional (builtins.attrNames surface != names)
      "surface mismatch: expected ${lib.concatStringsSep ", " names}; got ${lib.concatStringsSep ", " (builtins.attrNames surface)}"
    ++ lib.optional (
      surface ? obsidian-importer-deps
    ) "foreign dependency obsidian-importer-deps must stay out of the MCP overlay"
    ++ lib.optional (
      surface ? opencode-cost-diagnosis-deps
    ) "foreign dependency opencode-cost-diagnosis-deps must stay out of the MCP overlay"
    ++ lib.concatMap versionMismatches problemNames
    ++ lib.concatMap pnameMismatches problemNames
    ++ lib.concatMap mainProgramMismatches problemNames
    ++ lib.optional (
      hasGhStack && surface.gh-stack-mcp.meta.platforms != lib.platforms.darwin
    ) "gh-stack-mcp: expected the Darwin platform gate"
    ++ lib.optional (
      surface.git-mcp-server.meta.platforms != lib.platforms.unix
    ) "git-mcp-server: expected the unix platform gate"
    ++ lib.optional (
      surface.mcp-server-time.meta.platforms != lib.platforms.unix
    ) "mcp-server-time: expected the unix platform gate";

  render = import ../tests/mcp-render.nix {
    inherit pkgs home-manager;
    isDarwin = pkgs.stdenv.hostPlatform.isDarwin;
  };

  sopsBridgeFixture = lib.optionalAttrs pkgs.stdenv.hostPlatform.isDarwin {
    mcp-sops-bridge-fixture = import ../tests/mcp-sops-bridge.nix {
      inherit
        pkgs
        lib
        system
        nix-darwin
        sops-nix
        ;
    };
  };

  servers = builtins.listToAttrs (
    map (server: {
      inherit (server) name;
      value = server;
    }) render.rendered.mcpServers
  );

  baseServerNames = [
    "github"
    "time"
    "instances-mcp"
    "git-mcp"
  ];
  missingBaseServers = builtins.filter (name: !(servers ? ${name})) baseServerNames;

  expectedCommands = {
    grep-app = "grep-app-mcp-([^/]+)/bin/grep-app-mcp";
    ast-grep = "ast-grep-mcp-([^/]+)/bin/ast-grep-mcp";
  };

  serverProblems = lib.concatMap (
    name:
    let
      server = servers.${name} or null;
    in
    lib.optional (server == null) "${name}: rendered server is missing"
    ++ lib.optionals (server != null) (
      lib.optional (server.protocol != "stdio") "${name}: expected stdio protocol"
      ++ lib.optional (!server.enabled) "${name}: expected enabled"
      ++ lib.optional (server.quarantined or true) "${name}: expected not quarantined"
      ++ lib.optional ((server.args or [ ]) != [ ]) "${name}: expected no args"
      ++ lib.optional (
        builtins.match ".*${expectedCommands.${name}}" (server.command or "") == null
      ) "${name}: command does not point at the area package binary"
    )
  ) (builtins.attrNames expectedCommands);

  renderProblems =
    lib.optional (
      missingBaseServers != [ ]
    ) "missing base servers: ${lib.concatStringsSep ", " missingBaseServers}"
    ++ serverProblems;

  renderedConfigText = builtins.toJSON render.rendered;

  mkRenderCheck =
    name:
    pkgs.runCommand "${name}-${system}"
      {
        config = builtins.unsafeDiscardStringContext renderedConfigText;
        nativeBuildInputs = [ pkgs.jq ];
        grepAppCommand = builtins.unsafeDiscardStringContext servers.grep-app.command;
        astGrepCommand = builtins.unsafeDiscardStringContext servers.ast-grep.command;
        expectedBaseServers = lib.concatStringsSep " " baseServerNames;
      }
      ''
        printf '%s' "$config" | jq -e --arg grepApp "$grepAppCommand" --arg astGrep "$astGrepCommand" '
          def server($name): first(.mcpServers[] | select(.name == $name));
          (server("grep-app") | .protocol == "stdio" and .enabled == true and .quarantined == false
            and (.args == []) and (.command == $grepApp))
          and (server("ast-grep") | .protocol == "stdio" and .enabled == true and .quarantined == false
            and (.args == []) and (.command == $astGrep))
          and (server("github") != null and server("time") != null
            and server("instances-mcp") != null and server("git-mcp") != null)
        ' >/dev/null
        touch $out
      '';

  gitMcpFixture = lib.optionalAttrs pkgs.stdenv.hostPlatform.isDarwin {
    git-mcp-fixture =
      pkgs.runCommand "git-mcp-fixture"
        {
          nativeBuildInputs = [
            pkgs.nodejs
            pkgs.go
            pkgs.stdenv.cc
            pkgs.apple-sdk
            pkgs.git
            pkgs.openssh
            pkgs.mcpproxy-go
            pkgs.coreutils
          ];
          GIT_MCP_CHECK_RUNTIME = "1";
          GIT_MCP_FIXTURE_ENV_FILE = (import ../tests/git-mcp/fixture-env.nix { inherit pkgs; }).environment;
        }
        ''
          export HOME=$(mktemp -d)
          cp -R ${../.} source
          chmod -R u+w source
          cd source
          go -C scripts/git-mcp-secure-enclave-signer test ./...
          go -C tests/git-mcp/fixtures test ./...
          # The signer suite owns a fixed real-time worker deadline, so run each
          # contract suite in a fresh Node process.
          node --test tests/git-mcp/fixtures/signing-tools.test.js
          node --test tests/git-mcp/signer-adapter.test.js
          node --test tests/git-mcp/admin-contract.test.js
          node --test tests/git-mcp/upstream-isolation.test.js
          node --test tests/git-mcp/acceptance-client.test.js
          touch $out
        '';
  };

  ghStackMcpFixture = lib.optionalAttrs (system == "aarch64-darwin") {
    gh-stack-mcp-fixture =
      pkgs.runCommand "gh-stack-mcp-fixture"
        {
          nativeBuildInputs = [
            pkgs.git
            pkgs.go_1_26
            pkgs.nodejs
            pkgs.gh-stack-mcp
            pkgs.mcpproxy-go
          ];
          goModules = pkgs.gh-stack-mcp.goModules;
          GH_STACK_MCP_PACKAGE_PATH = pkgs.gh-stack-mcp;
          MCPPROXY_PACKAGE_PATH = pkgs.mcpproxy-go;
        }
        ''
          export HOME="$(mktemp -d)"
          export GOPROXY=off
          export GOSUMDB=off
          export GOTOOLCHAIN=local
          cp -R ${../.} source
          chmod -R u+w source
          mkdir -p source/pkgs/gh-stack-mcp/vendor
          cp -R "$goModules"/. source/pkgs/gh-stack-mcp/vendor/
          chmod -R u+w source/pkgs/gh-stack-mcp/vendor
          (
            cd source/pkgs/gh-stack-mcp
            go test -mod=vendor ./...
          )
          cd source
          node --test tests/gh-stack-mcp/proxy-contract.test.js
          touch "$out"
        '';
  };
in
assert lib.assertMsg (problems == [ ]) ("mcp packages:\n" + lib.concatStringsSep "\n" problems);
assert lib.assertMsg (renderProblems == [ ]) (
  "mcp render fixture:\n" + lib.concatStringsSep "\n" renderProblems
);
{
  inherit (pkgs) github-mcp-server;

  mcp-packages = pkgs.runCommand "mcp-packages-${system}" { } ''
    test -n "${lib.concatStringsSep ":" problemNames}"
    touch $out
  '';

  grep-app-mcp-fixture = mkRenderCheck "grep-app-mcp-fixture";
  ast-grep-mcp-fixture = mkRenderCheck "ast-grep-mcp-fixture";
}
// gitMcpFixture
// ghStackMcpFixture
// sopsBridgeFixture
