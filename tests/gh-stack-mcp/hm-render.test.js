'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const childProcess = require('node:child_process');
const path = require('node:path');

const repoRoot = path.resolve(__dirname, '../..');
const NIX_COMMAND_TIMEOUT_MS = 600_000;
const HOSTS = Object.freeze({
  personal: 'Brandons-MacBook-Pro',
});

function nixEvalJson(expr) {
  return JSON.parse(childProcess.execFileSync(
    'nix',
    ['eval', '--json', '--impure', '--expr', expr],
    {
      cwd: repoRoot,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'pipe'],
      timeout: NIX_COMMAND_TIMEOUT_MS,
    },
  ));
}

function hostRenderExpr() {
  return `
    let
      flake = builtins.getFlake (toString ${repoRoot});
      summarize = host:
        let
          config = flake.darwinConfigurations.\${host}.config.home-manager.users.brandonmcnama;
          ghStackSource = config.home.mcp.extraServers.gh-stack-mcp or { };
          ghStackSourceCommand = builtins.unsafeDiscardStringContext (ghStackSource.command or "");
          ghStackExtensionPackages = builtins.filter
            (extension: (extension.pname or "") == "gh-stack")
            config.programs.gh.extensions;
          ghStackWrapperContents = if ghStackSource ? command
            then builtins.readFile ghStackSource.command
            else "";
        in
        {
          sourceCommand = ghStackSourceCommand;
          sourcePackagePath = if ghStackSource ? command
            then builtins.dirOf (builtins.dirOf ghStackSourceCommand)
            else "";
          ghStackExtensions = map (extension: {
            pname = extension.pname or null;
            version = extension.version or null;
            storePath = builtins.unsafeDiscardStringContext (toString extension);
          }) ghStackExtensionPackages;
          ghStackWrapperScript = ghStackWrapperContents;
        };
    in
    {
      personal = summarize "${HOSTS.personal}";
    }
  `;
}

function assertGhStackExtension(host, hostKey) {
  assert.equal(
    host.ghStackExtensions.length,
    1,
    `${hostKey} installs exactly one gh-stack GitHub CLI extension`,
  );
  const [extension] = host.ghStackExtensions;
  assert.equal(extension.pname, 'gh-stack', `${hostKey} extension is gh-stack`);
  assert.equal(extension.version, '0.1.1', `${hostKey} pins gh-stack at v0.1.1`);

  const wrapperExtensionAssignments = [
    ...host.ghStackWrapperScript.matchAll(
      /^[ \t]*export[ \t]+GH_STACK_MCP_EXTENSION_PATH=(?:"([^"\r\n]+)"|'([^'\r\n]+)'|([^;\s\r\n]+))[ \t]*;?[ \t]*\r?$/gm,
    ),
  ];
  assert.equal(
    wrapperExtensionAssignments.length,
    1,
    `${hostKey} wrapper sets GH_STACK_MCP_EXTENSION_PATH exactly once`,
  );
  const [, doubleQuotedPath, singleQuotedPath, unquotedPath] = wrapperExtensionAssignments[0];
  assert.equal(
    doubleQuotedPath ?? singleQuotedPath ?? unquotedPath,
    `${extension.storePath}/bin/gh-stack`,
    `${hostKey} wrapper uses the installed gh-stack derivation at ${extension.storePath}`,
  );
}

test('personal host renders one packaged gh-stack-mcp stdio upstream through mcpproxy', () => {
  const rendered = nixEvalJson(hostRenderExpr());

  assert.equal(
    rendered.personal.sourceCommand,
    `${rendered.personal.sourcePackagePath}/bin/gh-stack-mcp`,
    'personal source command points at the packaged executable',
  );
  assert.match(
    rendered.personal.sourcePackagePath,
    /\/[^/]*gh-stack-mcp-0\.1\.0$/,
    'personal uses the packaged 0.1.0 output',
  );
  assertGhStackExtension(rendered.personal, 'personal');
});
