'use strict';

/*
 * runbook-parity.test.js — Task 36 canonical runbook drift protection.
 *
 * The OpenCode area owns a standalone copy of the operator runbook so its
 * area check does not depend on the root tree. This root-level check keeps
 * the canonical spec artifact and the area fixture byte-identical, so a
 * future canonical edit that skips the copy fails here (Requirement 4.1).
 */

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const repoRoot = path.resolve(__dirname, '../..');
const canonicalPath = path.join(
  repoRoot,
  '.kiro/specs/subagent-context-budget/runbook.md',
);
const fixturePath = path.join(
  repoRoot,
  'flakes/opencode/tests/subagent-context-budget/fixtures/runbook.md',
);

test('the area runbook fixture is byte-identical to the canonical spec runbook', () => {
  assert.ok(
    fs.existsSync(canonicalPath),
    `canonical runbook must exist at ${canonicalPath}`,
  );
  assert.ok(
    fs.existsSync(fixturePath),
    `area runbook fixture must exist at ${fixturePath}`,
  );

  const canonical = fs.readFileSync(canonicalPath);
  const fixture = fs.readFileSync(fixturePath);

  assert.ok(
    canonical.equals(fixture),
    `runbook drift: ${fixturePath} must be byte-identical to the canonical ` +
      `${canonicalPath}; update both files in the same change`,
  );
});
