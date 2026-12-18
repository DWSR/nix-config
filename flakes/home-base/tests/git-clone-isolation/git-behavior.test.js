'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const childProcess = require('node:child_process');
const fs = require('node:fs');

const {
  cleanupTempRoots,
  commandUnderTest,
  createTempRoots,
} = require('./helpers');

test('command helper prefers GIT_CACHE_CLONE_BIN over GIT_CLONE_ISOLATION_BIN', () => {
  const roots = createTempRoots();
  const preferred = `${roots.root}/bin/git-cache-clone`;
  const fallback = `${roots.root}/bin/fallback-git-cache-clone`;

  try {
    fs.mkdirSync(`${roots.root}/bin`, { recursive: true });
    fs.writeFileSync(preferred, '#!/bin/sh\nprintf preferred\n', { mode: 0o755 });
    fs.writeFileSync(fallback, '#!/bin/sh\nprintf fallback\n', { mode: 0o755 });

    const previousCacheOverride = process.env.GIT_CACHE_CLONE_BIN;
    const previousIsolationOverride = process.env.GIT_CLONE_ISOLATION_BIN;
    process.env.GIT_CACHE_CLONE_BIN = preferred;
    process.env.GIT_CLONE_ISOLATION_BIN = fallback;

    try {
      const selected = commandUnderTest({ build: false });
      assert.equal(selected, preferred);
      assert.equal(
        childProcess.execFileSync(selected, [], { encoding: 'utf8' }).trim(),
        'preferred',
      );
    } finally {
      if (previousCacheOverride === undefined) {
        delete process.env.GIT_CACHE_CLONE_BIN;
      } else {
        process.env.GIT_CACHE_CLONE_BIN = previousCacheOverride;
      }
      if (previousIsolationOverride === undefined) {
        delete process.env.GIT_CLONE_ISOLATION_BIN;
      } else {
        process.env.GIT_CLONE_ISOLATION_BIN = previousIsolationOverride;
      }
    }
  } finally {
    cleanupTempRoots(roots);
  }
});
