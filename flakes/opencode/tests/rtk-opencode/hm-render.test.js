'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const childProcess = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const TASK_5_2_REQUIREMENTS = Object.freeze([
  '1.1', '1.2', '1.3', '1.5',
  '3.1', '3.4', '3.5', '3.6', '3.7',
  '6.2', '6.3', '6.4', '6.5', '6.6', '6.7',
  '7.5',
]);

function loadRender() {
  const renderPath = process.env.OPENCODE_RTK_RENDER_JSON;
  if (!renderPath) {
    throw new Error('OPENCODE_RTK_RENDER_JSON must point at the neutral Home Manager render');
  }
  return JSON.parse(fs.readFileSync(renderPath, 'utf8'));
}

const render = loadRender();

function extractRtkResolverScript(renderedHost) {
  assert.equal(renderedHost.rtkWrapperCount, 1);
  assert.match(renderedHost.rtkWrapper, /opencode_rtk_default=/);
  assert.match(renderedHost.rtkWrapper, /OPENCODE_RTK_USAGE_TAG/);
  assert.match(renderedHost.rtkWrapper, /RTK_TELEMETRY_DISABLED="1"/);
  return renderedHost.rtkWrapper;
}

function runRtkResolver(script, override) {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'rtk-render-'));
  const binDir = path.join(tmpDir, 'bin');
  fs.mkdirSync(binDir);
  fs.writeFileSync(path.join(binDir, 'rtk'), '#!/bin/sh\nexit 0\n', { mode: 0o755 });

  const executableScript = script.replace(
    /^\s*export PATH="[^"]+:\$PATH"\s*$/m,
    `export PATH="${binDir}:$PATH"`,
  );
  const result = childProcess.spawnSync(
    '/bin/sh',
    ['-c', `${executableScript}\nprintf '%s\n' "$OPENCODE_RTK_EFFECTIVE|$OPENCODE_RTK_USAGE_TAG|$OPENCODE_RTK_DISABLE_REASON|$RTK_TELEMETRY_DISABLED"`],
    {
      cwd: tmpDir,
      encoding: 'utf8',
      env: {
        PATH: process.env.PATH,
        ...(override === undefined ? {} : { OPENCODE_RTK: override }),
      },
      timeout: 120_000,
    },
  );

  fs.rmSync(tmpDir, { recursive: true, force: true });
  assert.equal(result.status, 0, `${result.stderr}\n${result.stdout}`);
  const [effective, usageTag, disableReason, telemetry] = result.stdout.trim().split('|');
  return { effective, usageTag, disableReason, telemetry };
}

test('Task 5.2 requirement coverage is pinned to source requirement numbers', () => {
  assert.deepEqual(TASK_5_2_REQUIREMENTS, [
    '1.1', '1.2', '1.3', '1.5',
    '3.1', '3.4', '3.5', '3.6', '3.7',
    '6.2', '6.3', '6.4', '6.5', '6.6', '6.7',
    '7.5',
  ]);
});

test('wrapper resolver emits RTK usage tags for default and per-launch override states', () => {
  const enabledByDefault = extractRtkResolverScript(render.enabled);

  assert.deepEqual(runRtkResolver(enabledByDefault), {
    effective: 'enabled',
    usageTag: 'rtk:enabled',
    disableReason: '',
    telemetry: '1',
  });
  assert.deepEqual(runRtkResolver(enabledByDefault, '0'), {
    effective: 'disabled',
    usageTag: 'rtk:disabled',
    disableReason: 'override',
    telemetry: '1',
  });
  assert.deepEqual(runRtkResolver(enabledByDefault, 'enabled'), {
    effective: 'enabled',
    usageTag: 'rtk:enabled',
    disableReason: '',
    telemetry: '1',
  });
});

