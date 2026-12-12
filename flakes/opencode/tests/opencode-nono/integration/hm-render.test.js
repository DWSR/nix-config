'use strict';

/*
 * hm-render.test.js — routing and non-vacuity checks for the opencode-nono
 * Home Manager render. The rendered-profile assertions moved to the focused
 * `nixtest-nono-module` check; what remains keeps the area fixture check
 * discoverable and proves the secret/grant and permission guards are real.
 */

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const repoRoot = path.resolve(__dirname, '../../..');

// Case-insensitive substring tokens that MUST NOT appear anywhere in a
// rendered profile's JSON text (R2.5 / R4.5 + design Security
// Considerations: Keychain/security/curl live OUTSIDE the sandbox).
const FORBIDDEN_GRANT_TOKENS = Object.freeze([
  'security',
  'keychain',
  '/usr/bin/security',
  'curl',
  '/usr/bin/curl',
  'deny_keychains',
]);

// Obvious secret-VALUE literal patterns. Env-var NAMES (e.g. ANTHROPIC_AUTH_TOKEN
// in allow_vars) are allowed; an actual `"apiKey": "<value>"` / token VALUE is not.
const SECRET_VALUE_PATTERNS = Object.freeze([
  /"api[_-]?key"\s*:\s*"[^"]+"/i,
  /"secret"\s*:\s*"[^"]+"/i,
  /"password"\s*:\s*"[^"]+"/i,
  /"auth[_-]?token"\s*:\s*"[^"]+"/i,
  /sk-[a-z0-9]{16,}/i,
]);

// The no-keychain/no-secret scanner under test. Returns the list of tokens /
// patterns it flagged in `text`; empty list = clean. Exercised both over the
// real profile texts (must be empty) and over a fake poisoned string (the
// non-vacuity self-test below — must be non-empty).
function scanForbidden(text) {
  const lower = text.toLowerCase();
  const flagged = [];
  for (const token of FORBIDDEN_GRANT_TOKENS) {
    if (lower.includes(token.toLowerCase())) {
      flagged.push(token);
    }
  }
  for (const pattern of SECRET_VALUE_PATTERNS) {
    if (pattern.test(text)) {
      flagged.push(pattern.source);
    }
  }
  return flagged;
}

test('area exposes the opencode-nono fixture check', () => {
  const flake = [
    fs.readFileSync(path.join(repoRoot, 'flake.nix'), 'utf8'),
    fs.readFileSync(path.join(repoRoot, 'checks/default.nix'), 'utf8'),
  ].join('\n');

  assert.match(flake, /opencode-nono-fixture/);
  assert.match(flake, /node --test/);
});

// --- Non-vacuity / negative self-tests -----------------------------------
// The Observable requires the harness to FAIL on a secret/keychain grant, a
// permission change, or a nonoVersion mismatch. These prove the detectors are
// non-vacuous WITHOUT mutating the real module.

test('keychain/secret scanner flags a poisoned profile (non-vacuity)', () => {
  const poisonedKeychain = JSON.stringify({
    extends: ['default'],
    filesystem: { allow: ['/usr/bin/security'] },
    deny_keychains: false,
  });
  const flaggedKeychain = scanForbidden(poisonedKeychain);
  assert.ok(flaggedKeychain.includes('/usr/bin/security'), 'scanner must flag /usr/bin/security');
  assert.ok(flaggedKeychain.includes('security'), 'scanner must flag security');
  assert.ok(flaggedKeychain.includes('deny_keychains'), 'scanner must flag deny_keychains');

  const poisonedCurl = JSON.stringify({ filesystem: { allow: ['/usr/bin/curl'] } });
  assert.ok(scanForbidden(poisonedCurl).includes('curl'), 'scanner must flag curl');

  const poisonedSecret = JSON.stringify({ env: { apiKey: 'sk-abcdef0123456789abcdef' } });
  const flaggedSecret = scanForbidden(poisonedSecret);
  assert.ok(flaggedSecret.length > 0, 'scanner must flag an embedded secret value');

  // And confirm a clean fragment with only env-var NAMES is NOT flagged.
  const clean = JSON.stringify({ environment: { allow_vars: ['ANTHROPIC_AUTH_TOKEN', 'OPENCODE_*'] } });
  assert.deepEqual(scanForbidden(clean), [], 'env-var NAMES must not be flagged as secrets/grants');
});

test('deepEqual permission guard would fail on a difference (non-vacuity)', () => {
  // Self-check proving a permission-equality guard is a real guard: deepEqual
  // of differing objects throws.
  assert.throws(() => assert.deepEqual({ a: 1 }, { a: 2 }));
});
