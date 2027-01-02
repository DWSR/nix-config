'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');

const { nixEvalJson, repoRoot } = require('./helpers');

function personalHostExpr() {
  return `
    let
      flake = builtins.getFlake (toString ${repoRoot});
      catalog = flake.inputs.area-litellm.lib.catalog;
      hm = flake.darwinConfigurations."Brandons-MacBook-Pro".config.home-manager.users.brandonmcnama;
      cfg = hm.programs.litellm;
      settings = cfg.settings;
      keychain = hm.home.mcp.keychainSecrets;
      deployments = map
        (entry: {
          model_name = entry.model_name;
          id = entry.model_info.id;
          order = entry.litellm_params.order;
          weight = entry.litellm_params.weight;
          model = entry.litellm_params.model;
          apiBase = entry.litellm_params.api_base or null;
        })
        settings.model_list;
    in
    {
      enable = cfg.enable;
      masterKeyReference = cfg.masterKeyReference;
      providerKeys = cfg.providerKeys;
      keychainNames = builtins.attrNames keychain;
      catalogClientIds = catalog.clientLogicalIds;
      catalogForwarded = catalog.forwardClientHeaders;
      catalogMaxGroupSize = catalog.maxGroupSize;
      inherit deployments;
      forwarded = settings.litellm_settings.model_group_settings.forward_client_headers_to_llm_api;
      router = settings.router_settings;
      settingsJson = builtins.toJSON settings;
    }
  `;
}

const rendered = process.env.LITELLM_HOST_RENDER_FILE
  ? JSON.parse(fs.readFileSync(process.env.LITELLM_HOST_RENDER_FILE, 'utf8'))
  : nixEvalJson(personalHostExpr());

const servedIds = [...new Set(rendered.deployments.map((entry) => entry.model_name))].sort();
const byId = new Map(rendered.deployments.map((deployment) => [deployment.id, deployment]));
const groups = new Map();
for (const deployment of rendered.deployments) {
  groups.set(deployment.model_name, [...(groups.get(deployment.model_name) ?? []), deployment]);
}

test('the personal host runs the launchd LiteLLM agent', () => {
  assert.equal(rendered.enable, true);

  const keychain = new Set(rendered.keychainNames);
  assert.equal(rendered.masterKeyReference, 'litellm-master-key');
  assert.ok(keychain.has(rendered.masterKeyReference));
  // Every provider key the catalog references must resolve from the
  // Keychain, or the mounting deployments fail per request.
  for (const [envName, secretName] of Object.entries(rendered.providerKeys)) {
    assert.ok(keychain.has(secretName), `${envName} -> ${secretName} is not a keychain secret`);
  }
  assert.equal(rendered.providerKeys.OPENCODE_API_KEY, 'opencode-api-key');
});

test('the host serves the catalog client ids and nothing gateway-only', () => {
  assert.deepEqual(servedIds, [...rendered.catalogClientIds].sort());
  assert.equal(servedIds.includes('gpt-6-luna-decisions'), false);
});

test('the ChatGPT subscription answers before the OpenCode Go fallback', () => {
  const unified = groups.get('gpt-6-luna');
  assert.deepEqual(
    unified.map((deployment) => deployment.id).sort(),
    ['gpt-6-luna@chatgpt', 'gpt-6-luna@opencode-go'],
  );

  // Lower order wins: the subscription is placement tier 1, Go is tier 2, so
  // Go answers only when the subscription fails or cools down.
  assert.equal(byId.get('gpt-6-luna@chatgpt').order, 1);
  assert.equal(byId.get('gpt-6-luna@opencode-go').order, 2);

  // Each sibling wires to its own upstream: the ChatGPT OAuth route carries
  // no base URL, the Go sibling points at the Go gateway.
  assert.equal(byId.get('gpt-6-luna@chatgpt').model, 'chatgpt/gpt-6-luna');
  assert.equal(byId.get('gpt-6-luna@chatgpt').apiBase, null);
  assert.equal(byId.get('gpt-6-luna@opencode-go').apiBase, 'https://opencode.ai/zen/go/v1');

  // No other served id may sit above the subscription or below Go.
  for (const deployment of rendered.deployments) {
    assert.ok(
      deployment.order === 1 || deployment.order === 2,
      `${deployment.id} has unexpected order ${deployment.order}`,
    );
  }
});

test('the GPT-6.2 Sol and Astra entries are subscription-only', () => {
  for (const id of ['gpt-6.2-sol', 'gpt-6.2-astra']) {
    const deployments = groups.get(id);
    assert.deepEqual(
      deployments.map((deployment) => deployment.id),
      [`${id}@chatgpt`],
      `${id} must be served only by the ChatGPT subscription (OpenCode Go does not include it)`,
    );
    assert.equal(deployments[0].order, 1);
    assert.equal(deployments[0].apiBase, null);
  }
});

test('the OpenCode Go GLM, Kimi, and DeepSeek variants are served', () => {
  const goOnly = [
    'deepseek-v4.1-flash',
    'deepseek-v4-pro',
    'glm-5.3',
    'glm-5.3-flash',
    'glm-5.4',
    'kimi-k3',
    'kimi-k3.1-pro',
  ];

  for (const id of goOnly) {
    const deployments = groups.get(id) ?? [];
    assert.ok(deployments.length > 0, `${id} is not served`);
    for (const deployment of deployments) {
      assert.equal(deployment.apiBase, 'https://opencode.ai/zen/go/v1', `${deployment.id} is not on Go`);
    }
  }
});

test('placement, affinity, and failover match the guest gateway', () => {
  assert.deepEqual(rendered.router, {
    routing_strategy: 'simple-shuffle',
    optional_pre_call_checks: ['session_affinity'],
    deployment_affinity_ttl_seconds: 21600,
    num_retries: 0,
    enable_weighted_failover: true,
    allowed_fails: 0,
    cooldown_time: 60,
    max_fallbacks: rendered.catalogMaxGroupSize - 1,
  });

  // Go/Zen reject requests without the forwarded client session header, so
  // the forwarding list is the catalog's, restricted to the served ids.
  assert.deepEqual(
    [...rendered.forwarded].sort(),
    rendered.catalogForwarded.filter((id) => servedIds.includes(id)).sort(),
  );
  // Every Go-backed id forwards, and nothing else does.
  for (const [logicalId, deployments] of groups) {
    const onGo = deployments.some((deployment) => (deployment.apiBase ?? '').includes('opencode.ai'));
    assert.equal(
      rendered.forwarded.includes(logicalId),
      onGo,
      `${logicalId} forwarding does not match its upstreams`,
    );
  }
});

test('the served config carries no secret material', () => {
  assert.doesNotMatch(rendered.settingsJson, /sk-/);
  assert.doesNotMatch(rendered.settingsJson, /placeholder/);
  assert.match(rendered.settingsJson, /"model_name":"gpt-6-luna"/);
  assert.match(rendered.settingsJson, /os\.environ\/OPENCODE_API_KEY/);
});
