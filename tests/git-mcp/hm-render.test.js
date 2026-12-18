'use strict';

/*
 * hm-render.test.js — retained runtime assertions for the git-mcp suite.
 *
 * The Nix-contract cases (signing declarations and check-extraction source
 * rules) were retired after their Nixtest replacements executed; the source
 * selector was later retired after this runtime gate proved full Go/Node
 * suite execution. See
 * `tests/nixtest-migration/coverage/root-git-mcp-signing.json`. These two
 * assertions stay because they exercise built artifacts rather than Nix
 * values: the fixture-injected signer package and the tools the `git-mcp`
 * check exposes on PATH.
 */

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const { fixturePath } = require('../../flakes/mcp/tests/git-mcp/nix-prelude.js');

function resolveCommand(command) {
  for (const directory of (process.env.PATH || '').split(path.delimiter)) {
    if (!directory) continue;
    const candidate = path.join(directory, command);
    try {
      fs.accessSync(candidate, fs.constants.X_OK);
      return candidate;
    } catch {
      // Continue searching the PATH.
    }
  }
  return null;
}

test('fixture-injected signerPackage installs the selected Go signer package', () => {
  const signerPackage = fixturePath('signer');

  for (const executable of [
    path.join(signerPackage, 'bin', 'git-mcp-secure-enclave-signer'),
    path.join(signerPackage, 'libexec', 'git-mcp-secure-enclave-signer-worker'),
  ]) {
    assert.ok(fs.existsSync(executable), `signerPackage installs ${executable}`);
    assert.ok(fs.statSync(executable).mode & 0o111, `signerPackage makes ${executable} executable`);
  }
});

test('git-mcp check runtime exposes its Git, SSH, proxy, and process tools', {
  skip: process.env.GIT_MCP_CHECK_RUNTIME !== '1',
}, () => {
  const expectedCommands = [
    ['git', 'git'],
    ['ssh', 'openssh'],
    ['ssh-keygen', 'openssh'],
    ['mcpproxy', 'mcpproxy-go'],
    ['timeout', 'coreutils'],
    ['kill', 'coreutils'],
  ];

  for (const [command, packageName] of expectedCommands) {
    const resolved = resolveCommand(command);
    assert.ok(resolved, `${command} must be available in the git-mcp check PATH`);
    assert.match(
      resolved,
      new RegExp(`/nix/store/[^/]+-${packageName}-[^/]+/bin/${command}$`),
      `${command} must come from the ${packageName} Nix input`,
    );
  }
});
