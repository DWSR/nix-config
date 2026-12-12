'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const { report } = require('./helpers');

const subject = report();
const prewarm = subject.prewarm;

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
