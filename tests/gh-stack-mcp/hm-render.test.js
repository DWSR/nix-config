'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const childProcess = require('node:child_process');
const fs = require('node:fs');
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

function hostRender() {
  const file = process.env.GH_STACK_MCP_HOST_RENDER_FILE;
  if (!file) return nixEvalJson(hostRenderExpr());
  const rendered = JSON.parse(fs.readFileSync(file, 'utf8'));
  for (const host of Object.values(rendered)) {
    host.ghStackWrapperScript = host.ghStackWrapperPath
      ? fs.readFileSync(host.ghStackWrapperPath, 'utf8')
      : '';
  }
  return rendered;
}

function assertGhStackExtension(host, hostKey) {
  assert.equal(
    host.ghStackExtensions.length,
    1,
    `${hostKey} installs exactly one gh-stack GitHub CLI extension`,
  );
  const [extension] = host.ghStackExtensions;
  assert.equal(extension.pname, 'gh-stack', `${hostKey} extension is gh-stack`);
  assert.match(
    host.ghStackWrapperScript,
    new RegExp(`${extension.storePath.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}/bin/gh-stack`),
    `${hostKey} wrapper uses the installed gh-stack derivation`,
  );
}

test('personal host renders one packaged gh-stack-mcp stdio upstream through mcpproxy', () => {
  const rendered = hostRender();

  assert.notEqual(rendered.personal.sourcePackagePath, '');
  assert.equal(
    rendered.personal.sourceCommand,
    `${rendered.personal.sourcePackagePath}/bin/gh-stack-mcp`,
    'personal source command points at the packaged executable',
  );
  assertGhStackExtension(rendered.personal, 'personal');
});
