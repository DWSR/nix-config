'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const childProcess = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const IMAGE_NAME = 'localhost/fabro-sandbox';
const MATCHING_DIGEST =
  'sha256:0000000000000000000000000000000000000000000000000000000000000000';
const OTHER_DIGEST =
  'sha256:1111111111111111111111111111111111111111111111111111111111111111';

function verifyBinary() {
  const binary = process.env.SANDBOX_VERIFY_BIN;
  if (!binary) {
    throw new Error('SANDBOX_VERIFY_BIN must point at the fixture verify executable');
  }
  return binary;
}

function runVerify(args, env = {}) {
  return childProcess.spawnSync(verifyBinary(), args, {
    cwd: process.env.SANDBOX_AREA_ROOT,
    encoding: 'utf8',
    env: {
      PATH: process.env.PATH,
      HOME: os.tmpdir(),
      ...env,
    },
    timeout: 60_000,
  });
}

function makeTempDir() {
  return fs.mkdtempSync(path.join(os.tmpdir(), 'fabro-sandbox-verify-'));
}

function writeFile(dir, name, contents) {
  const file = path.join(dir, name);
  fs.writeFileSync(file, contents);
  return file;
}

function writeExecutable(dir, name, contents) {
  const file = writeFile(dir, name, contents);
  fs.chmodSync(file, 0o755);
  return file;
}

function digestFile(dir, digest = MATCHING_DIGEST) {
  return writeFile(dir, 'digest', `${digest}\n`);
}

function environmentBody(dir, docker) {
  return writeFile(
    dir,
    'environment.json',
    `${JSON.stringify({ id: 'default', revision: '1', image: { docker } })}\n`,
  );
}

// --- verify subcommand contract ------------------------------------------

test('fabro-sandbox-verify --help exits 0 and documents the subcommands and overrides', () => {
  const result = runVerify(['--help']);
  assert.equal(result.status, 0, result.stderr);
  const helpText = result.stdout + result.stderr;
  for (const subcommand of ['reproducibility', 'wiring', 'smoke', 'all']) {
    assert.match(helpText, new RegExp(subcommand), `help must document ${subcommand}`);
  }
  for (const variable of [
    'FABRO_SANDBOX_ARCHIVE',
    'FABRO_SANDBOX_DIGEST_PATH',
    'FABRO_SANDBOX_DIGEST_FILE',
    'FABRO_API_BASE',
    'FABRO_DEV_TOKEN',
    'FABRO_SANDBOX_SMOKE_BIN',
  ]) {
    assert.match(helpText, new RegExp(variable), `help must document ${variable}`);
  }
});

test('fabro-sandbox-verify --version exits 0', () => {
  const result = runVerify(['--version']);
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /fabro-sandbox-verify \d+\.\d+\.\d+/);
});

test('fabro-sandbox-verify fails with invalid_arguments on an unknown subcommand', () => {
  const result = runVerify(['totally-bogus-verb']);
  assert.notEqual(result.status, 0, result.stderr);
  assert.match(result.stderr, /\[verify-failure: invalid_arguments\]/);
});

test('reproducibility passes when the digest matches and the archive rebuilds identically', () => {
  const result = runVerify(['reproducibility']);
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /\[reproducibility\]/);
});

test('reproducibility fails with digest_mismatch when the declared digest differs', () => {
  const dir = makeTempDir();
  try {
    const mismatched = writeFile(dir, 'digest-mismatch', `${OTHER_DIGEST}\n`);
    const result = runVerify(['reproducibility'], { FABRO_SANDBOX_DIGEST_PATH: mismatched });
    assert.notEqual(result.status, 0, result.stderr);
    assert.match(result.stderr, /\[verify-failure: digest_mismatch\]/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('reproducibility fails with not_reproducible when the rebuild differs', () => {
  const result = runVerify(['reproducibility'], { FABRO_VERIFY_FAKE_CHECK_EXIT: '1' });
  assert.notEqual(result.status, 0, result.stderr);
  assert.match(result.stderr, /\[verify-failure: not_reproducible\]/);
});

test('wiring passes when the default environment references the recorded digest', () => {
  const dir = makeTempDir();
  try {
    const result = runVerify(['wiring'], {
      FABRO_SANDBOX_DIGEST_FILE: digestFile(dir),
      FABRO_DEV_TOKEN: 'test-token',
      FABRO_VERIFY_FAKE_CURL_BODY: environmentBody(dir, `${IMAGE_NAME}@${MATCHING_DIGEST}`),
      FABRO_VERIFY_FAKE_CURL_STATUS: '200',
    });
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stdout, /\[wiring\]/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('wiring fails with reference_mismatch when the persisted reference differs', () => {
  const dir = makeTempDir();
  try {
    const result = runVerify(['wiring'], {
      FABRO_SANDBOX_DIGEST_FILE: digestFile(dir),
      FABRO_DEV_TOKEN: 'test-token',
      FABRO_VERIFY_FAKE_CURL_BODY: environmentBody(dir, `${IMAGE_NAME}@${OTHER_DIGEST}`),
      FABRO_VERIFY_FAKE_CURL_STATUS: '200',
    });
    assert.notEqual(result.status, 0, result.stderr);
    assert.match(result.stderr, /\[verify-failure: reference_mismatch\]/);
    assert.match(result.stderr, /declared=/);
    assert.match(result.stderr, /persisted=/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('wiring fails with digest_missing when the loader recorded no digest', () => {
  const dir = makeTempDir();
  try {
    const result = runVerify(['wiring'], {
      FABRO_SANDBOX_DIGEST_FILE: path.join(dir, 'absent-digest'),
      FABRO_DEV_TOKEN: 'test-token',
    });
    assert.notEqual(result.status, 0, result.stderr);
    assert.match(result.stderr, /\[verify-failure: digest_missing\]/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('wiring fails with token_missing when FABRO_DEV_TOKEN is unset', () => {
  const dir = makeTempDir();
  try {
    const result = runVerify(['wiring'], { FABRO_SANDBOX_DIGEST_FILE: digestFile(dir) });
    assert.notEqual(result.status, 0, result.stderr);
    assert.match(result.stderr, /\[verify-failure: token_missing\]/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('smoke passes when the smoke script succeeds', () => {
  const dir = makeTempDir();
  try {
    const smoke = writeExecutable(dir, 'smoke-pass', '#!/bin/sh\nexit 0\n');
    const result = runVerify(['smoke'], { FABRO_SANDBOX_SMOKE_BIN: smoke });
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stdout, /\[smoke\]/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('smoke fails with smoke_failed when the smoke script exits non-zero', () => {
  const dir = makeTempDir();
  try {
    const smoke = writeExecutable(dir, 'smoke-fail', '#!/bin/sh\nexit 1\n');
    const result = runVerify(['smoke'], { FABRO_SANDBOX_SMOKE_BIN: smoke });
    assert.notEqual(result.status, 0, result.stderr);
    assert.match(result.stderr, /\[verify-failure: smoke_failed\]/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('all runs reproducibility, wiring, and smoke', () => {
  const dir = makeTempDir();
  try {
    const result = runVerify(['all'], {
      FABRO_SANDBOX_DIGEST_FILE: digestFile(dir),
      FABRO_DEV_TOKEN: 'test-token',
      FABRO_VERIFY_FAKE_CURL_BODY: environmentBody(dir, `${IMAGE_NAME}@${MATCHING_DIGEST}`),
      FABRO_VERIFY_FAKE_CURL_STATUS: '200',
    });
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stdout, /\[reproducibility\]/);
    assert.match(result.stdout, /\[wiring\]/);
    assert.match(result.stdout, /\[smoke\]/);
    assert.match(result.stdout, /all checks passed/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

