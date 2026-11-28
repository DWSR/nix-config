'use strict';

const assert = require('node:assert/strict');
const childProcess = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { fixturePath } = require('./nix-prelude');
const test = require('node:test');

const repoRoot = path.resolve(__dirname, '../..');
const enrollment = Object.freeze({
  stateDir: 'STATE_DIR',
  identityLabel: 'git-mcp-test-host',
  ctkPublicKeyHash: 'abcdefabcdefabcdefabcdefabcdefabcdefabcd',
  sshPublicKey: 'sk-ecdsa-sha2-nistp256@openssh.com AAAAtest',
  sshFingerprint: 'SHA256:test-fingerprint',
  githubSigningKeyRegistered: true,
});

function buildAcceptancePackage() {
  return fixturePath('acceptance');
}

function buildAcceptanceFixturePackage() {
  return fixturePath('acceptanceFixture');
}

function createFixture() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'git-mcp-acceptance-client-'));
  const configHome = path.join(root, 'config');
  const stateHome = path.join(root, 'state');
  const repo = path.join(root, 'repo');
  const stateDir = path.join(stateHome, 'git-mcp-secure-enclave-signing');
  const identityDir = path.join(stateDir, 'identities', enrollment.ctkPublicKeyHash);
  const markerDir = path.join(configHome, 'git-mcp-secure-enclave-signing');
  const mcpConfigDir = path.join(configHome, 'mcpproxy');
  const runtimeConfigDir = path.join(root, '.mcpproxy', 'runtime-config');

  fs.mkdirSync(repo, { recursive: true });
  fs.mkdirSync(identityDir, { recursive: true, mode: 0o700 });
  fs.mkdirSync(markerDir, { recursive: true, mode: 0o700 });
  fs.mkdirSync(mcpConfigDir, { recursive: true, mode: 0o700 });
  fs.mkdirSync(runtimeConfigDir, { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(identityDir, 'id_ecdsa_sk_rk'), 'fixture resident handle\n', { mode: 0o600 });
  fs.writeFileSync(path.join(identityDir, 'id_ecdsa_sk_rk.pub'), `${enrollment.sshPublicKey}\n`, { mode: 0o644 });
  fs.writeFileSync(
    path.join(markerDir, 'active.json'),
    `${JSON.stringify({ ...enrollment, stateDir }, null, 2)}\n`,
    { mode: 0o644 },
  );
  fs.writeFileSync(
    path.join(mcpConfigDir, 'mcp_config.json'),
    `${JSON.stringify({
      listen: '127.0.0.1:8080',
      mcpServers: [{
        name: 'git-mcp',
        env: {
          GIT_SIGN_COMMITS: 'true',
          GIT_CONFIG_COUNT: '4',
          GIT_CONFIG_KEY_0: 'commit.gpgSign',
          GIT_CONFIG_VALUE_0: 'true',
          GIT_CONFIG_KEY_1: 'gpg.format',
          GIT_CONFIG_VALUE_1: 'ssh',
          GIT_CONFIG_KEY_2: 'gpg.ssh.program',
          GIT_CONFIG_VALUE_2: '/nix/store/fixture-signer/bin/git-mcp-secure-enclave-signer',
          GIT_CONFIG_KEY_3: 'user.signingKey',
          GIT_CONFIG_VALUE_3: path.join(stateDir, 'identities', enrollment.ctkPublicKeyHash, 'id_ecdsa_sk_rk'),
          SSH_SK_PROVIDER: '/usr/lib/ssh-keychain.dylib',
          KEYCHAIN_CERTIFICATES: enrollment.ctkPublicKeyHash,
          GIT_MCP_SIGNING_CTK_HASH: enrollment.ctkPublicKeyHash,
          GIT_MCP_SIGNING_PUBLIC_KEY: enrollment.sshPublicKey,
          GIT_MCP_SIGNING_FINGERPRINT: enrollment.sshFingerprint,
          GIT_MCP_SIGNING_STUB: path.join(stateDir, 'identities', enrollment.ctkPublicKeyHash, 'id_ecdsa_sk_rk'),
          MCP_SESSION_MODE: 'stateless',
          STORAGE_PROVIDER_TYPE: 'in-memory',
        },
      }],
    }, null, 2)}\n`,
    { mode: 0o644 },
  );
  fs.copyFileSync(
    path.join(mcpConfigDir, 'mcp_config.json'),
    path.join(runtimeConfigDir, 'mcp_config.json'),
  );
  childProcess.execFileSync('git', ['init', '--quiet', '--initial-branch=main', repo]);
  childProcess.execFileSync('git', ['-C', repo, 'config', 'user.name', 'Fixture Operator']);
  childProcess.execFileSync('git', ['-C', repo, 'config', 'user.email', 'fixture@example.test']);

  return {
    root,
    repo,
    env: {
      ...process.env,
      HOME: root,
      XDG_CONFIG_HOME: configHome,
      XDG_STATE_HOME: stateHome,
    },
  };
}

test('standalone acceptance client emits the git-mcp commit request without OpenCode', () => {
  const packagePath = buildAcceptancePackage();
  const fixture = createFixture();

  try {
    const output = childProcess.execFileSync(
      path.join(packagePath, 'bin/git-mcp-secure-enclave-acceptance'),
      [
        'probe',
        '--repo', fixture.repo,
        '--state', 'unlocked',
        '--dry-run',
      ],
      {
        cwd: repoRoot,
        env: fixture.env,
        encoding: 'utf8',
        timeout: 30_000,
        stdio: ['ignore', 'pipe', 'pipe'],
      },
    );
    const request = JSON.parse(output);

    assert.deepEqual(request.tool, 'git-mcp:git_commit');
    assert.equal(request.args.path, fs.realpathSync(fixture.repo));
    assert.equal(request.args.filesToStage[0], '.git-mcp-secure-enclave-acceptance/unlocked.txt');
    assert.match(request.args.message, /secure enclave acceptance unlocked/);
    assert.equal(fs.existsSync(path.join(fixture.repo, '.git-mcp-secure-enclave-acceptance')), false);
    assert.doesNotMatch(output, /opencode/i);
  } finally {
    fs.rmSync(fixture.root, { recursive: true, force: true });
  }
});

test('standalone acceptance client dry-run skips the mcpproxy health check', () => {
  const packagePath = buildAcceptancePackage();
  const fixture = createFixture();

  try {
    const output = childProcess.execFileSync(
      path.join(packagePath, 'bin/git-mcp-secure-enclave-acceptance'),
      [
        'probe',
        '--repo', fixture.repo,
        '--state', 'unlocked',
        '--health-url', 'http://127.0.0.1:1/healthz',
        '--dry-run',
      ],
      {
        cwd: repoRoot,
        env: fixture.env,
        encoding: 'utf8',
        timeout: 30_000,
        stdio: ['ignore', 'pipe', 'pipe'],
      },
    );

    assert.equal(JSON.parse(output).tool, 'git-mcp:git_commit');
  } finally {
    fs.rmSync(fixture.root, { recursive: true, force: true });
  }
});

test('standalone acceptance client rejects an unknown physical state', () => {
  const packagePath = buildAcceptancePackage();
  const fixture = createFixture();

  try {
    assert.throws(
      () => childProcess.execFileSync(
        path.join(packagePath, 'bin/git-mcp-secure-enclave-acceptance'),
        ['probe', '--repo', fixture.repo, '--state', 'interactive-agent'],
        {
          cwd: repoRoot,
          env: fixture.env,
          encoding: 'utf8',
          timeout: 30_000,
          stdio: ['ignore', 'pipe', 'pipe'],
        },
      ),
      /invalid probe state/,
    );
  } finally {
    fs.rmSync(fixture.root, { recursive: true, force: true });
  }
});

test('standalone acceptance client refuses a pre-staged index', () => {
  const packagePath = buildAcceptancePackage();
  const fixture = createFixture();

  try {
    fs.writeFileSync(path.join(fixture.repo, 'pre-staged.txt'), 'must not be committed\n');
    childProcess.execFileSync('git', ['-C', fixture.repo, 'add', 'pre-staged.txt']);
    assert.throws(
      () => childProcess.execFileSync(
        path.join(packagePath, 'bin/git-mcp-secure-enclave-acceptance'),
        ['probe', '--repo', fixture.repo, '--state', 'unlocked', '--dry-run'],
        {
          cwd: repoRoot,
          env: fixture.env,
          encoding: 'utf8',
          timeout: 30_000,
          stdio: ['ignore', 'pipe', 'pipe'],
        },
      ),
      /pre-staged files/,
    );
  } finally {
    fs.rmSync(fixture.root, { recursive: true, force: true });
  }
});

test('standalone acceptance client calls mcpproxy and records public evidence', () => {
  const packagePath = buildAcceptanceFixturePackage();
  const fixture = createFixture();

  try {
    const output = childProcess.execFileSync(
      path.join(packagePath, 'bin/git-mcp-secure-enclave-acceptance'),
      ['probe', '--repo', fixture.repo, '--state', 'unlocked'],
      {
        cwd: repoRoot,
        env: fixture.env,
        encoding: 'utf8',
        timeout: 30_000,
        stdio: ['ignore', 'pipe', 'pipe'],
      },
    );
    const evidencePath = path.join(
      fixture.env.XDG_STATE_HOME,
      'git-mcp-secure-enclave-signing',
      'acceptance-probes',
      `${enrollment.ctkPublicKeyHash}.json`,
    );
    const evidence = JSON.parse(fs.readFileSync(evidencePath, 'utf8'));

    assert.match(output, /The commit was created by git-mcp through mcpproxy/);
    assert.equal(fs.readFileSync(path.join(fixture.repo, '.fake-commit-count'), 'utf8').trim(), '1');
    assert.equal(evidence.probes.unlocked.result, 'verified');
    assert.match(evidence.probes.unlocked.commit, /^0+1$/);
    assert.equal(evidence.sshFingerprint, enrollment.sshFingerprint);
  } finally {
    fs.rmSync(fixture.root, { recursive: true, force: true });
  }
});

test('standalone acceptance client requires all five probes before recording', () => {
  const packagePath = buildAcceptanceFixturePackage();
  const fixture = createFixture();
  const evidencePath = path.join(
    fixture.env.XDG_STATE_HOME,
    'git-mcp-secure-enclave-signing',
    'acceptance-probes',
    `${enrollment.ctkPublicKeyHash}.json`,
  );

  try {
    fs.mkdirSync(path.dirname(evidencePath), { recursive: true, mode: 0o700 });
    fs.writeFileSync(evidencePath, `${JSON.stringify({
      ctkPublicKeyHash: enrollment.ctkPublicKeyHash,
      repo: fixture.repo,
      probes: {
        unlocked: { commit: '1'.repeat(40), result: 'verified' },
      },
    })}\n`);
    assert.throws(
      () => childProcess.execFileSync(
        path.join(packagePath, 'bin/git-mcp-secure-enclave-acceptance'),
        ['record', '--evidence', evidencePath, '--github-verified'],
        {
          cwd: repoRoot,
          env: fixture.env,
          encoding: 'utf8',
          timeout: 30_000,
          stdio: ['ignore', 'pipe', 'pipe'],
        },
      ),
      /five verified, distinct probe commits/,
    );
  } finally {
    fs.rmSync(fixture.root, { recursive: true, force: true });
  }
});
