'use strict';

/*
 * validation.test.js — failure-case + syntax-gate assertions (macos-desktop).
 *
 * 5.1 / 5.3: the rendered config is parse-checked with `luac -p` — the exact
 *      gate the delivery path (checked-config.nix) runs. A valid config passes
 *      (5.1); a config whose extraConfig is broken Lua fails with a luac parse
 *      error (5.3). Testing the gate's MECHANISM directly (render via
 *      `nix eval --raw`, then `luac -p`) avoids a recursive `nix build` inside
 *      the flake-check sandbox, which lacks the build daemon.
 */

const test = require('node:test');
const assert = require('node:assert/strict');

const { luacParse, nixEvalRaw, renderExpr } = require('./helpers');

test('valid rendered config passes the luac -p syntax gate (5.1)', () => {
  const lua = nixEvalRaw(renderExpr('validMulti'));
  const { status, error, stderr } = luacParse(lua);

  assert.equal(error, undefined, `luac must be available on PATH: ${error}`);
  assert.equal(status, 0, `luac -p must accept valid rendered Lua; stderr: ${stderr}`);
});

test('rendered config with a Lua syntax error fails the luac -p syntax gate (5.3)', () => {
  const lua = nixEvalRaw(renderExpr('syntaxError'));
  const { status, error, stderr } = luacParse(lua);

  assert.equal(error, undefined, `luac must be available on PATH: ${error}`);
  assert.notEqual(status, 0, 'luac -p must reject a config with a Lua syntax error');
  assert.match(stderr, /luac/, 'luac identifies itself in the parse error');
  assert.match(stderr, /(syntax error|unexpected symbol|near)/, 'luac reports a parse error');
});
