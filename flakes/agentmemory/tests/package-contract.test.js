'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const areaRoot = process.env.AGENTMEMORY_AREA_ROOT || path.resolve(__dirname, '..');
const read = (relativePath) => fs.readFileSync(path.join(areaRoot, relativePath), 'utf8');
function metadata() {
  const configured = process.env.AGENTMEMORY_PACKAGE_METADATA;
  assert.ok(configured, 'AGENTMEMORY_PACKAGE_METADATA must carry the evaluated area package metadata');
  return JSON.parse(configured.trim().startsWith('{') ? configured : fs.readFileSync(configured, 'utf8'));
}

test('dependency manifest and lock retain the selected upstream package contract', () => {
  const manifest = JSON.parse(read('pkgs/agentmemory-deps/package.json'));
  const lock = JSON.parse(read('pkgs/agentmemory-deps/package-lock.json'));

  assert.equal(manifest.name, '@agentmemory/agentmemory');
  assert.equal(manifest.version, '0.9.29');
  assert.equal(manifest.repository.url, 'https://github.com/DWSR/agentmemory');
  assert.equal(manifest.type, 'module');
  assert.equal(manifest.license, 'Apache-2.0');
  assert.equal(manifest.dependencies['iii-sdk'], '0.27.1');
  for (const requiredFile of [
    'dist/', 'plugin/', 'integrations/', 'iii-config.yaml',
    'iii-config.docker.yaml', 'docker-compose.yml', '.env.example',
    'LICENSE', 'README.md', 'AGENTS.md',
  ]) {
    assert.ok(manifest.files.includes(requiredFile), `${requiredFile} is missing from the package manifest`);
  }

  assert.equal(lock.lockfileVersion, 3);
  const lockRoot = lock.packages[''];
  for (const key of ['name', 'version', 'license']) assert.equal(lockRoot[key], manifest[key]);
  for (const key of ['dependencies', 'optionalDependencies', 'devDependencies', 'engines', 'bin']) assert.deepEqual(lockRoot[key], manifest[key]);
  assert.equal(lock.packages['node_modules/iii-sdk'].version, '0.27.1');
});

test('the runtime overlay keeps the patched source, npm tree, and passthru metadata', () => {
  const overlay = read('pkgs/agentmemory.nix'), packages = metadata().packages;

  for (const pattern of [
    /agentmemory =/, /\.overrideAttrs/, /\.\/agentmemory-deps\/package\.json/,
    /\.\/agentmemory-deps\/package-lock\.json/, /npmDeps = final\.importNpmLock/,
    /npmConfigHook = final\.importNpmLock\.npmConfigHook/, /input\.name or ""\) != "npm-config-hook"/,
  ]) assert.match(overlay, pattern);

  assert.equal(packages.pname, 'agentmemory');
  assert.equal(packages.version, packages.upstreamVersion);
  assert.equal(packages.sourceRevision, '0d9306db408b1243a5b27dfa0d0c3c2790d9f6a6');
  assert.equal(packages.iiiVersion, '0.11.5');
  assert.equal(packages.iiiRevision, 'iii/v0.11.5');
  assert.deepEqual(packages.patches, [
    'opencode-capture.patch', 'opencode-cache-stability.patch',
    'bm25-index-cap.patch', 'disable-otel.patch',
  ]);
  assert.match(packages.npmDepsName, /agentmemory-agentmemory-0\.9\.29/);
  assert.equal(packages.npmConfigHookName, 'npm-config-hook');
  assert.ok(packages.nativeBuildInputs.includes('npm-config-hook'));
});

test('iii-engine keeps its Darwin-only 0.11.5 pin and platform gate', () => {
  const overlay = read('pkgs/iii-engine.nix'), engine = metadata().engine;

  for (const pattern of [
    /iii-engine = iiiEngine/, /pname = "iii-engine"/, /iiiVersion = "0\.11\.5"/,
    /iii-aarch64-apple-darwin/, /iii-x86_64-apple-darwin/, /Unsupported iii-engine system/,
  ]) assert.match(overlay, pattern);
  assert.doesNotMatch(overlay, /buildNpmPackage|agentmemory =/);

  assert.equal(engine.pname, 'iii-engine');
  assert.equal(engine.version, '0.11.5');
  assert.equal(engine.sourceRevision, 'iii/v0.11.5');
  assert.deepEqual(engine.platforms, ['aarch64-darwin', 'x86_64-darwin']);
  assert.equal(engine.system, process.env.AGENTMEMORY_AREA_SYSTEM || 'aarch64-darwin');
  assert.match(
    engine.sourceUrl,
    engine.system === 'aarch64-darwin' ? /iii-aarch64-apple-darwin/ : /iii-x86_64-apple-darwin/,
  );
  assert.equal(engine.linuxGateRejected, true);
});

test('the obsidian importer dependency tree stays independent and vendored', () => {
  const overlay = read('pkgs/obsidian-importer-deps.nix');
  const manifest = JSON.parse(read('pkgs/obsidian-importer-deps/package.json'));
  const lock = JSON.parse(read('pkgs/obsidian-importer-deps/package-lock.json'));
  const obsidian = metadata().obsidian;

  assert.deepEqual(manifest.dependencies, { 'js-yaml': '4.3.2' });
  assert.deepEqual(lock.packages[''].dependencies, manifest.dependencies);
  assert.deepEqual(Object.keys(lock.packages).sort(), [
    '', 'node_modules/argparse', 'node_modules/js-yaml',
  ]);
  for (const pattern of [/pname = "obsidian-importer-deps"/, /buildNpmPackage/]) assert.match(overlay, pattern);
  assert.equal(obsidian.pname, 'obsidian-importer-deps');
  assert.equal(obsidian.version, '0.0.1');
  assert.equal(obsidian.sourceDirectory, 'obsidian-importer-deps');
});

test('the runtime patch keeps iii exporters disabled and BM25 bounds enforced', () => {
  const otel = read('patches/disable-otel.patch');
  const bm25 = read('patches/bm25-index-cap.patch');

  for (const pattern of [/enabled: false/, /metrics_enabled: false/, /logs_enabled: false/]) assert.match(otel, pattern);
  for (const pattern of [
    /AGENTMEMORY_BM25_MAX_ENTRIES/, /AGENTMEMORY_BM25_PERSIST_MAX_ENTRIES/,
    /this\.entries\.size >= this\.maxEntries/, /persistence limit/, /evicts the oldest entries/,
  ]) assert.match(bm25, pattern);
});
