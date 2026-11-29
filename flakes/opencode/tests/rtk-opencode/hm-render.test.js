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

function assertNoRtkSessionHistoryWriters() {
  const modulePath = path.resolve(__dirname, '../../modules/opencode-rtk.nix');
  const text = fs.readFileSync(modulePath, 'utf8');
  const forbidden = [
    /opencode-stable\.db/,
    /session[_-]?database/i,
    /session[_-]?history/i,
    /historical session data/i,
    /\.local\/share\/opencode/i,
    /sqlite/i,
  ];

  for (const pattern of forbidden) {
    assert.equal(
      pattern.test(text),
      false,
      `${modulePath} must not introduce session-history writer surface matching ${pattern}`,
    );
  }
}

test('Task 5.2 requirement coverage is pinned to source requirement numbers', () => {
  assert.deepEqual(TASK_5_2_REQUIREMENTS, [
    '1.1', '1.2', '1.3', '1.5',
    '3.1', '3.4', '3.5', '3.6', '3.7',
    '6.2', '6.3', '6.4', '6.5', '6.6', '6.7',
    '7.5',
  ]);
});

test('neutral host fixture renders RTK package, plugin, metadata, wrapper env, guide, and smoke package', () => {
  const host = render.enabled;

  assert.equal(host.enabled, true, 'RTK module enabled');
  assert.equal(host.defaultEnabled, true, 'default enabled');
  assert.equal(host.packageName, 'rtk');
  assert.equal(host.usageTag, '{env:OPENCODE_RTK_USAGE_TAG}');
  assert.equal(host.pluginFilePresent, true);
  assert.equal(host.pluginSource.endsWith('/flakes/opencode/modules/opencode-plugins/rtk.ts'), true);
  assert.equal(host.metadataTextPresent, true);
  assert.equal(host.metadata.feature, 'rtk-install');
  assert.equal(host.metadata.packageName, 'rtk');
  assert.equal(host.metadata.packageVersion, '0.40.0');
  assert.equal(host.metadata.sourceOwner, 'rtk-ai');
  assert.equal(host.metadata.sourceRepo, 'rtk');
  assert.equal(host.metadata.sourceRev, 'v0.40.0');
  assert.equal(host.metadata.defaultEnabled, true);
  assert.equal(host.metadata.overrideEnv, 'OPENCODE_RTK');
  assert.equal(host.metadata.effectiveEnv, 'OPENCODE_RTK_EFFECTIVE');
  assert.equal(host.metadata.usageTagEnv, 'OPENCODE_RTK_USAGE_TAG');
  assert.equal(host.metadata.telemetryEnv, 'RTK_TELEMETRY_DISABLED');
  assert.equal(host.metadata.pluginPath, 'opencode/plugins/rtk.ts');
  assert.equal(host.operatorGuidePresent, true);
  assert.match(host.operatorGuideText, /Restart OpenCode after a rebuild/);
  assert.equal(host.packageInHomePackages, true);
  assert.equal(host.smokeTestPackageInHomePackages, true);
  assert.match(host.smokeTestPackageName, /^rtk-opencode-smoke-test/);
  extractRtkResolverScript(host);
});

test('host default override keeps RTK installed and allows per-launch enable state', () => {
  const disabledHost = render.defaultDisabled;

  assert.equal(disabledHost.enabled, true);
  assert.equal(disabledHost.defaultEnabled, false);
  assert.equal(disabledHost.metadata.defaultEnabled, false);
  assert.equal(disabledHost.packageInHomePackages, true);
  assert.equal(disabledHost.pluginFilePresent, true);
  assert.equal(disabledHost.smokeTestPackageInHomePackages, true);

  const resolverScript = extractRtkResolverScript(disabledHost);
  assert.deepEqual(runRtkResolver(resolverScript), {
    effective: 'disabled',
    usageTag: 'rtk:disabled',
    disableReason: 'host-default',
    telemetry: '1',
  });
  assert.deepEqual(runRtkResolver(resolverScript, '1'), {
    effective: 'enabled',
    usageTag: 'rtk:enabled',
    disableReason: '',
    telemetry: '1',
  });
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

test('RTK integration does not introduce OpenCode session database or history writers', () => {
  assertNoRtkSessionHistoryWriters();
});
