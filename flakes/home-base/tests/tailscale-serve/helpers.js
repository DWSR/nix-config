'use strict';

const childProcess = require('node:child_process');
const path = require('node:path');

const areaRoot = process.env.HOME_BASE_ROOT ?? path.resolve(__dirname, '../..');
const nixStore = process.env.HOME_BASE_NIX_STORE;

function nixEvalArgs(expr) {
  return [
    'eval',
    '--json',
    '--impure',
    ...(nixStore ? ['--store', nixStore] : []),
    ...(nixStore === 'local?read-only=true'
      ? ['--extra-experimental-features', 'nix-command flakes read-only-local-store']
      : []),
    '--expr',
    expr,
  ];
}

function nixEvalJson(expr, options = {}) {
  return JSON.parse(childProcess.execFileSync(
    'nix',
    nixEvalArgs(expr),
    {
      cwd: options.cwd ?? areaRoot,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'pipe'],
      timeout: options.timeout ?? 120_000,
    },
  ));
}

function nixEvalFailure(expr, options = {}) {
  try {
    childProcess.execFileSync(
      'nix',
      nixEvalArgs(expr),
      {
        cwd: options.cwd ?? areaRoot,
        encoding: 'utf8',
        stdio: ['ignore', 'pipe', 'pipe'],
        timeout: options.timeout ?? 120_000,
      },
    );
  } catch (error) {
    return String(error.stderr ?? error.message);
  }

  throw new Error('expected nix eval to fail, but it succeeded');
}

module.exports = {
  areaRoot,
  nixEvalFailure,
  nixEvalJson,
};
