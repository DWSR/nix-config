'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

function readJson(variable) {
  const configured = process.env[variable];
  assert.ok(configured, `${variable} must carry the rendered fixture data`);
  return JSON.parse(configured.trim().startsWith('{') ? configured : fs.readFileSync(configured, 'utf8'));
}

function readFile(variable) {
  const configured = process.env[variable];
  assert.ok(configured, `${variable} must carry a fixture path`);
  return fs.readFileSync(configured, 'utf8');
}

const rendered = readJson('PI_MODULE_RENDER');
const { enabled, disabled, agentmemoryDisabled, darwin } = rendered;
const system = process.env.PI_AREA_SYSTEM;
const instructions = readFile('PI_INSTRUCTIONS');
const kiroAgent = readFile('PI_KIRO_AGENT');

function envValues(environment) {
  return Object.fromEntries(
    Object.entries(environment).map(([name, value]) => [
      name,
      value.literal ?? { file: value.file },
    ]),
  );
}

test('enabled rendering uses the active coding-agent API with AgentMemory and SDD interfaces', () => {
  assert.equal(enabled.enable, true);
  assert.ok(enabled.packageNames.includes('pi'), 'the wrapped pi package is installed');
  assert.equal(enabled.hasCsharpLs, system === 'aarch64-linux');
  assert.equal(darwin.hasCsharpLs, false, 'the Darwin-target package set omits csharp-ls');

  assert.match(enabled.rules.path, /\/assets\/instructions\.md$/);
  for (const pattern of [
    /AgentMemory/,
    /retrieve_tools/,
    /memory_(?:recall|smart_search)/,
    /memory_(?:save|lesson_save)/,
    /mcpproxy/,
  ]) {
    assert.match(instructions, pattern);
  }

  assert.deepEqual(envValues(enabled.environment), {
    PI_OFFLINE: 'true',
    PI_SKIP_VERSION_CHECK: 'true',
    PI_CODING_AGENT_DIR: '/Users/pi-fixture/.config/pi/agent',
    PI_CODING_AGENT_SESSION_DIR: '/Users/pi-fixture/.local/state/pi/sessions',
    PI_CACHE_RETENTION: 'long',
    AGENTMEMORY_URL: 'http://127.0.0.1:3111',
    AGENTMEMORY_SECRET: { file: '/tmp/pi-fixture/agentmemory/pi-bearer' },
  });

  assert.equal(enabled.extensions.length, 7);
  assert.match(enabled.extensions[0], /\/lib\/node_modules\/@agentmemory\/agentmemory\/integrations\/pi\/index\.ts$/);
  assert.match(enabled.extensions[1], /pi-mcpproxy-go-[^/]*\/index\.ts$/);
  assert.match(enabled.extensions[2], /pi-subagents-[^/]*\/index\.ts$/);
  assert.match(enabled.extensions[3], /rpiv-todo-[^/]*\/index\.ts$/);
  assert.match(enabled.extensions[4], /rpiv-ask-user-question-[^/]*\/index\.ts$/);
  assert.match(enabled.extensions[5], /ponytail-[^/]*\/pi-extension\/index\.js$/);
  assert.match(enabled.extensions[6], /pi-lens-[^/]*\/dist\/index\.js$/);

  assert.deepEqual(
    enabled.skills.slice(0, 2).map((skill) => path.basename(skill)).sort(),
    ['kiro-alpha', 'kiro-beta'],
  );
  assert.equal(enabled.skills.slice(2).some((skill) => /ponytail-|\/pi-lens-/.test(skill)), true);
  assert.equal(enabled.skills.some((skill) => skill.endsWith('/not-kiro')), false);

  assert.match(enabled.themes[0], /pi-nord-[^/]*\/themes$/);

  assert.equal(enabled.settings.theme, 'nord');
  assert.equal(enabled.settings.subagents.defaultThinking, 'xhigh');
  assert.deepEqual(enabled.settings.subagents.defaultExtensions, enabled.extensions);

  assert.equal(enabled.agentSource, process.env.PI_KIRO_AGENT);
  assert.match(enabled.agentSource, /\/kiro-spec-orchestrator\.md$/);
  assert.match(
    kiroAgent,
    /^---\nname: kiro-spec-orchestrator\nmodel: inherit\nsystemPromptMode: replace\ninheritProjectContext: true\ninheritSkills: true\n/,
  );
  assert.match(kiroAgent, /description: .*kiro-spec-orchestrator/);
  for (const retired of [/^mode:/m, /^permission:/m, /^variant:/m, /^temperature:/m]) {
    assert.doesNotMatch(kiroAgent, retired);
  }

  for (const pattern of [
    /secret_file=\/tmp\/pi-fixture\/agentmemory\/pi-bearer/,
    /secret_dir=\/tmp\/pi-fixture\/agentmemory/,
    /find-generic-password/,
    /-s mcpproxy/,
    /-a fixture-bearer/,
    /-w \/Users\/pi-fixture\/Library\/Keychains\/login\.keychain-db/,
    /umask 077/,
    /chmod 600/,
    /rm -f/,
  ]) {
    assert.match(enabled.activation.data, pattern);
  }
});

test('agentmemory-disabled rendering keeps Pi configuration but drops the bearer activation', () => {
  assert.equal(agentmemoryDisabled.enable, true);
  assert.equal(agentmemoryDisabled.activation, null);
  assert.equal(agentmemoryDisabled.environment.AGENTMEMORY_URL.literal, 'http://127.0.0.1:3111');
  assert.match(agentmemoryDisabled.extensions[0], /\/integrations\/pi\/index\.ts$/);
});

test('disabled rendering contributes no installed Pi files, packages, or activation', () => {
  assert.equal(disabled.enable, false);
  assert.equal(disabled.agentSource, null);
  assert.equal(disabled.activation, null);
  assert.deepEqual(
    disabled.packageNames.filter((name) => /^(pi$|pi-|rpiv-|ponytail-|@)/.test(name)),
    [],
  );
});
