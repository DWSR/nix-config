'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const childProcess = require('node:child_process');
const path = require('node:path');

const { report } = require('./helpers');

const subject = report();
const pins = subject.pins;
const prewarm = subject.prewarm;

const pinnedRev = '8e875fb8eeb28947e2b4c3e7552f511d8d1f405a';
const pinnedNarHash = 'sha256-uPdgkgNV4nOKeGRH2Ucy0XlR0pVgfxvi7w55GfBVo3A=';

function evalWrapper(lockName) {
  const areaRoot = process.env.SANDBOX_AREA_ROOT || path.resolve(__dirname, '../..');
  const checkPath = path.join(areaRoot, 'scripts/fabro-sandbox-pinned.nix');
  const lockFile = path.join(areaRoot, 'tests/sandbox/fixtures', lockName);
  const expr = `
    let
      lib = { assertMsg = cond: msg: if cond then true else throw msg; };
      pkgs = {
        inherit lib;
        runCommand = name: env: text: {
          inherit name env text;
          passthru = env.passthru or { };
        };
      };
    in
    import ${JSON.stringify(checkPath)} {
      inherit pkgs;
      lockFile = ${JSON.stringify(lockFile)};
    }
  `;
  return childProcess.spawnSync(
    'nix-instantiate',
    ['--eval', '--strict', '--json', '--store', 'dummy://', '--expr', expr],
    {
      encoding: 'utf8',
      env: { ...process.env, NIX_REMOTE: 'local' },
      stdio: ['ignore', 'pipe', 'pipe'],
      timeout: 120_000,
    },
  );
}

function wrapperFailure(lockName) {
  const result = evalWrapper(lockName);
  if (result.status === 0) {
    throw new Error(`expected the fabro-sandbox-pinned wrapper to reject ${lockName}`);
  }
  return `${result.stderr ?? ''}${result.stdout ?? ''}`;
}

test('the pinned-input check resolves the nix-snapshotter node from its root edge', () => {
  assert.equal(pins.real.error, null);
  assert.ok(pins.real.nodeName, 'the root edge must resolve to a lock node');
  if (subject.packages == null) {
    // The area fixture renames the node label so the edge resolution is
    // visible; the real root lock may carry either label.
    assert.equal(pins.real.nodeName, 'nix-snapshotter_2');
  }
  assert.equal(pins.real.rev, pinnedRev);
  assert.equal(pins.real.narHash, pinnedNarHash);
  assert.match(pins.real.rev, /^[0-9a-f]{40}$/);
  assert.match(pins.real.narHash, /^sha256-/);
});

test('a renamed node label still resolves through the root edge', () => {
  assert.equal(pins.renamed.nodeName, 'nix-snapshotter_2');
  assert.equal(pins.renamed.rev, pinnedRev);
  assert.equal(pins.renamed.narHash, pinnedNarHash);
});

test('the root edge can be a follows path', () => {
  assert.equal(pins.follows.error, null);
  assert.equal(pins.follows.nodeName, 'nix-snapshotter_2');
  assert.equal(pins.follows.rev, pinnedRev);
  assert.equal(pins.follows.narHash, pinnedNarHash);
});

test('an unpinned node resolved through the root edge fails with a named message', () => {
  assert.match(
    pins.unpinned.error,
    /fabro-sandbox-pinned: the node 'nix-snapshotter_2' resolved from flake\.lock root\.inputs\.nix-snapshotter is unpinned/,
  );
});

test('a pinned node without a root edge fails with a named message', () => {
  assert.match(
    pins.missing.error,
    /fabro-sandbox-pinned: flake\.lock has no root\.inputs\.nix-snapshotter edge/,
  );
});

test('a dangling root edge fails with a named message', () => {
  assert.match(
    pins.dangling.error,
    /fabro-sandbox-pinned: flake\.lock root\.inputs\.nix-snapshotter edge is dangling/,
  );
});

test('the pinned wrapper reports the resolved node and locked identity', { skip: subject.wrapper == null }, () => {
  for (const [name, expected] of [
    ['renamed', subject.wrapper.renamed],
    ['follows', subject.wrapper.follows],
  ]) {
    assert.equal(expected.name, 'fabro-sandbox-pinned', `${name} wrapper name`);
    assert.equal(expected.node, 'nix-snapshotter_2', `${name} wrapper node`);
    assert.equal(expected.rev, pinnedRev, `${name} wrapper rev`);
    assert.equal(expected.narHash, pinnedNarHash, `${name} wrapper narHash`);
  }
});

test('the pinned wrapper evaluates to the pinned derivation from a renamed node', { skip: subject.wrapper == null }, () => {
  const result = evalWrapper('flake.lock.renamed');
  assert.equal(result.status, 0, result.stderr);
  const rendered = JSON.parse(result.stdout);
  assert.equal(rendered.name, 'fabro-sandbox-pinned');
  assert.equal(rendered.passthru.node, 'nix-snapshotter_2');
  assert.equal(rendered.env.rev, pinnedRev);
  assert.equal(rendered.env.narHash, pinnedNarHash);
});

test('the pinned wrapper accepts a follows root edge', { skip: subject.wrapper == null }, () => {
  const result = evalWrapper('flake.lock.follows');
  assert.equal(result.status, 0, result.stderr);
  const rendered = JSON.parse(result.stdout);
  assert.equal(rendered.passthru.node, 'nix-snapshotter_2');
  assert.equal(rendered.env.rev, pinnedRev);
  assert.equal(rendered.env.narHash, pinnedNarHash);
});

test('the pinned wrapper rejects an unpinned node with the named message', { skip: subject.wrapper == null }, () => {
  assert.match(
    wrapperFailure('flake.lock.unpinned'),
    /fabro-sandbox-pinned: the node 'nix-snapshotter_2' resolved from flake\.lock root\.inputs\.nix-snapshotter is unpinned/,
  );
});

test('the pinned wrapper rejects a lock without the root edge with the named message', { skip: subject.wrapper == null }, () => {
  assert.match(
    wrapperFailure('flake.lock.missing'),
    /fabro-sandbox-pinned: flake\.lock has no root\.inputs\.nix-snapshotter edge/,
  );
});

test('the pinned wrapper rejects a dangling root edge with the named message', { skip: subject.wrapper == null }, () => {
  assert.match(
    wrapperFailure('flake.lock.dangling'),
    /fabro-sandbox-pinned: flake\.lock root\.inputs\.nix-snapshotter edge is dangling/,
  );
});

test('the walk covers transitive inputs that skip the root nixpkgs', { skip: prewarm == null || prewarm.walk == null }, () => {
  for (const expected of [
    '/fixture/nixpkgs',
    '/fixture/fenix',
    '/fixture/nix-snapshotter',
    '/fixture/rust-analyzer-src',
    '/fixture/globset',
    '/fixture/fly-src',
    '/fixture/homebrew',
    '/fixture/root-other',
    '/fixture/nixtest-other',
  ]) {
    assert.ok(prewarm.walk.includes(expected), `walk must include ${expected}: ${JSON.stringify(prewarm.walk)}`);
  }
});

test('the walk skips the exact test-only nixtest input and its child graph at any depth', { skip: prewarm == null || prewarm.walk == null }, () => {
  for (const excluded of ['/fixture/nixtest', '/fixture/nixtest-src', '/fixture/nixtest-followed-src']) {
    assert.ok(
      !prewarm.walk.includes(excluded),
      `the test-only source must not be prewarmed: ${excluded}: ${JSON.stringify(prewarm.walk)}`,
    );
  }
  assert.ok(
    prewarm.walk.includes('/fixture/nixtest-other'),
    `a sibling sharing only the nixtest name prefix must be prewarmed: ${JSON.stringify(prewarm.walk)}`,
  );
});

test('the walk traverses local area nodes without collecting the checkout', { skip: prewarm == null || prewarm.walk == null }, () => {
  assert.ok(!prewarm.walk.includes('/fixture/root'), `the checkout must not be prewarmed: ${JSON.stringify(prewarm.walk)}`);
  assert.ok(
    !prewarm.walk.includes('/fixture/root/flakes/fly'),
    `a local area subtree must not be prewarmed: ${JSON.stringify(prewarm.walk)}`,
  );
  for (const expected of ['/fixture/fly-src', '/fixture/homebrew']) {
    assert.ok(
      prewarm.walk.includes(expected),
      `external dependency of a local area must be prewarmed: ${expected}: ${JSON.stringify(prewarm.walk)}`,
    );
  }
  assert.ok(
    prewarm.walk.includes('/fixture/root-other'),
    `an external path sharing the root prefix must be kept: ${JSON.stringify(prewarm.walk)}`,
  );
});

test('the walk skips the root self and de-duplicates shared sources', { skip: prewarm == null || prewarm.walk == null }, () => {
  assert.equal(prewarm.walk.filter((source) => source === '/fixture/nixpkgs').length, 1);
  assert.equal(prewarm.walk.filter((source) => source === '/fixture/root').length, 0);
});

test('the manifest records every source so the output keeps the references', { skip: prewarm == null || prewarm.manifest == null }, () => {
  const { manifest } = prewarm;
  assert.equal(manifest.name, 'fabro-sandbox-flake-inputs');
  assert.deepEqual(manifest.sources, ['/fixture/nixpkgs', '/fixture/rust-analyzer-src']);
  for (const source of manifest.sources) {
    assert.ok(manifest.buildCommand.includes(source), `the prewarm build command must list ${source}`);
  }
  assert.match(manifest.buildCommand, /2 locked sources rooted in the guest store/);
  assert.match(manifest.buildCommand, /total apparent bytes:/);
});

test('the real prewarm closure stays local-node-aware', { skip: prewarm == null || prewarm.sources == null }, () => {
  assert.ok(prewarm.count > 0);
  assert.equal(prewarm.unique, true);
  assert.equal(prewarm.containsRoot, false);
  assert.ok(!prewarm.sources.includes(prewarm.rootOutPath));
});

test('the real prewarm excludes the nixtest source and keeps unrelated sources', {
  skip: prewarm == null || prewarm.sources == null || prewarm.nixtestOutPath == null,
}, () => {
  assert.ok(prewarm.nixtestOutPath, 'the report must record the root nixtest source');
  assert.ok(
    !prewarm.sources.includes(prewarm.nixtestOutPath),
    `the root nixtest source must not be prewarmed: ${prewarm.nixtestOutPath}`,
  );
  assert.ok(prewarm.count > 0, 'unrelated prewarm sources must remain');
  if (prewarm.nixpkgsOutPath != null) {
    assert.ok(
      prewarm.sources.includes(prewarm.nixpkgsOutPath),
      `an unrelated root input must remain prewarmed: ${prewarm.nixpkgsOutPath}`,
    );
  }
});
