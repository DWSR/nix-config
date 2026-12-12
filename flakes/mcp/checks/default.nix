# MCP area checks: the offline Git and Stack runtime suites. The package
# surface, module render, and SOPS-bridge Nix cases were ported to the focused
# `nixtest-packages`, `nixtest-module-render`, and `nixtest-sops-bridge` checks.
{
  pkgs,
  system,
}:
let
  inherit (pkgs) lib;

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
{
  inherit (pkgs) github-mcp-server;
}
// gitMcpFixture
// ghStackMcpFixture
