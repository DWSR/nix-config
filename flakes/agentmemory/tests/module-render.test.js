'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');

function rendered() {
  const configured = process.env.AGENTMEMORY_MODULE_RENDER;
  if (!configured) throw new Error('AGENTMEMORY_MODULE_RENDER must carry the rendered Home Manager fixture');
  return JSON.parse(configured.trim().startsWith('{') ? configured : fs.readFileSync(configured, 'utf8'));
}

function agentmemoryPackages(packages) {
  return packages.filter((name) => /^(agentmemory|restart-agentmemory|opencode-cache-validate)/.test(name));
}

test('enabled rendering installs the runtime inventory and launchd service', () => {
  const { enabled } = rendered();
  const settings = {
    AGENTMEMORY_DATA_DIR: '/tmp/agentmemory-fixture/data', AGENTMEMORY_RUNTIME_DIR: '/tmp/agentmemory-fixture/runtime',
    AGENTMEMORY_URL: 'http://127.0.0.1:35111', AGENTMEMORY_VIEWER_URL: 'http://127.0.0.1:35113',
    AGENTMEMORY_SECRET_REFERENCE: 'fixture-bearer', AGENTMEMORY_TOOLS: 'core',
    AGENTMEMORY_BM25_MAX_ENTRIES: '1234', AGENTMEMORY_BM25_PERSIST_MAX_ENTRIES: '567',
    AGENTMEMORY_AUTO_COMPRESS: 'false', AGENTMEMORY_III_VERSION: '0.11.5',
    OTEL_ENABLED: 'false', OTEL_METRICS_ENABLED: 'false',
    III_REST_PORT: '35111', III_STREAM_PORT: '35112', III_VIEWER_PORT: '35113',
    III_ENGINE_PORT: '61134', III_URL: 'ws://127.0.0.1:61134',
  };
  const launchdEnvironment = { ...settings };
  delete launchdEnvironment.AGENTMEMORY_URL;
  delete launchdEnvironment.AGENTMEMORY_VIEWER_URL;
  const renderedLines = enabled.settings.split('\n');

  assert.equal(enabled.enable, true);
  assert.deepEqual(agentmemoryPackages(enabled.packages).sort(), [
    'agentmemory',
    'agentmemory-import-obsidian',
    'agentmemory-reap-sessions',
    'agentmemory-status',
    'opencode-cache-validate',
    'restart-agentmemory',
  ]);
  assert.equal(enabled.settingsPath, '/tmp/agentmemory-fixture/runtime/.env');
  for (const [key, value] of Object.entries(settings)) assert.ok(renderedLines.includes(`${key}=${value}`), `${key} must be rendered in .env`);
  for (const [key, value] of Object.entries(launchdEnvironment)) assert.equal(enabled.launchd.environment[key], value);

  assert.equal(enabled.launchd.label, 'dev.dwsr.agentmemory');
  assert.match(enabled.launchd.programArguments.at(-1), /\/bin\/agentmemory$/);
  assert.equal(enabled.launchd.runAtLoad, true);
  assert.equal(enabled.launchd.keepAlive, true);
  assert.equal(enabled.launchd.workingDirectory, '/tmp/agentmemory-fixture/runtime');
  assert.match(
    enabled.pluginSource,
    /\/lib\/node_modules\/@agentmemory\/agentmemory\/plugin\/opencode\/agentmemory-capture\.ts$/,
  );
  assert.equal(enabled.reaperLabel, 'dev.dwsr.agentmemory.session-reaper');
  assert.match(enabled.reaperProgramArguments.at(-1), /\/bin\/agentmemory-reap-sessions$/);
});

test('disabled rendering contributes no runtime files, packages, or service', () => {
  const { disabled } = rendered();

  assert.equal(disabled.enable, false);
  assert.deepEqual(agentmemoryPackages(disabled.packages), []);
  assert.equal(disabled.settings, null);
  assert.equal(disabled.launchd, null);
  assert.equal(disabled.pluginSource, null);
  assert.equal(disabled.reaperLabel, null);
});
