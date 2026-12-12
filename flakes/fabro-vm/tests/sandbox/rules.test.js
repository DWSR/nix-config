'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');

const { report } = require('./helpers');

// The rules subject is the evaluated sandbox module tree: units, mount list,
// installed tools, image options, shared artifact constructors, and the
// prewarm binding. The root real-guest check and the area fixture both feed
// this file, so a rule change fails in both contexts.
const subject = report();

test('the root package selectors resolve to the configured guest artifacts', { skip: subject.packages == null }, () => {
  const { packages, artifacts, image } = subject;
  assert.equal(packages.image, image.archiveOutPath);
  assert.equal(packages.digest, image.digestOutPath);
  assert.equal(packages.smoke, artifacts.smokeOutPath);
  assert.equal(packages.verify, artifacts.verifyOutPath);
  assert.equal(packages.verifyDrvPath, artifacts.verifyDrvPath);
  assert.equal(packages.imageSystem, 'aarch64-linux');
  assert.equal(packages.digestSystem, 'aarch64-linux');
  assert.equal(packages.smokeSystem, 'aarch64-linux');
  assert.equal(packages.verifySystem, 'aarch64-linux');
});

test('the root selectors bind to the guest installed smoke and verify packages', { skip: subject.packages == null }, () => {
  const { packages, systemPackages } = subject;
  const installed = Object.fromEntries(systemPackages.map(({ name, path }) => [name, path]));
  assert.equal(
    installed['fabro-sandbox-smoke'],
    packages.smoke,
    'fabro-sandbox-smoke must resolve to the guest environment.systemPackages smoke script',
  );
  assert.equal(
    installed['fabro-sandbox-verify'],
    packages.verify,
    'fabro-sandbox-verify must resolve to the guest environment.systemPackages verify script',
  );
});
