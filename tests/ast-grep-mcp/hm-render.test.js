'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const childProcess = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const repoRoot = path.resolve(__dirname, '../..');
const NIX_COMMAND_TIMEOUT_MS = 600_000;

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

function astGrepPackageBuildExpr() {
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
      pkgs.ast-grep-mcp
  `;
}

test('ast-grep-mcp package exposes metadata, built executable output, and help smoke path', () => {
  const outPath = process.env.AST_GREP_MCP_PACKAGE_PATH
    || nixBuildOutPath(astGrepPackageBuildExpr());
  const executable = path.join(outPath, 'bin', 'ast-grep-mcp');
  assert.equal(fs.existsSync(executable), true);
  assert.equal(fs.existsSync(path.join(outPath, 'lib', 'ast-grep-mcp', 'main.py')), true);

  const help = childProcess.execFileSync(executable, ['--help'], {
    cwd: outPath,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
    timeout: NIX_COMMAND_TIMEOUT_MS,
  });
  assert.match(help, /usage:/i);
  assert.match(help, /ast-grep/i);
  assert.match(help, /--config/);
});
