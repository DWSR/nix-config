'use strict';

/*
 * Focused guard for the Fly deployment stub harness (spec
 * flake-repository-layout, task 7; Requirements 4.1, 4.4, 5.1).
 *
 * The stub deployment packages used to import the consumer fixture's locked
 * nixpkgs by evaluating `builtins.getFlake ('path:' + fixture)`. That made the
 * runtime suite fetch the isolated root fixture directory. The stub inputs are
 * now supplied explicitly: the root check exports the fixture's nixpkgs source
 * path (which must stay pinned to the root input) and the deploy, publish, and
 * reconcile script paths. This guard fails if the isolated fixture fetch comes
 * back or if the pins/script inputs stop being supplied.
 */

const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const repoRoot = path.resolve(__dirname, '../..');
const deployTest = fs.readFileSync(path.join(__dirname, 'deploy.test.js'), 'utf8');
const outputsNix = fs.readFileSync(path.join(repoRoot, 'flake', 'outputs.nix'), 'utf8');

function lockedNixpkgs(lockPath) {
  return JSON.parse(fs.readFileSync(lockPath, 'utf8')).nodes.nixpkgs.locked;
}

// Node labels are traversal-order artifacts; resolve the root's direct
// `nixpkgs` input instead of assuming it owns the plain label.
function rootLockedNixpkgs(lockPath) {
  const lock = JSON.parse(fs.readFileSync(lockPath, 'utf8'));
  return lock.nodes[lock.nodes.root.inputs.nixpkgs].locked;
}

const fixturePin = lockedNixpkgs(path.join(__dirname, 'fixture/flake.lock'));
const rootPin = rootLockedNixpkgs(path.join(repoRoot, 'flake.lock'));

const SCRIPT_ENV = [
  'FLY_APP_DEPLOY_SCRIPT',
  'FLY_APP_PUBLISH_SCRIPT',
  'FLY_APP_RECONCILE_SCRIPT',
];

test('stub builds import a supplied nixpkgs, not the isolated fixture path', () => {
  assert.doesNotMatch(deployTest, /builtins\.getFlake/);
  assert.doesNotMatch(deployTest, /'path:'\s*\+\s*fixture/);
  assert.doesNotMatch(deployTest, /path:[^'"\n]*tests\/fly-app\/fixture/);
  assert.doesNotMatch(deployTest, /flake\.inputs\.nixpkgs/);
  assert.match(
    deployTest,
    /inputFromEnvironment\(\s*'FLY_APP_FIXTURE_NIXPKGS'/,
  );
  assert.match(deployTest, /tests\/fly-app\/fixture\/flake\.lock/);

  const builderStart = deployTest.indexOf('function deployPackageExpression');
  const builderEnd = deployTest.indexOf('function buildDeployPackage');
  assert.ok(builderStart !== -1 && builderEnd > builderStart);
  const builder = deployTest.slice(builderStart, builderEnd);
  assert.match(builder, /import \$\{nixLiteral\(nixpkgsSource\)\}/);
  assert.doesNotMatch(builder, /getFlake|fixture|path:/);
});

test('the fixture pin matches the root input exported by the check', () => {
  assert.equal(fixturePin.rev, rootPin.rev);
  assert.equal(fixturePin.narHash, rootPin.narHash);
  assert.match(
    outputsNix,
    /FLY_APP_FIXTURE_NIXPKGS\s*=\s*"\$\{inputs\.nixpkgs\}"/,
  );
  assert.match(outputsNix, /FLY_APP_FIXTURE_NIXPKGS_REV/);
  assert.match(outputsNix, /FLY_APP_FIXTURE_NIXPKGS_NARHASH/);
  assert.match(outputsNix, /fixturePinMatches/);
  assert.match(outputsNix, /tests\/fly-app\/fixture\/flake\.lock/);
});

test('script inputs are supplied explicitly by the check and test shell', () => {
  for (const name of SCRIPT_ENV) {
    assert.match(deployTest, new RegExp(name));
    assert.match(outputsNix, new RegExp(name));
  }
});
