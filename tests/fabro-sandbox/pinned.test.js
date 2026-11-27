'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const childProcess = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const repoRoot = path.resolve(__dirname, '../..');
const checkPath = path.join(repoRoot, 'scripts/fabro-sandbox-pinned.nix');
const realLock = path.join(repoRoot, 'flake.lock');
const unpinnedLock = path.join(__dirname, 'fixtures/flake.lock.unpinned');
const missingEdgeLock = path.join(__dirname, 'fixtures/flake.lock.missing');
const danglingEdgeLock = path.join(__dirname, 'fixtures/flake.lock.dangling');
const renamedNodeLock = path.join(__dirname, 'fixtures/flake.lock.renamed');
const followsEdgeLock = path.join(__dirname, 'fixtures/flake.lock.follows');

const pinnedRev = '8e875fb8eeb28947e2b4c3e7552f511d8d1f405a';
const pinnedNarHash = 'sha256-uPdgkgNV4nOKeGRH2Ucy0XlR0pVgfxvi7w55GfBVo3A=';

// Resolve the lock's `root.inputs.nix-snapshotter` edge to its node so the
// assertions prove the check follows the graph edge instead of a literal node
// label. A re-lock may suffix every node label (`nix-snapshotter_2`, ...), and
// the real lock is free to carry such a label without failing this test.
function expectedPin(lockFile) {
  const lock = JSON.parse(fs.readFileSync(lockFile, 'utf8'));
  const nodes = lock.nodes ?? { };
  const root = typeof lock.root === 'string' ? nodes[lock.root] ?? { } : lock.root ?? { };

  const resolvePath = (names) => {
    let current = root;
    let label = null;
    for (const name of names) {
      const next = (current.inputs ?? { })[name];
      if (typeof next === 'string') {
        label = next;
      } else if (Array.isArray(next)) {
        label = resolvePath(next);
      } else {
        return null;
      }
      current = nodes[label];
      if (current === undefined) {
        return null;
      }
    }
    return label;
  };

  const edge = (root.inputs ?? { })['nix-snapshotter'];
  const nodeName =
    typeof edge === 'string' ? edge : Array.isArray(edge) ? resolvePath(edge) : null;
  const node = nodes[nodeName];
  assert.ok(node?.locked, `root edge must resolve to a pinned node: ${lockFile}`);
  return { nodeName, rev: node.locked.rev, narHash: node.locked.narHash };
}

// Evaluate the pinned-input check against `lockFile`. The check only needs
// `lib.assertMsg` and `runCommand`, so a minimal stub keeps the assertion
// logic testable without importing nixpkgs or building a derivation; the real
// `pkgs` wiring is covered by checks.<system>.fabro-sandbox-pinned itself.
function evalCheck(lockFile) {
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
    import ${checkPath} { inherit pkgs; lockFile = ${lockFile}; }
  `;
  return childProcess.execFileSync(
    'nix',
    ['eval', '--json', '--impure', '--expr', expr],
    {
      cwd: repoRoot,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'pipe'],
      timeout: 120_000,
    },
  );
}

function evalCheckFailure(lockFile) {
  try {
    evalCheck(lockFile);
  } catch (error) {
    return String(error.stderr ?? error.message);
  }

  throw new Error('expected the pinned-input check to fail, but it evaluated');
}

test('the real flake.lock pins the nix-snapshotter input', () => {
  const rendered = JSON.parse(evalCheck(realLock));
  const expected = expectedPin(realLock);
  assert.equal(rendered.name, 'fabro-sandbox-pinned');
  assert.equal(rendered.passthru.node, expected.nodeName);
  assert.equal(rendered.env.rev, expected.rev);
  assert.equal(rendered.env.narHash, expected.narHash);
  assert.match(rendered.env.rev, /^[0-9a-f]{40}$/);
  assert.match(rendered.env.narHash, /^sha256-/);
});

test('the pin is resolved by the root edge, not the node label', () => {
  // A re-lock can suffix every node label (`nix-snapshotter_2`, ...). The
  // root.inputs edge still names the input, so the check must follow it.
  const rendered = JSON.parse(evalCheck(renamedNodeLock));
  const expected = expectedPin(renamedNodeLock);
  assert.notEqual(expected.nodeName, 'nix-snapshotter');
  assert.equal(rendered.passthru.node, expected.nodeName);
  assert.equal(rendered.env.rev, pinnedRev);
  assert.equal(rendered.env.narHash, pinnedNarHash);
});

test('the root edge can be a follows path', () => {
  const rendered = JSON.parse(evalCheck(followsEdgeLock));
  const expected = expectedPin(followsEdgeLock);
  assert.equal(rendered.passthru.node, expected.nodeName);
  assert.equal(rendered.env.rev, pinnedRev);
  assert.equal(rendered.env.narHash, pinnedNarHash);
});

test('an unpinned node resolved through the root edge fails with a named message', () => {
  const failure = evalCheckFailure(unpinnedLock);
  assert.match(
    failure,
    /fabro-sandbox-pinned: the node 'nix-snapshotter_2' resolved from flake\.lock root\.inputs\.nix-snapshotter is unpinned/,
  );
});

test('a pinned node without a root edge fails with a named message', () => {
  // The orphan node is fully pinned, so a label lookup would pass; the input
  // has no graph edge, so the sandbox image does not actually consume it.
  const failure = evalCheckFailure(missingEdgeLock);
  assert.match(
    failure,
    /fabro-sandbox-pinned: flake\.lock has no root\.inputs\.nix-snapshotter edge/,
  );
});

test('a dangling root edge fails with a named message', () => {
  const failure = evalCheckFailure(danglingEdgeLock);
  assert.match(
    failure,
    /fabro-sandbox-pinned: flake\.lock root\.inputs\.nix-snapshotter edge is dangling/,
  );
});
