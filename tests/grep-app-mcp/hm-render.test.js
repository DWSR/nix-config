'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const childProcess = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const repoRoot = path.resolve(__dirname, '../..');
const NIX_COMMAND_TIMEOUT_MS = 600_000;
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

function nixBuildOutPath(expr) {
  return childProcess.execFileSync(
    'nix',
    ['build', '--no-link', '--print-out-paths', '--impure', '--expr', expr],
    {
      cwd: repoRoot,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'pipe'],
      timeout: NIX_COMMAND_TIMEOUT_MS,
    },
  ).trim();
}

function grepAppPackageExpr() {
  return `
    let
      flake = builtins.getFlake (toString ${repoRoot});
      pkgs = import flake.inputs.nixpkgs {
        system = builtins.currentSystem;
        overlays = [
          flake.outputs.overlays.unstable-packages
          flake.outputs.overlays.custom-packages
        ];
      };
      pkg = pkgs.grep-app-mcp;
      parsed = builtins.parseDrvName pkg.name;
    in
    {
      meta = {
        license = pkg.meta.license.shortName;
        mainProgram = pkg.meta.mainProgram;
      };
    }
  `;
}

function grepAppPackageBuildExpr() {
  return `
    let
      flake = builtins.getFlake (toString ${repoRoot});
      pkgs = import flake.inputs.nixpkgs {
        system = builtins.currentSystem;
        overlays = [
          flake.outputs.overlays.unstable-packages
          flake.outputs.overlays.custom-packages
        ];
      };
    in
      pkgs.grep-app-mcp
  `;
}

test('grep-app-mcp exposes a public executable that completes an offline stdio handshake', () => {
  const metadata = process.env.GREP_APP_MCP_MAIN_PROGRAM
    ? {
      meta: {
        license: process.env.GREP_APP_MCP_LICENSE,
        mainProgram: process.env.GREP_APP_MCP_MAIN_PROGRAM,
      },
    }
    : nixEvalJson(grepAppPackageExpr());
  assert.equal(metadata.meta.license, 'isc');
  assert.equal(typeof metadata.meta.mainProgram, 'string');
  assert.notEqual(metadata.meta.mainProgram, '');

  const outPath = process.env.GREP_APP_MCP_PACKAGE_PATH
    || nixBuildOutPath(grepAppPackageBuildExpr());
  const executable = path.join(outPath, 'bin', metadata.meta.mainProgram);
  assert.equal(fs.existsSync(executable), true);

  const request = JSON.stringify({
    jsonrpc: '2.0',
    id: 1,
    method: 'initialize',
    params: {
      protocolVersion: '2024-11-05',
      capabilities: {},
      clientInfo: { name: 'hm-render-test', version: '0' },
    },
  });
  const result = childProcess.spawnSync(executable, [], {
    encoding: 'utf8',
    input: `${request}\n`,
    timeout: 15_000,
    stdio: ['pipe', 'pipe', 'pipe'],
  });
  assert.equal(result.error, undefined);
  assert.equal(result.status, 0);
  assert.match(result.stdout, /"jsonrpc"\s*:\s*"2\.0"/);
  assert.match(result.stdout, /"result"\s*:/);
});
