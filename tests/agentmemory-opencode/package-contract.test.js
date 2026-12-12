'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const repoRoot = path.resolve(__dirname, '../..');
const read = (relativePath) => fs.readFileSync(path.join(repoRoot, relativePath), 'utf8');

test('dependency manifest and lock retain the selected upstream package contract', () => {
  const manifest = JSON.parse(read('flakes/agentmemory/pkgs/agentmemory-deps/package.json'));
  const lock = JSON.parse(read('flakes/agentmemory/pkgs/agentmemory-deps/package-lock.json'));

  assert.equal(manifest.name, '@agentmemory/agentmemory');
  assert.equal(manifest.version, '0.9.29');
  assert.equal(manifest.repository.url, 'https://github.com/DWSR/agentmemory');
  assert.equal(manifest.type, 'module');
  assert.equal(manifest.license, 'Apache-2.0');
  assert.equal(manifest.dependencies['iii-sdk'], '0.26.0');
  for (const requiredFile of [
    'dist/', 'plugin/', 'integrations/', 'iii-config.yaml',
    'iii-config.docker.yaml', 'docker-compose.yml', '.env.example',
    'LICENSE', 'README.md', 'AGENTS.md',
  ]) {
    assert.ok(manifest.files.includes(requiredFile), `${requiredFile} is missing from the package manifest`);
  }

  assert.equal(lock.lockfileVersion, 3);
  const lockRoot = lock.packages[''];
  assert.equal(lockRoot.name, manifest.name);
  assert.equal(lockRoot.version, manifest.version);
  assert.equal(lockRoot.license, manifest.license);
  assert.deepEqual(lockRoot.dependencies, manifest.dependencies);
  assert.deepEqual(lockRoot.optionalDependencies, manifest.optionalDependencies);
  assert.deepEqual(lockRoot.devDependencies, manifest.devDependencies);
  assert.deepEqual(lockRoot.engines, manifest.engines);
  assert.deepEqual(lockRoot.bin, manifest.bin);
  assert.equal(lock.packages['node_modules/iii-sdk'].version, '0.26.0');
});

test('the runtime patch keeps iii exporters disabled and BM25 bounds enforced', () => {
  const otel = read('flakes/agentmemory/patches/disable-otel.patch');
  const bm25 = read('flakes/agentmemory/patches/bm25-index-cap.patch');

  assert.match(otel, /enabled: false/);
  assert.match(otel, /metrics_enabled: false/);
  assert.match(otel, /logs_enabled: false/);
  assert.match(bm25, /AGENTMEMORY_BM25_MAX_ENTRIES/);
  assert.match(bm25, /AGENTMEMORY_BM25_PERSIST_MAX_ENTRIES/);
  assert.match(bm25, /this\.entries\.size >= this\.maxEntries/);
  assert.match(bm25, /persistence limit/);
  assert.match(bm25, /evicts the oldest entries/);
});
