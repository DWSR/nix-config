'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const childProcess = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const { report, shellText, source } = require('./helpers');

const IMAGE_NAME = 'localhost/fabro-sandbox';
const MATCHING_DIGEST =
  'sha256:0000000000000000000000000000000000000000000000000000000000000000';
const OTHER_DIGEST =
  'sha256:1111111111111111111111111111111111111111111111111111111111111111';

const subject = report();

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

// --- loader/keep/reconciler/smoke source contracts ------------------------

test('loader is a writeShellApplication with the podman/coreutils runtime', () => {
  const loader = source('scripts/fabro-sandbox-image-load.nix');
  assert.match(loader, /pkgs\.writeShellApplication \{/);
  assert.match(loader, /name = "fabro-sandbox-image-load";/);
  assert.match(loader, /pkgs\.podman/);
  assert.match(loader, /pkgs\.coreutils/);
  assert.match(loader, /\{ pkgs, name \}:/);
});

test('loader loads the archive into the local podman store', () => {
  const body = shellText(source('scripts/fabro-sandbox-image-load.nix'));
  assert.match(body, /podman load -i "\$archive"/);
});

test('loader verifies the immutable digest reference and fails on it', () => {
  const body = shellText(source('scripts/fabro-sandbox-image-load.nix'));
  assert.match(body, /ref="\$\{name\}@\$digest"/);
  assert.match(body, /podman image exists "\$ref"/);
  assert.match(body, /exit 1/);
});

test('loader records the digest for the reconciler and smoke check', () => {
  const body = shellText(source('scripts/fabro-sandbox-image-load.nix'));
  assert.match(body, /\/run\/fabro-sandbox\/digest/);
  assert.match(body, /chmod 0644/);
});

test('loader never pushes to or contacts a registry', () => {
  const body = shellText(source('scripts/fabro-sandbox-image-load.nix'));
  for (const forbidden of ['push', 'skopeo', 'tls-verify', 'podman pull', 'docker pull']) {
    assert.equal(body.includes(forbidden), false, `loader text must not contain ${forbidden}`);
  }
});

test('keeper is a writeShellApplication with the podman/coreutils runtime', () => {
  const keeper = source('scripts/fabro-sandbox-image-keep.nix');
  assert.match(keeper, /pkgs\.writeShellApplication \{/);
  assert.match(keeper, /name = "fabro-sandbox-image-keep";/);
  assert.match(keeper, /pkgs\.podman/);
  assert.match(keeper, /pkgs\.coreutils/);
  assert.match(keeper, /\{ pkgs, name \}:/);
});

test('keeper reads the declared digest to form the immutable reference', () => {
  const body = shellText(source('scripts/fabro-sandbox-image-keep.nix'));
  assert.match(body, /digest_file="\$1"/);
  assert.match(body, /ref="\$\{name\}@\$\(cat "\$digest_file"\)"/);
  assert.match(body, /exit 1/);
});

test('keeper fails on a missing image rather than pulling it', () => {
  const body = shellText(source('scripts/fabro-sandbox-image-keep.nix'));
  assert.match(body, /podman image exists "\$ref"/);
  assert.match(body, /--pull=never/);
});

test('keeper replaces any stale keeper and runs the container in the foreground', () => {
  const body = shellText(source('scripts/fabro-sandbox-image-keep.nix'));
  assert.match(body, /podman rm --force --ignore fabro-sandbox-image-keep/);
  assert.match(body, /exec podman run --rm --name fabro-sandbox-image-keep --pull=never/);
  assert.match(body, /"\$ref" \/bin\/bash -c "trap 'exit 0' TERM; sleep infinity & wait"/);
});

test('keeper never pushes to or contacts a registry', () => {
  const body = shellText(source('scripts/fabro-sandbox-image-keep.nix'));
  for (const forbidden of ['push', 'skopeo', 'tls-verify', 'podman pull', 'docker pull']) {
    assert.equal(body.includes(forbidden), false, `keeper text must not contain ${forbidden}`);
  }
});

test('reconciler is a writeShellApplication with the curl/jq/coreutils runtime', () => {
  const reconciler = source('scripts/fabro-sandbox-env-reconcile.nix');
  assert.match(reconciler, /pkgs\.writeShellApplication \{/);
  assert.match(reconciler, /name = "fabro-sandbox-env-reconcile";/);
  assert.match(reconciler, /pkgs\.curl/);
  assert.match(reconciler, /pkgs\.jq/);
  assert.match(reconciler, /pkgs\.coreutils/);
  assert.match(reconciler, /\{ pkgs, name \}:/);
});

test('reconciler forms the declared reference from the name and recorded digest', () => {
  const body = shellText(source('scripts/fabro-sandbox-env-reconcile.nix'));
  assert.match(body, /ref="\$\{name\}@/);
  assert.match(body, /\/run\/fabro-sandbox\/digest/);
  assert.match(body, /cat "\$digest_file"/);
});

test('reconciler GETs the default environment with the dev token', () => {
  const body = shellText(source('scripts/fabro-sandbox-env-reconcile.nix'));
  assert.match(body, /\/environments\/default/);
  assert.match(body, /Authorization: Bearer \$FABRO_DEV_TOKEN/);
});

test('reconciler reports declared/persisted when the environment is missing', () => {
  const body = shellText(source('scripts/fabro-sandbox-env-reconcile.nix'));
  assert.match(body, /declared=\$ref persisted=<missing>/);
  assert.match(body, /"404"/);
});

test('reconciler reads the revision and the persisted image reference', () => {
  const body = shellText(source('scripts/fabro-sandbox-env-reconcile.nix'));
  assert.match(body, /\.revision/);
  assert.match(body, /\.image\.docker/);
});

test('reconciler is idempotent when the persisted reference already matches', () => {
  const body = shellText(source('scripts/fabro-sandbox-env-reconcile.nix'));
  assert.match(body, /"\$persisted" = "\$ref"/);
  assert.match(body, /exit 0/);
});

test('reconciler PUTs with the quoted If-Match revision', () => {
  const body = shellText(source('scripts/fabro-sandbox-env-reconcile.nix'));
  assert.match(body, /-X PUT/);
  assert.match(body, /If-Match: \\"\$revision\\"/);
});

test('reconciler builds the replace body from the persisted environment', () => {
  const body = shellText(source('scripts/fabro-sandbox-env-reconcile.nix'));
  assert.match(body, /del\(\.id, \.revision\) \| \.image\.docker = \$ref/);
});

test('reconciler reports both references and the HTTP status on failure', () => {
  const body = shellText(source('scripts/fabro-sandbox-env-reconcile.nix'));
  assert.match(body, /declared=\$ref persisted=\$persisted/);
  assert.match(body, /HTTP \$(put_)?status/);
});

test('smoke script is a writeShellApplication with the podman/coreutils runtime', () => {
  const smoke = source('scripts/fabro-sandbox-smoke.nix');
  assert.match(smoke, /pkgs\.writeShellApplication \{/);
  assert.match(smoke, /name = "fabro-sandbox-smoke";/);
  assert.match(smoke, /pkgs\.podman/);
  assert.match(smoke, /pkgs\.coreutils/);
  assert.match(smoke, /\{ pkgs, name \}:/);
});

test('smoke script defaults the reference to the recorded image digest', () => {
  const body = shellText(source('scripts/fabro-sandbox-smoke.nix'));
  assert.match(body, /\/run\/fabro-sandbox\/digest/);
  assert.match(body, /ref="\$\{name\}@\$/);
});

test('smoke script runs the home, env, tools, certs, store, daemon, and registry probes', () => {
  const body = shellText(source('scripts/fabro-sandbox-smoke.nix'));
  assert.match(body, /probe home 'test -n "\$HOME"; test -d "\$HOME"; test -w "\$HOME"'/);
  assert.match(body, /probe usr-bin-env '\/usr\/bin\/env sh -c "exit 0"'/);
  assert.match(body, /bash --version; git --version; gh --version; python3 --version; command -v find; command -v grep; command -v nix; command -v setsid/);
  assert.match(body, /probe agent-tools 'rg --version; awk --version; jq --version; curl --version; sed --version'/);
  assert.match(body, /test -s \/etc\/ssl\/certs\/ca-bundle\.crt/);
  assert.match(body, /test -e \/nix\/store; ls \/nix\/store/);
  assert.match(body, /nix store ping/);
  assert.match(body, /probe nix-registry 'nix registry list >\/dev\/null'/);
  assert.match(body, /podman run --rm "\$ref" \/bin\/bash -c/);
});

test('smoke script gates the network-dependent nix shell probe', () => {
  const body = shellText(source('scripts/fabro-sandbox-smoke.nix'));
  assert.match(body, /FABRO_SANDBOX_SMOKE_NETWORK/);
  assert.match(body, /probe nix-shell 'nix shell nixpkgs#hello --command hello'/);
});

test('smoke script banners each step and names the failed step', () => {
  const body = shellText(source('scripts/fabro-sandbox-smoke.nix'));
  assert.match(body, /fabro-sandbox-smoke: \[%s\]/);
  assert.match(body, /step %s failed/);
  assert.match(body, /exit 1/);
});

test('the guest installs the smoke and verify scripts in environment.systemPackages', () => {
  const sandbox = source('sandbox.nix');
  assert.match(sandbox, /scripts\/fabro-sandbox-smoke\.nix/);
  assert.match(sandbox, /scripts\/fabro-sandbox-verify\.nix/);
  const block = sandbox.match(/environment\.systemPackages = \[([\s\S]*?)\]/);
  assert.notEqual(block, null, 'sandbox.nix must set environment.systemPackages');
  assert.match(block[1], /\bsmokeScript\b/);
  assert.match(block[1], /\bverifyScript\b/);
});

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

test('the configured archive and digest remain bound to the image', () => {
  assert.equal(subject.image.archiveSystem, 'aarch64-linux');
  assert.match(subject.image.digestBuildCommand, /jq -r '\.manifests\[0\]\.digest'/);
});
