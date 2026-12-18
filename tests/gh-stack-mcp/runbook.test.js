'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const runbookPath = path.join(__dirname, '..', '..', 'docs', 'gh-stack-mcp.md');

test('operator runbook documents the required Stack MCP identifiers', () => {
  assert.ok(fs.existsSync(runbookPath), `operator runbook exists: ${runbookPath}`);
  const runbook = fs.readFileSync(runbookPath, 'utf8');
  for (const marker of [
    '.git/gh-stack',
    'MCP_GITHUB_TOKEN',
    'stack_view',
    'stack_init',
    'stack_rebase',
    'stack_submit',
    'exited_unverified',
    'timed_out_unknown',
    'cleanup_unknown',
    'retrieve_tools',
  ]) {
    assert.ok(runbook.includes(marker), `runbook documents ${marker}`);
  }
});
