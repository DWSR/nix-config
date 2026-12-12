'use strict';

const assert = require('node:assert/strict');
const childProcess = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const test = require('node:test');

const repoRoot = path.resolve(__dirname, '../..');
const dummyCredential = 'dummy-test-credential';

function authFixture(backendState, options = {}) {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'fabro-builder-tailnet-'));
  const calls = path.join(directory, 'calls');
  const credential = path.join(directory, 'credential');
  const tailscale = path.join(directory, 'tailscale');
  if (options.credential !== false) fs.writeFileSync(credential, options.empty ? '' : dummyCredential);
  fs.writeFileSync(tailscale, `#!/bin/sh\nif [ "$1" = status ]; then\n  ${options.unresponsive ? 'exit 1' : `printf '%s\\n' '${JSON.stringify({ BackendState: backendState })}'`}\nelse\n  printf '%s\\n' "$@" > "$CALLS"\nfi\n`);
  fs.chmodSync(tailscale, 0o755);
  const expression = `let flake = builtins.getFlake (toString ${JSON.stringify(repoRoot)}); pkgs = import flake.inputs.nixpkgs { system = builtins.currentSystem; }; in pkgs.callPackage ${JSON.stringify(path.join(repoRoot, 'flakes/builders/scripts/mac-builder-tailscale-auth.nix'))} {}`;
  const executable = childProcess.execFileSync('nix', ['build', '--impure', '--no-link', '--print-out-paths', '--expr', expression], { cwd: repoRoot, encoding: 'utf8', timeout: 120_000, env: { ...process.env, NIX_CONFIG: 'experimental-features = nix-command flakes' } }).trim() + '/bin/mac-builder-tailscale-auth';
  const args = ['--auth-key-file', credential, '--hostname', 'mac-builder', '--tag', 'tag:nix-remote-builder', '--tailscale', tailscale, '--once'];
  const run = () => childProcess.spawnSync(executable, args, { encoding: 'utf8', env: { ...process.env, CALLS: calls } });
  return { calls, credential, run };
}

test('mac-builder Tailscale auth --once handles Running without joining', () => {
  const fixture = authFixture('Running');
  const result = fixture.run();
  assert.equal(result.status, 0, result.stderr);
  assert.equal(fs.existsSync(fixture.calls), false);
});

test('mac-builder Tailscale auth --once joins NeedsLogin as ephemeral with exact node arguments', () => {
  const fixture = authFixture('NeedsLogin');
  const result = fixture.run();
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stderr, /FABRO_TAILSCALE_UP_ATTEMPT/);
  assert.equal(result.stderr.includes(dummyCredential), false);
  assert.deepEqual(fs.readFileSync(fixture.calls, 'utf8').trim().split('\n'), [
    'up', `--auth-key=${dummyCredential}?ephemeral=true&preauthorized=true`,
    '--advertise-tags=tag:nix-remote-builder', '--hostname=mac-builder', '--accept-dns=false',
  ]);
});

test('mac-builder Tailscale auth --once rejects missing credential without joining', () => {
  const fixture = authFixture('NeedsLogin', { credential: false });
  const result = fixture.run();
  assert.notEqual(result.status, 0);
  assert.ok(result.stderr.includes(fixture.credential), result.stderr);
  assert.doesNotMatch(result.stderr, /FABRO_TAILSCALE_UP_ATTEMPT/);
  assert.equal(fs.existsSync(fixture.calls), false);
});

test('mac-builder Tailscale auth --once fails for an unresponsive daemon', () => {
  const fixture = authFixture('NeedsLogin', { unresponsive: true });
  assert.notEqual(fixture.run().status, 0);
});
