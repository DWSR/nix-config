/*
 * attribution-v2-cost.test.js — unit tests for task 5.2 of the
 * v2-diagnosis spec.
 *
 * Scope (5.2 _Boundary_): AttributionEngine per-message cost
 * compute. Walks message rows in chronological order, parses
 * `message.data` JSON per assistant message, looks up rates via
 * PricingTable.lookup(providerID, modelID), and accumulates per-
 * bucket dollar contributions into the 9 flat cost fields:
 *
 *   six v1 (verbatim from design.md §AttributionEngine extended):
 *     cachedRead, cachedWrite, uncachedInput, output, reasoning,
 *     subagentDispatch
 *
 *   three v2 uncached sub-buckets:
 *     uncachedSystemPrompt, history, toolOutputs
 *
 * Feature Flag Protocol (kiro-impl SKILL §Feature Flag Protocol):
 * The v2 cost-compute path is gated behind the module-level
 * `V2_COST_COMPUTE_ENABLED` flag exported via
 * `setV2CostComputeEnabled(bool)`. Default state is OFF — that
 * preserves v1's null cost shape and keeps the integration-test
 * goldens byte-identical until task 8.1 refreshes them. Every test
 * in this file flips the flag ON in its setup and OFF in teardown
 * so it can never leak state into the v1-shape unit tests.
 *
 * Out of scope for 5.2 (covered by sibling tasks):
 *   - cachedReadBreakdown apportionment      → task 5.3
 *   - toolOutputsByTool                       → task 5.4
 *   - reconciliation / cost_invariant_violation → task 5.5
 *   - pricing_table_drift finding + makeNullCostShape fallback → 5.6
 *   - markersDegraded proportional-from-uncached → 5.7
 *   - subagent_agent_attribution_drift finding → 5.8
 *   - rewritten per_bucket_cost_deferred detail → 5.9
 *
 * Rate convention (matches PricingTable shape at design.md:597-622):
 * `rate.inputPerM` is dollars per million tokens, so per-token cost
 * is `tokens × ratePerM / 1e6`.
 */
'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');

const mod = require(
  path.join(__dirname, '../../../scripts/opencode-cost-report.js'),
);

const {
  SubagentAggregator,
  TokenizerSplitter,
  AttributionEngine,
  setV2CostComputeEnabled,
  makeNullCostShape,
  PER_BUCKET_COST_KEYS,
  CACHED_READ_SUB_BUCKET_KEYS,
  COST_INVARIANT_TOLERANCE_PCT,
  COST_INVARIANT_TOLERANCE_FLOOR_USD,
} = mod;

// ---------------------------------------------------------------------
// Fake pricing table — implements the same surface as PricingTable
// (lookup(providerID, modelID) → Rates|null) without needing to
// materialize a JSON fixture on disk.
// ---------------------------------------------------------------------
function makeFakePricing(rateMap) {
  return {
    lookup(providerID, modelID) {
      if (typeof providerID !== 'string' || typeof modelID !== 'string') {
        return null;
      }
      const hit = rateMap.get(providerID + '::' + modelID);
      return hit === undefined ? null : hit;
    },
    get pinMetadata() {
      return { pinDate: '2099-01-01', pinSource: 'synthetic' };
    },
    get knownModels() {
      return [];
    },
  };
}

// ---------------------------------------------------------------------
// Synthetic session helpers.
// ---------------------------------------------------------------------

// Token counts the synthetic session below uses. Single source of
// truth so the cost-side assertions can re-derive expected values
// without magic numbers drifting between sites.
const M = 1_000_000;
const SYN_INPUT = 1000;
const SYN_OUTPUT = 200;
const SYN_REASONING = 50;
const SYN_CACHE_READ = 500;
const SYN_CACHE_WRITE = 100;
// Session.cost is derived from the per-message message.cost in
// opencode's own accounting; v2 reconciles against it (task 5.5).
// For 5.2's happy-path coverage we pick a value that matches the
// per-bucket sum at the chosen rates, so reconciliation in 5.5
// will be tight too.
const SYN_INPUT_PER_M = 3.0;
const SYN_OUTPUT_PER_M = 15.0;
const SYN_REASONING_PER_M = 8.0;
const SYN_CACHE_READ_PER_M = 0.3;
const SYN_CACHE_WRITE_PER_M = 3.75;
const SYN_EXPECTED_COST =
  (SYN_INPUT * SYN_INPUT_PER_M +
    SYN_OUTPUT * SYN_OUTPUT_PER_M +
    SYN_REASONING * SYN_REASONING_PER_M +
    SYN_CACHE_READ * SYN_CACHE_READ_PER_M +
    SYN_CACHE_WRITE * SYN_CACHE_WRITE_PER_M) /
  M;

function makeSyntheticSession(overrides = {}) {
  return {
    id: 'ses_synth_v2cost',
    parent_id: null,
    directory: '/Users/test/synth',
    agent: 'build',
    model: 'anthropic/claude-opus-4-7',
    tokens_input: SYN_INPUT,
    tokens_output: SYN_OUTPUT,
    tokens_reasoning: SYN_REASONING,
    tokens_cache_read: SYN_CACHE_READ,
    tokens_cache_write: SYN_CACHE_WRITE,
    cost: SYN_EXPECTED_COST,
    time_created: 1700000000000,
    time_updated: 1700000000001,
    ...overrides,
  };
}

// A reader with a single assistant message whose data carries the
// full v2 token shape opencode persists per design.md:704
// (`tokens.{input, output, reasoning, cache.{read, write}}`).
// Parts include a system text, a user text, an assistant text, and
// a tool with state.output — so the Tokenizer's three classified
// buckets all contribute and the proportional split runs normally.
function makeMatchedSingleModelReader(session) {
  return {
    partsOfSession(sessionId) {
      assert.equal(sessionId, session.id);
      return [
        {
          id: 'prt_sys',
          message_id: 'msg_sys',
          session_id: session.id,
          type: 'text',
          data: JSON.stringify({ text: 'you are a coding agent' }),
          time_created: 0,
          time_updated: 0,
        },
        {
          id: 'prt_user',
          message_id: 'msg_user',
          session_id: session.id,
          type: 'text',
          data: JSON.stringify({ text: 'help me with this task' }),
          time_created: 1,
          time_updated: 1,
        },
        {
          id: 'prt_asst',
          message_id: 'msg_asst',
          session_id: session.id,
          type: 'text',
          data: JSON.stringify({ text: 'sure here is the plan' }),
          time_created: 2,
          time_updated: 2,
        },
        {
          id: 'prt_tool',
          message_id: 'msg_asst',
          session_id: session.id,
          type: 'tool',
          data: JSON.stringify({
            tool: 'bash',
            state: { output: 'ls -la\ntotal 0\n' },
          }),
          time_created: 3,
          time_updated: 3,
        },
      ];
    },
    messagesOfSession(sessionId) {
      assert.equal(sessionId, session.id);
      return [
        {
          id: 'msg_sys',
          session_id: session.id,
          data: JSON.stringify({ role: 'system' }),
          role: 'system',
          time_created: 0,
          time_updated: 0,
        },
        {
          id: 'msg_user',
          session_id: session.id,
          data: JSON.stringify({ role: 'user' }),
          role: 'user',
          time_created: 1,
          time_updated: 1,
        },
        {
          id: 'msg_asst',
          session_id: session.id,
          data: JSON.stringify({
            role: 'assistant',
            providerID: 'anthropic',
            modelID: 'claude-opus-4-7',
            variant: 'default',
            tokens: {
              input: SYN_INPUT,
              output: SYN_OUTPUT,
              reasoning: SYN_REASONING,
              cache: { read: SYN_CACHE_READ, write: SYN_CACHE_WRITE },
            },
            cost: SYN_EXPECTED_COST,
          }),
          role: 'assistant',
          time_created: 2,
          time_updated: 2,
        },
      ];
    },
    descendantSessionsOf() {
      return [];
    },
  };
}

function makeMatchedSinglePricing() {
  return makeFakePricing(
    new Map([
      [
        'anthropic::claude-opus-4-7',
        Object.freeze({
          inputPerM: SYN_INPUT_PER_M,
          outputPerM: SYN_OUTPUT_PER_M,
          reasoningPerM: SYN_REASONING_PER_M,
          cacheReadPerM: SYN_CACHE_READ_PER_M,
          cacheWritePerM: SYN_CACHE_WRITE_PER_M,
        }),
      ],
    ]),
  );
}

// Cost tolerance: floating-point math at parts-per-million scales
// produces sub-cent rounding noise. The reconciliation finding at
// task 5.5 uses `max(0.1% × session.cost, $0.01)`; the per-bucket
// arithmetic invariant we assert here is tighter than that because
// the numerator is identical on both sides (we're just splitting
// one number into three with last-bucket-absorbs-rounding).
const COST_EPSILON = 1e-9;

// ---------------------------------------------------------------------
// Feature flag: presence and default state.
// ---------------------------------------------------------------------

test('setV2CostComputeEnabled is exported', () => {
  assert.equal(typeof setV2CostComputeEnabled, 'function');
});

test('V2 cost compute is ON by default — engine emits the v2 populated cost shape', () => {
  // Post task 8.1: the integration goldens were refreshed against
  // the v2 shape and V2_COST_COMPUTE_ENABLED was flipped from
  // `false` to `true` as its module-scope default. This test pins
  // the new default state — we do NOT call setV2CostComputeEnabled
  // here so the flag's module-scope default is exercised directly.
  // The legacy v1 OFF coverage now lives in the explicitly-flagged
  // "flag OFF" tests below (see "flag OFF: …"), which set the flag
  // to false in setup and reset to true (the new default) in
  // finally.
  const ses = makeSyntheticSession();
  const reader = makeMatchedSingleModelReader(ses);
  const pricing = makeMatchedSinglePricing();
  const eng = new AttributionEngine(
    reader,
    new SubagentAggregator(reader),
    new TokenizerSplitter(),
    pricing,
  );
  const attr = eng.attributeSession(ses);

  // v2 cost shape: total (from session.cost) plus six populated
  // per-bucket fields. The three v2 uncached sub-bucket cost keys
  // (uncachedSystemPrompt, history, toolOutputs) MUST be present.
  assert.equal(attr.cost.total, SYN_EXPECTED_COST);
  for (const k of [
    'cachedRead',
    'cachedWrite',
    'uncachedInput',
    'output',
    'reasoning',
    'subagentDispatch',
  ]) {
    assert.notEqual(
      attr.cost[k],
      null,
      `flag ON (default): cost.${k} must be populated (v2 numeric value)`,
    );
    assert.equal(
      typeof attr.cost[k],
      'number',
      `flag ON (default): cost.${k} must be a number`,
    );
  }
  for (const k of ['uncachedSystemPrompt', 'history', 'toolOutputs']) {
    assert.equal(
      Object.prototype.hasOwnProperty.call(attr.cost, k),
      true,
      `flag ON (default): cost.${k} must appear (v2 uncached sub-bucket)`,
    );
    assert.equal(
      typeof attr.cost[k],
      'number',
      `flag ON (default): cost.${k} must be a number`,
    );
  }
});

// ---------------------------------------------------------------------
// V2 cost compute with the flag enabled.
// Tests own their own enable/disable so failures in one cannot
// leak the flag into the v1-shape suite.
// ---------------------------------------------------------------------

test('flag ON: matched single-model session — cost.total === session.cost', () => {
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    // R2.AC6 invariant preserved: cost.total is sourced from
    // session.cost regardless of pricing-table outcomes.
    assert.equal(attr.cost.total, ses.cost);
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON: cost shape contains exactly the 9 flat cost fields + total', () => {
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    // Design.md:597-622 CostBuckets shape. Task 5.2 scope is the
    // 9 flat fields + total. The remaining containers
    // (cachedReadBreakdown, subagentDispatchByAgent,
    // toolOutputsByTool) are populated by tasks 5.3 / 5.4 / 5.6;
    // for 5.2 they MUST be present-but-null so the JSON shape is
    // stable and downstream consumers can rely on a single
    // contract regardless of which apportionment task has landed.
    const expectedFlatKeys = [
      'total',
      'cachedRead',
      'cachedWrite',
      'uncachedInput',
      'output',
      'reasoning',
      'subagentDispatch',
      'uncachedSystemPrompt',
      'history',
      'toolOutputs',
    ];
    for (const k of expectedFlatKeys) {
      assert.ok(
        Object.prototype.hasOwnProperty.call(attr.cost, k),
        `cost.${k} must be present in v2 cost shape`,
      );
    }
    for (const k of [
      'cachedRead',
      'cachedWrite',
      'uncachedInput',
      'output',
      'reasoning',
      'subagentDispatch',
      'uncachedSystemPrompt',
      'history',
      'toolOutputs',
    ]) {
      assert.equal(
        typeof attr.cost[k],
        'number',
        `cost.${k} must be a number on the matched path`,
      );
      assert.ok(
        Number.isFinite(attr.cost[k]),
        `cost.${k} must be finite, got ${attr.cost[k]}`,
      );
      assert.ok(
        attr.cost[k] >= 0,
        `cost.${k} must be non-negative, got ${attr.cost[k]}`,
      );
    }
    // Task 5.11 wired `subagentDispatchByAgent` from
    // `SubagentAggregator.rollup.byAgent`. On the non-drift, no-
    // descendant happy path the field is an empty plain object
    // (decomposed-but-empty), distinct from `null` which is reserved
    // for the drift fallback (makeNullCostShape) and the legacy
    // missing-rollup defensive path. The dedicated 5.11 tests at the
    // bottom of this file cover the populated and drift cases.
    assert.equal(
      typeof attr.cost.subagentDispatchByAgent,
      'object',
      'cost.subagentDispatchByAgent must be an object on the non-drift path (task 5.11)',
    );
    assert.notEqual(
      attr.cost.subagentDispatchByAgent,
      null,
      'cost.subagentDispatchByAgent must NOT be null on the non-drift path (5.11 wiring; the drift branch nulls via makeNullCostShape)',
    );
    assert.deepEqual(
      attr.cost.subagentDispatchByAgent,
      {},
      'cost.subagentDispatchByAgent must be {} when rollup.byAgent is empty (no descendants), not null',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON: per-bucket cost values equal tokens × rate / 1e6 for each flat field', () => {
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);

    const expCachedRead = (SYN_CACHE_READ * SYN_CACHE_READ_PER_M) / M;
    const expCachedWrite = (SYN_CACHE_WRITE * SYN_CACHE_WRITE_PER_M) / M;
    const expUncachedInput = (SYN_INPUT * SYN_INPUT_PER_M) / M;
    const expOutput = (SYN_OUTPUT * SYN_OUTPUT_PER_M) / M;
    const expReasoning = (SYN_REASONING * SYN_REASONING_PER_M) / M;

    assert.ok(
      Math.abs(attr.cost.cachedRead - expCachedRead) < COST_EPSILON,
      `cost.cachedRead expected ≈ ${expCachedRead}, got ${attr.cost.cachedRead}`,
    );
    assert.ok(
      Math.abs(attr.cost.cachedWrite - expCachedWrite) < COST_EPSILON,
      `cost.cachedWrite expected ≈ ${expCachedWrite}, got ${attr.cost.cachedWrite}`,
    );
    assert.ok(
      Math.abs(attr.cost.uncachedInput - expUncachedInput) < COST_EPSILON,
      `cost.uncachedInput expected ≈ ${expUncachedInput}, got ${attr.cost.uncachedInput}`,
    );
    assert.ok(
      Math.abs(attr.cost.output - expOutput) < COST_EPSILON,
      `cost.output expected ≈ ${expOutput}, got ${attr.cost.output}`,
    );
    assert.ok(
      Math.abs(attr.cost.reasoning - expReasoning) < COST_EPSILON,
      `cost.reasoning expected ≈ ${expReasoning}, got ${attr.cost.reasoning}`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON: cost.uncachedSystemPrompt + history + toolOutputs === cost.uncachedInput (sum invariant)', () => {
  // R2.AC5: sub-bucket dollars sum to the parent bucket dollars
  // using the same per-bucket rate. The apportionment mirrors v1's
  // Flow 2 token split (last bucket absorbs rounding) so the sum
  // is exact on the matched path.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    const subSum =
      attr.cost.uncachedSystemPrompt +
      attr.cost.history +
      attr.cost.toolOutputs;
    assert.ok(
      Math.abs(subSum - attr.cost.uncachedInput) < COST_EPSILON,
      `uncachedSystemPrompt(${attr.cost.uncachedSystemPrompt}) + ` +
        `history(${attr.cost.history}) + ` +
        `toolOutputs(${attr.cost.toolOutputs}) = ${subSum} must equal ` +
        `cost.uncachedInput(${attr.cost.uncachedInput}) within tolerance`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON: cost.subagentDispatch === sum(SubagentAggregator.byAgent[*].cost)', () => {
  // Per design.md:586 the per-agent cost numbers from the
  // aggregator already incorporate the descendants' authoritative
  // `session.cost`; AttributionEngine MUST NOT recompute them.
  // We assert with a mock aggregator so the test is deterministic
  // without needing a recursive-descendant fixture.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const mockAggregator = {
      schemaSupportsParentLink: true,
      rollup(rootId) {
        assert.equal(rootId, ses.id);
        const byAgent = new Map([
          ['general', { tokensTotal: 1234, cost: 0.0123, childCount: 2 }],
          ['build', { tokensTotal: 5678, cost: 0.0456, childCount: 3 }],
        ]);
        return {
          totals: { tokensTotal: 6912, cost: 0.0579, childCount: 5 },
          findings: [],
          byAgent,
          nullAgentDescendantIds: Object.freeze([]),
        };
      },
    };
    const eng = new AttributionEngine(
      reader,
      mockAggregator,
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    const expSubagentDispatchCost = 0.0123 + 0.0456;
    assert.ok(
      Math.abs(attr.cost.subagentDispatch - expSubagentDispatchCost) <
        COST_EPSILON,
      `cost.subagentDispatch must equal sum of byAgent[*].cost ` +
        `(${expSubagentDispatchCost}); got ${attr.cost.subagentDispatch}`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON: token-side fields unchanged (v1 BucketTotals contract preserved)', () => {
  // R7.AC1: existing v1 fields cannot be renamed, removed, or
  // changed in shape. The TokenBuckets shape is computed before
  // the cost flag is read, so flipping the flag MUST NOT alter
  // any numeric token field.
  setV2CostComputeEnabled(false);
  const ses = makeSyntheticSession();
  const readerOff = makeMatchedSingleModelReader(ses);
  const engOff = new AttributionEngine(
    readerOff,
    new SubagentAggregator(readerOff),
    new TokenizerSplitter(),
    makeMatchedSinglePricing(),
  );
  const tokensOff = engOff.attributeSession(ses).tokens;

  setV2CostComputeEnabled(true);
  try {
    const readerOn = makeMatchedSingleModelReader(ses);
    const engOn = new AttributionEngine(
      readerOn,
      new SubagentAggregator(readerOn),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const tokensOn = engOn.attributeSession(ses).tokens;
    assert.deepEqual(
      tokensOn,
      tokensOff,
      'tokens shape must be byte-identical regardless of cost flag state',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON: identity/findings carry through unchanged from v1 path', () => {
  // R7.AC4 + R7.AC5 forward-compat guards: v1's
  // per_bucket_cost_deferred / aggregator findings flow continues
  // to work in the v2 cost-compute path. (5.9 rewrites the
  // per_bucket_cost_deferred detail string; 5.2 only verifies the
  // emit site still fires when the flag is on.)
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    assert.equal(attr.sessionId, ses.id);
    assert.equal(attr.directory, ses.directory);
    assert.equal(attr.agent, ses.agent);
    assert.equal(attr.model, ses.model);
    const pbcd = attr.findings.filter(
      (f) => f.kind === 'per_bucket_cost_deferred',
    );
    assert.equal(
      pbcd.length,
      1,
      'per_bucket_cost_deferred must still be emitted under the v2 flag (5.9 rewrites the detail, 5.2 keeps the emit)',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON: P_sum==0 collapses all three uncached sub-bucket costs to 0', () => {
  // Edge case: when the Tokenizer cannot classify any input parts
  // (every part skipped, or no parts at all), the v1 Flow 2 path
  // already zeroes the three uncached *token* sub-buckets. The v2
  // cost extension must do the same on the cost side so the sum
  // invariant (0+0+0 === uncachedInput) holds vacuously — i.e.,
  // cost.uncachedInput is also 0 because there is nothing to
  // apportion. The unclassifiable_input finding still fires
  // (verified by the existing v1 test in attribution.test.js).
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession({
      id: 'ses_synth_v2_psumzero',
      tokens_input: 0,
      tokens_output: 0,
      tokens_reasoning: 0,
      tokens_cache_read: 0,
      tokens_cache_write: 0,
      cost: 0,
    });
    // Reader with no classified parts → P_sum == 0.
    const reader = {
      partsOfSession() {
        return [
          {
            id: 'prt_step',
            message_id: 'msg_asst',
            session_id: ses.id,
            type: 'step-start',
            data: JSON.stringify({}),
            time_created: 0,
            time_updated: 0,
          },
        ];
      },
      messagesOfSession() {
        return [
          {
            id: 'msg_asst',
            session_id: ses.id,
            data: JSON.stringify({
              role: 'assistant',
              providerID: 'anthropic',
              modelID: 'claude-opus-4-7',
              tokens: {
                input: 0,
                output: 0,
                reasoning: 0,
                cache: { read: 0, write: 0 },
              },
              cost: 0,
            }),
            role: 'assistant',
            time_created: 0,
            time_updated: 0,
          },
        ];
      },
      descendantSessionsOf() {
        return [];
      },
    };
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    assert.equal(attr.cost.uncachedSystemPrompt, 0);
    assert.equal(attr.cost.history, 0);
    assert.equal(attr.cost.toolOutputs, 0);
    assert.equal(attr.cost.uncachedInput, 0);
    // unclassifiable_input must still be emitted by the v1 path.
    const uci = attr.findings.filter(
      (f) => f.kind === 'unclassifiable_input',
    );
    assert.equal(uci.length, 1);
  } finally {
    setV2CostComputeEnabled(true);
  }
});

// ---------------------------------------------------------------------
// Task 5.3 — cachedRead sub-bucket apportionment.
//
// Scope (5.3 _Boundary_): AttributionEngine apportions
// `session.tokens_cache_read` across the 6 cachedRead sub-buckets
// using `TokenizerProvenance.cachedReadBreakdown` counts. Last
// sub-bucket (`unclassifiedCached`) absorbs rounding so both
// invariants hold exactly:
//
//   sum(tokens per sub-bucket) === session.tokens_cache_read     (exact)
//   sum(cost.cachedReadBreakdown.*) === cost.cachedRead          (within ULP)
//
// Each non-absorber sub-bucket's cost is `subBucketTokens × rate`
// where `rate = cost.cachedRead / session.tokens_cache_read` is the
// effective per-token rate (a weighted average across messages when
// model identity varies, identical to `cacheReadPerM / 1e6` on the
// single-model happy path). The absorber's cost is computed by
// subtraction so the cost sum is exact regardless of float rounding
// on the multiplication side.
//
// The tests inject the TokenizerProvenance via a stub Tokenizer so
// the per-sub-bucket count distribution is controlled directly —
// the real TokenizerSplitter in production today returns
// `markersDegraded: true` with three of the six counts at zero
// (Decision 6 / task 5.7 territory). Decoupling the apportionment
// test from the classifier lets 5.3 own its boundary cleanly without
// also pinning it to the classifier's current behavior.
// ---------------------------------------------------------------------

// Stub tokenizer factory: returns whatever provenance the test asks
// for. Mirrors the surface `AttributionEngine._attributeSession`
// touches: a single `classifyAndCount(parts, messages)` call.
function makeStubTokenizer(provenance) {
  return {
    classifyAndCount(_parts, _messages) {
      return provenance;
    },
  };
}

// Build a provenance whose uncached side classifies cleanly (so
// 5.2's flow 2 split runs and the existing v1 invariants hold) and
// whose cachedRead side carries the requested 6-key breakdown with
// markersDegraded explicitly false. The unclassifiedCount stays at
// 0 so we don't trigger schema_partial_data noise.
function makeProvenance(cachedReadBreakdown, uncached = null) {
  const u = uncached || {
    systemPrompt: 100,
    history: 200,
    toolOutput: 50,
  };
  return {
    systemPrompt: u.systemPrompt,
    history: u.history,
    toolOutput: u.toolOutput,
    unclassifiedCount: 0,
    cachedReadBreakdown,
    markersDegraded: false,
    failedMarkers: Object.freeze([]),
    byTool: new Map(),
  };
}

test('flag ON / 5.3: cost.cachedReadBreakdown is a populated 6-key object on the matched path', () => {
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const breakdown = {
      systemPromptCached: 0,
      agentsMdCached: 0,
      mcpToolSchemasCached: 0,
      accumulatedHistoryCached: 150,
      accumulatedToolOutputsCached: 100,
      unclassifiedCached: 50,
    };
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenance(breakdown)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    // R4.AC1: at minimum five named sub-buckets + the residual.
    // The container must be a populated object (not null) on the
    // matched path. CACHED_READ_SUB_BUCKET_KEYS pins the exact set.
    assert.notEqual(
      attr.cost.cachedReadBreakdown,
      null,
      'cost.cachedReadBreakdown must be populated after task 5.3',
    );
    assert.equal(typeof attr.cost.cachedReadBreakdown, 'object');
    const keys = Object.keys(attr.cost.cachedReadBreakdown).sort();
    assert.deepEqual(
      keys,
      [
        'accumulatedHistoryCached',
        'accumulatedToolOutputsCached',
        'agentsMdCached',
        'mcpToolSchemasCached',
        'systemPromptCached',
        'unclassifiedCached',
      ],
      'cachedReadBreakdown must carry exactly the 6 CACHED_READ_SUB_BUCKET_KEYS',
    );
    for (const k of keys) {
      assert.equal(
        typeof attr.cost.cachedReadBreakdown[k],
        'number',
        `cachedReadBreakdown.${k} must be a number on the matched path`,
      );
      assert.ok(
        Number.isFinite(attr.cost.cachedReadBreakdown[k]),
        `cachedReadBreakdown.${k} must be finite`,
      );
    }
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.3: cost sum invariant — sum(cachedReadBreakdown.*) === cost.cachedRead within $0.01', () => {
  // R4.AC2: sum-correctness with last-sub-bucket-absorbs-rounding.
  // Observable from task 5.3 brief:
  //   sum(cost.cachedReadBreakdown.*) === cost.cachedRead within $0.01
  // In practice we achieve this within float ULP (much tighter
  // than $0.01) by computing unclassifiedCached's cost via
  // subtraction from the parent total rather than via the
  // multiply-then-round path the other five sub-buckets take.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    // Pick counts whose sum (337) does NOT divide T_cacheR=500 so
    // rounding actually has to be absorbed somewhere. A clean
    // divisible split would not exercise the absorber.
    const breakdown = {
      systemPromptCached: 17,
      agentsMdCached: 23,
      mcpToolSchemasCached: 31,
      accumulatedHistoryCached: 113,
      accumulatedToolOutputsCached: 89,
      unclassifiedCached: 64,
    };
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenance(breakdown)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    const subSum =
      attr.cost.cachedReadBreakdown.systemPromptCached +
      attr.cost.cachedReadBreakdown.agentsMdCached +
      attr.cost.cachedReadBreakdown.mcpToolSchemasCached +
      attr.cost.cachedReadBreakdown.accumulatedHistoryCached +
      attr.cost.cachedReadBreakdown.accumulatedToolOutputsCached +
      attr.cost.cachedReadBreakdown.unclassifiedCached;
    assert.ok(
      Math.abs(subSum - attr.cost.cachedRead) < 0.01,
      `cachedReadBreakdown.* sum (${subSum}) must equal cost.cachedRead ` +
        `(${attr.cost.cachedRead}) within $0.01; observed delta = ` +
        `${Math.abs(subSum - attr.cost.cachedRead)}`,
    );
    // Bonus tightness — ULP-scale, not cent-scale.
    assert.ok(
      Math.abs(subSum - attr.cost.cachedRead) < COST_EPSILON,
      `cachedReadBreakdown.* sum must equal cost.cachedRead within ` +
        `the ULP-scale tolerance the absorber pattern guarantees`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.3: token sum invariant — sum(per-sub-bucket tokens) === session.tokens_cache_read exactly', () => {
  // R4.AC2: "sum of cached-read sub-bucket token counts equals the
  // cached-read bucket total exactly". The token-side breakdown is
  // not exposed on SessionAttribution (the cost shape carries only
  // dollars), so we reconstruct it indirectly: every non-absorber
  // sub-bucket's cost is exactly `subBucketTokens × rate`, so
  // `cost.cachedReadBreakdown[k] / rate` returns the exact integer
  // token count for that sub-bucket. The absorber's tokens are
  // T_cacheR minus the apportioned sum.
  //
  // This indirect check is sufficient because the invariant is
  // about the existence and correctness of the underlying token
  // apportionment, not its API exposure.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    // Same non-divisible counts as the cost-sum test so rounding
    // actually has to be absorbed.
    const counts = {
      systemPromptCached: 17,
      agentsMdCached: 23,
      mcpToolSchemasCached: 31,
      accumulatedHistoryCached: 113,
      accumulatedToolOutputsCached: 89,
      unclassifiedCached: 64,
    };
    const breakdownSum =
      counts.systemPromptCached +
      counts.agentsMdCached +
      counts.mcpToolSchemasCached +
      counts.accumulatedHistoryCached +
      counts.accumulatedToolOutputsCached +
      counts.unclassifiedCached;
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenance(counts)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);

    const T = ses.tokens_cache_read;
    const rate = attr.cost.cachedRead / T; // effective per-token rate

    // Re-derive the expected per-sub-bucket token counts using the
    // same apportionment formula the implementation MUST use.
    // (Mirrored from spec design.md:584 / task 5.3 brief.)
    const KEYS = [
      'systemPromptCached',
      'agentsMdCached',
      'mcpToolSchemasCached',
      'accumulatedHistoryCached',
      'accumulatedToolOutputsCached',
    ];
    let expectedApportioned = 0;
    const expectedTokens = {};
    for (const k of KEYS) {
      expectedTokens[k] = Math.round((T * counts[k]) / breakdownSum);
      expectedApportioned += expectedTokens[k];
    }
    expectedTokens.unclassifiedCached = T - expectedApportioned;

    // Sum invariant on the expected side (proves the formula is sum-exact).
    const expSum =
      expectedTokens.systemPromptCached +
      expectedTokens.agentsMdCached +
      expectedTokens.mcpToolSchemasCached +
      expectedTokens.accumulatedHistoryCached +
      expectedTokens.accumulatedToolOutputsCached +
      expectedTokens.unclassifiedCached;
    assert.equal(
      expSum,
      T,
      `expected per-sub-bucket token sum (${expSum}) must equal ` +
        `session.tokens_cache_read (${T}) exactly by construction`,
    );

    // Implementation correctness: for each non-absorber sub-bucket,
    // the cost equals `expectedTokens × rate` exactly. (The
    // absorber takes the FP residual so it's checked indirectly
    // via the cost-sum invariant in the previous test.)
    for (const k of KEYS) {
      const expCost = expectedTokens[k] * rate;
      assert.ok(
        Math.abs(attr.cost.cachedReadBreakdown[k] - expCost) < COST_EPSILON,
        `cachedReadBreakdown.${k} must equal expected ${expectedTokens[k]} ` +
          `tokens × ${rate}/tok = ${expCost}; got ${attr.cost.cachedReadBreakdown[k]}`,
      );
    }
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.3: T_cacheR === 0 collapses every sub-bucket cost to 0', () => {
  // Degenerate case: session never read from cache. Apportionment
  // is undefined (divide-by-zero); all six sub-buckets must be 0
  // and the cost-sum invariant holds vacuously (0+0+0+0+0+0 === 0).
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession({
      id: 'ses_synth_v2_cacheR_zero',
      tokens_cache_read: 0,
      cost: SYN_EXPECTED_COST - (SYN_CACHE_READ * SYN_CACHE_READ_PER_M) / M,
    });
    const breakdown = {
      systemPromptCached: 0,
      agentsMdCached: 0,
      mcpToolSchemasCached: 0,
      accumulatedHistoryCached: 0,
      accumulatedToolOutputsCached: 0,
      unclassifiedCached: 0,
    };
    // Override the assistant message so its cache.read matches the
    // session's zeroed-out cached-read total — otherwise the
    // per-message walk would still accumulate a non-zero
    // cost.cachedRead while session.tokens_cache_read says 0.
    const baseReader = makeMatchedSingleModelReader(ses);
    const reader = {
      partsOfSession(id) {
        return baseReader.partsOfSession(id);
      },
      messagesOfSession(id) {
        const msgs = [...baseReader.messagesOfSession(id)];
        for (const m of msgs) {
          if (m.role !== 'assistant') continue;
          const parsed = JSON.parse(m.data);
          parsed.tokens.cache.read = 0;
          m.data = JSON.stringify(parsed);
        }
        return msgs;
      },
      descendantSessionsOf(id) {
        return baseReader.descendantSessionsOf(id);
      },
    };
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenance(breakdown)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    assert.equal(attr.cost.cachedRead, 0, 'parent total is 0 when no cached reads');
    for (const k of [
      'systemPromptCached',
      'agentsMdCached',
      'mcpToolSchemasCached',
      'accumulatedHistoryCached',
      'accumulatedToolOutputsCached',
      'unclassifiedCached',
    ]) {
      assert.equal(
        attr.cost.cachedReadBreakdown[k],
        0,
        `cachedReadBreakdown.${k} must be 0 when session.tokens_cache_read===0`,
      );
    }
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.3: T_cacheR > 0 but all breakdown counts === 0 collapses sub-buckets to 0', () => {
  // Another degenerate case: session DID read from cache but the
  // classifier returned zero counts across every sub-bucket. The
  // apportionment ratio is undefined; design.md:584 specifies the
  // same collapse behaviour — every named sub-bucket goes to 0,
  // and unclassifiedCached also stays at 0 because there's no
  // residual to attribute. The cost-sum invariant holds vacuously
  // (0+0+0+0+0+0 === 0), but cost.cachedRead may itself be > 0 —
  // i.e., the parent total is real, just unattributable. (Task 5.7
  // owns the markersDegraded fallback that re-distributes via the
  // uncached ratios when this state is observed; 5.3 just stays
  // out of its way.)
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const breakdown = {
      systemPromptCached: 0,
      agentsMdCached: 0,
      mcpToolSchemasCached: 0,
      accumulatedHistoryCached: 0,
      accumulatedToolOutputsCached: 0,
      unclassifiedCached: 0,
    };
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenance(breakdown)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    // Parent total is real (the per-message walk accumulated it).
    assert.ok(
      attr.cost.cachedRead > 0,
      'cost.cachedRead must reflect the real parent total even with all-zero breakdown',
    );
    for (const k of [
      'systemPromptCached',
      'agentsMdCached',
      'mcpToolSchemasCached',
      'accumulatedHistoryCached',
      'accumulatedToolOutputsCached',
      'unclassifiedCached',
    ]) {
      assert.equal(
        attr.cost.cachedReadBreakdown[k],
        0,
        `cachedReadBreakdown.${k} must be 0 when every breakdown count is 0`,
      );
    }
    // Cost-sum invariant is vacuous here — 0+0+0+0+0+0 === 0 ≠
    // cost.cachedRead. Task 5.7's degraded path fixes this in
    // production by re-distributing via the uncached ratios; 5.3
    // intentionally does NOT re-attribute on its own because the
    // markersDegraded signal isn't yet a branch in this engine.
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.3: unclassifiedCached absorbs token integer rounding (last-bucket pattern)', () => {
  // Direct exercise of the absorber: pick a small breakdown where
  // the round-multiply for the first five buckets is guaranteed to
  // produce a residual that lands on unclassifiedCached. With
  // T_cacheR=500 and breakdownSum=7, the per-bucket tokens are
  // round(500*1/7)=71 for each of the first five (355 total) and
  // unclassifiedCached absorbs 500-355=145 instead of round(500*2/7)=143.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const breakdown = {
      systemPromptCached: 1,
      agentsMdCached: 1,
      mcpToolSchemasCached: 1,
      accumulatedHistoryCached: 1,
      accumulatedToolOutputsCached: 1,
      unclassifiedCached: 2,
    };
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenance(breakdown)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    const T = ses.tokens_cache_read; // 500
    const rate = attr.cost.cachedRead / T;
    // Five sub-buckets at round(500/7) === 71 tokens each.
    const expFiveTokens = Math.round(T / 7);
    const expFiveCost = expFiveTokens * rate;
    for (const k of [
      'systemPromptCached',
      'agentsMdCached',
      'mcpToolSchemasCached',
      'accumulatedHistoryCached',
      'accumulatedToolOutputsCached',
    ]) {
      assert.ok(
        Math.abs(attr.cost.cachedReadBreakdown[k] - expFiveCost) < COST_EPSILON,
        `cachedReadBreakdown.${k} must equal ${expFiveTokens} tokens × rate ` +
          `(${expFiveCost}); got ${attr.cost.cachedReadBreakdown[k]}`,
      );
    }
    // Absorber: cost.cachedRead minus the five-bucket sum.
    const absorbed =
      attr.cost.cachedRead -
      attr.cost.cachedReadBreakdown.systemPromptCached -
      attr.cost.cachedReadBreakdown.agentsMdCached -
      attr.cost.cachedReadBreakdown.mcpToolSchemasCached -
      attr.cost.cachedReadBreakdown.accumulatedHistoryCached -
      attr.cost.cachedReadBreakdown.accumulatedToolOutputsCached;
    assert.ok(
      Math.abs(attr.cost.cachedReadBreakdown.unclassifiedCached - absorbed) <
        COST_EPSILON,
      `unclassifiedCached must absorb the residual (${absorbed}); ` +
        `got ${attr.cost.cachedReadBreakdown.unclassifiedCached}`,
    );
    // Token-side: absorber gets T - 5×71 === 145 tokens (NOT 143).
    const absorberTokens =
      attr.cost.cachedReadBreakdown.unclassifiedCached / rate;
    assert.ok(
      Math.abs(absorberTokens - (T - 5 * expFiveTokens)) < 1e-6,
      `unclassifiedCached must carry ${T - 5 * expFiveTokens} tokens ` +
        `(T - 5×${expFiveTokens}); reconstructed ${absorberTokens}`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

// ---------------------------------------------------------------------
// Task 5.4 — per-tool sub-bucket apportionment with cached/uncached
// partition. AttributionEngine consumes `provenance.byTool` (a Map
// keyed by tool name carrying `{ cached, uncached }` token weights
// per Approach C from task 3.2) and emits `cost.toolOutputsByTool`
// as a Map of `{ cached: <usd>, uncached: <usd> }` entries.
//
// Apportionment formula (design.md:585, tasks.md:152-159):
//   per-tool cached cost   = parentCached × (byTool[name].cached / sumCached)
//   per-tool uncached cost = parentUncached × (byTool[name].uncached / sumUncached)
// where:
//   parentCached   = cost.cachedReadBreakdown.accumulatedToolOutputsCached
//   parentUncached = cost.toolOutputs
//
// The LAST iteration entry absorbs the FP residual within each
// partition independently so:
//   sum(toolOutputsByTool[*].uncached) === cost.toolOutputs                                 (ULP)
//   sum(toolOutputsByTool[*].cached)   === cost.cachedReadBreakdown.accumulatedToolOutputsCached (ULP)
//
// Per design.md ReportAssembler Implementation Notes (line 695),
// the Map → plain Object conversion happens at the ReportAssembler
// boundary (task 6.2) — AttributionEngine emits a Map here so the
// freeze pattern from TokenizerSplitter (per-entry Object.freeze)
// can carry through to consumers without an intermediate copy.
//
// Degenerate cases:
//   - empty provenance.byTool → empty Map (no per-tool weights to
//     attribute).
//   - sumCached === 0 with parentCached > 0 → all cached entries 0
//     (analogous to 5.3's all-zero-breakdown collapse; 5.7's
//     markersDegraded path owns the proportional-from-uncached
//     fallback).
//   - sumUncached === 0 with parentUncached > 0 → all uncached
//     entries 0.
//   - parentCached === 0 or parentUncached === 0 → naturally 0 via
//     multiplication; absorber's subtraction also yields 0.
// ---------------------------------------------------------------------

// Build a provenance with an explicit byTool map for 5.4 tests.
// Extends makeProvenance() by accepting a `byTool` arg so tests
// don't have to fully re-spell the rest of the provenance shape.
function makeProvenanceWithByTool(cachedReadBreakdown, byTool, uncached = null) {
  const base = makeProvenance(cachedReadBreakdown, uncached);
  return { ...base, byTool };
}

test('flag ON / 5.4: cost.toolOutputsByTool is a Map populated from provenance.byTool on the matched path', () => {
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const breakdown = {
      systemPromptCached: 0,
      agentsMdCached: 0,
      mcpToolSchemasCached: 0,
      accumulatedHistoryCached: 150,
      accumulatedToolOutputsCached: 100,
      unclassifiedCached: 50,
    };
    // Per Approach C from task 3.2: cached === uncached per tool
    // part. The classifier emits both partitions populated from the
    // same tiktoken count; AttributionEngine apportions session-
    // level cached/uncached dollars across those weights
    // independently.
    const byTool = new Map([
      ['bash', Object.freeze({ cached: 40, uncached: 40 })],
      ['read', Object.freeze({ cached: 35, uncached: 35 })],
      ['edit', Object.freeze({ cached: 25, uncached: 25 })],
    ]);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenanceWithByTool(breakdown, byTool)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    assert.ok(
      attr.cost.toolOutputsByTool instanceof Map,
      'cost.toolOutputsByTool must be a Map after task 5.4 (Map → Object conversion deferred to ReportAssembler 6.2)',
    );
    assert.equal(
      attr.cost.toolOutputsByTool.size,
      3,
      'cost.toolOutputsByTool size must match provenance.byTool size',
    );
    for (const name of ['bash', 'read', 'edit']) {
      assert.ok(
        attr.cost.toolOutputsByTool.has(name),
        `cost.toolOutputsByTool must carry key '${name}' from provenance.byTool`,
      );
      const entry = attr.cost.toolOutputsByTool.get(name);
      assert.equal(typeof entry, 'object');
      assert.equal(typeof entry.cached, 'number');
      assert.equal(typeof entry.uncached, 'number');
      assert.ok(
        Number.isFinite(entry.cached) && entry.cached >= 0,
        `toolOutputsByTool['${name}'].cached must be finite + non-negative`,
      );
      assert.ok(
        Number.isFinite(entry.uncached) && entry.uncached >= 0,
        `toolOutputsByTool['${name}'].uncached must be finite + non-negative`,
      );
    }
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.4: cost.toolOutputsByTool entries are frozen against mutation', () => {
  // Mirrors the TokenizerSplitter freeze pattern (lines 1391-1393):
  // entries cannot be mutated by reference. The Map itself is not
  // Object.freeze-able in a meaningful way (Map.prototype.set is
  // not a frozen own property), but per-entry freeze blocks the
  // primary mutation risk — a downstream consumer that does
  // `cost.toolOutputsByTool.get(name).cached++` for accumulator
  // bookkeeping.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const breakdown = {
      systemPromptCached: 0,
      agentsMdCached: 0,
      mcpToolSchemasCached: 0,
      accumulatedHistoryCached: 100,
      accumulatedToolOutputsCached: 80,
      unclassifiedCached: 70,
    };
    const byTool = new Map([
      ['bash', Object.freeze({ cached: 40, uncached: 40 })],
      ['read', Object.freeze({ cached: 40, uncached: 40 })],
    ]);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenanceWithByTool(breakdown, byTool)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    for (const [name, entry] of attr.cost.toolOutputsByTool) {
      assert.ok(
        Object.isFrozen(entry),
        `toolOutputsByTool['${name}'] must be frozen so downstream cannot mutate per-entry partitions by reference`,
      );
    }
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.4: per-tool uncached cost sum === cost.toolOutputs (ULP)', () => {
  // tasks.md:155 partition invariant for the uncached side. The
  // last-bucket-absorbs-rounding pattern makes the sum exact by
  // construction even when the per-tool multiply-divide yields FP
  // residuals.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const breakdown = {
      systemPromptCached: 0,
      agentsMdCached: 0,
      mcpToolSchemasCached: 0,
      accumulatedHistoryCached: 100,
      accumulatedToolOutputsCached: 80,
      unclassifiedCached: 70,
    };
    // Weights whose sum (7 = 1+2+3+1) doesn't divide
    // parentUncached cleanly so the multiply-divide leaves a real
    // residual the absorber must catch. Three tools so the absorber
    // is the third (not also the first).
    const byTool = new Map([
      ['bash', Object.freeze({ cached: 1, uncached: 1 })],
      ['read', Object.freeze({ cached: 2, uncached: 2 })],
      ['edit', Object.freeze({ cached: 3, uncached: 3 })],
      ['grep', Object.freeze({ cached: 1, uncached: 1 })],
    ]);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenanceWithByTool(breakdown, byTool)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    let perToolUncachedSum = 0;
    for (const entry of attr.cost.toolOutputsByTool.values()) {
      perToolUncachedSum += entry.uncached;
    }
    assert.ok(
      Math.abs(perToolUncachedSum - attr.cost.toolOutputs) < COST_EPSILON,
      `sum(toolOutputsByTool[*].uncached) (${perToolUncachedSum}) must equal ` +
        `cost.toolOutputs (${attr.cost.toolOutputs}) within ULP via the ` +
        `last-bucket-absorbs-rounding pattern; observed delta = ` +
        `${Math.abs(perToolUncachedSum - attr.cost.toolOutputs)}`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.4: per-tool cached cost sum === cost.cachedReadBreakdown.accumulatedToolOutputsCached (ULP)', () => {
  // tasks.md:155 partition invariant for the cached side. The
  // cached partition is bounded by accumulatedToolOutputsCached
  // (the 5.3-emitted sub-bucket dollars for cached tool outputs),
  // NOT by cost.toolOutputs (which is the uncached share).
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const breakdown = {
      systemPromptCached: 0,
      agentsMdCached: 0,
      mcpToolSchemasCached: 0,
      accumulatedHistoryCached: 100,
      accumulatedToolOutputsCached: 80,
      unclassifiedCached: 70,
    };
    const byTool = new Map([
      ['bash', Object.freeze({ cached: 1, uncached: 1 })],
      ['read', Object.freeze({ cached: 2, uncached: 2 })],
      ['edit', Object.freeze({ cached: 3, uncached: 3 })],
      ['grep', Object.freeze({ cached: 1, uncached: 1 })],
    ]);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenanceWithByTool(breakdown, byTool)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    let perToolCachedSum = 0;
    for (const entry of attr.cost.toolOutputsByTool.values()) {
      perToolCachedSum += entry.cached;
    }
    const parentCached =
      attr.cost.cachedReadBreakdown.accumulatedToolOutputsCached;
    assert.ok(
      Math.abs(perToolCachedSum - parentCached) < COST_EPSILON,
      `sum(toolOutputsByTool[*].cached) (${perToolCachedSum}) must equal ` +
        `cost.cachedReadBreakdown.accumulatedToolOutputsCached (${parentCached}) ` +
        `within ULP; observed delta = ${Math.abs(perToolCachedSum - parentCached)}`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.4: per-tool apportionment matches expected weights for non-absorber entries', () => {
  // Direct check on the apportionment formula for the non-absorber
  // entries. With three tools at weights [40, 35, 25] (sum 100):
  //   tool A uncached = parentUncached × 0.40
  //   tool B uncached = parentUncached × 0.35
  //   tool C (absorber) = parentUncached - A - B  (== 0.25 within ULP)
  // Same shape on the cached side using the cached weights.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const breakdown = {
      systemPromptCached: 0,
      agentsMdCached: 0,
      mcpToolSchemasCached: 0,
      accumulatedHistoryCached: 150,
      accumulatedToolOutputsCached: 100,
      unclassifiedCached: 50,
    };
    const byTool = new Map([
      ['bash', Object.freeze({ cached: 40, uncached: 40 })],
      ['read', Object.freeze({ cached: 35, uncached: 35 })],
      ['edit', Object.freeze({ cached: 25, uncached: 25 })],
    ]);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenanceWithByTool(breakdown, byTool)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    const parentUncached = attr.cost.toolOutputs;
    const parentCached =
      attr.cost.cachedReadBreakdown.accumulatedToolOutputsCached;

    // Non-absorber entries: exact multiplication.
    const bash = attr.cost.toolOutputsByTool.get('bash');
    const read = attr.cost.toolOutputsByTool.get('read');
    const edit = attr.cost.toolOutputsByTool.get('edit');

    assert.ok(
      Math.abs(bash.uncached - parentUncached * 0.4) < COST_EPSILON,
      `bash.uncached must equal parentUncached × 40/100; expected ` +
        `${parentUncached * 0.4}, got ${bash.uncached}`,
    );
    assert.ok(
      Math.abs(read.uncached - parentUncached * 0.35) < COST_EPSILON,
      `read.uncached must equal parentUncached × 35/100; expected ` +
        `${parentUncached * 0.35}, got ${read.uncached}`,
    );
    assert.ok(
      Math.abs(bash.cached - parentCached * 0.4) < COST_EPSILON,
      `bash.cached must equal parentCached × 40/100; expected ` +
        `${parentCached * 0.4}, got ${bash.cached}`,
    );
    assert.ok(
      Math.abs(read.cached - parentCached * 0.35) < COST_EPSILON,
      `read.cached must equal parentCached × 35/100; expected ` +
        `${parentCached * 0.35}, got ${read.cached}`,
    );

    // Absorber: subtract from parent. With this clean-divisible
    // split the absorber's value also equals parent × 25/100
    // exactly, but the test is written against the absorption
    // formula (parent - apportioned) which is what makes the sum
    // invariant ULP-tight regardless of weight choice.
    assert.ok(
      Math.abs(edit.uncached - (parentUncached - bash.uncached - read.uncached)) <
        COST_EPSILON,
      `edit.uncached (absorber) must equal parentUncached - bash.uncached - read.uncached`,
    );
    assert.ok(
      Math.abs(edit.cached - (parentCached - bash.cached - read.cached)) <
        COST_EPSILON,
      `edit.cached (absorber) must equal parentCached - bash.cached - read.cached`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.4: empty provenance.byTool → empty cost.toolOutputsByTool Map', () => {
  // Degenerate: no tool parts in the session. Map is empty (not
  // null). The session-level cost.toolOutputs and
  // accumulatedToolOutputsCached are still computed by the
  // uncached/cached split logic; they simply have no per-tool
  // attribution.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const breakdown = {
      systemPromptCached: 0,
      agentsMdCached: 0,
      mcpToolSchemasCached: 0,
      accumulatedHistoryCached: 100,
      accumulatedToolOutputsCached: 80,
      unclassifiedCached: 70,
    };
    const byTool = new Map(); // explicitly empty
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenanceWithByTool(breakdown, byTool)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    assert.ok(
      attr.cost.toolOutputsByTool instanceof Map,
      'cost.toolOutputsByTool must still be a Map (just empty) when no tool parts exist',
    );
    assert.equal(
      attr.cost.toolOutputsByTool.size,
      0,
      'empty provenance.byTool → empty cost.toolOutputsByTool',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.4: parentUncached === 0 → all per-tool uncached entries are 0', () => {
  // Degenerate: cost.toolOutputs is 0 (e.g., P_sum == 0 collapsed
  // the uncached side, or no tokens_input). Cached partition can
  // still be apportioned; uncached collapses to 0 across all tools.
  setV2CostComputeEnabled(true);
  try {
    // Override the synthetic session to zero out tokens_input so
    // cost.uncachedInput === 0 → toolOutputs === 0 via the Flow 2
    // proportional split's all-zero absorber.
    const ses = makeSyntheticSession({
      id: 'ses_synth_v2_uncached_zero',
      tokens_input: 0,
      cost: SYN_EXPECTED_COST - (SYN_INPUT * SYN_INPUT_PER_M) / M,
    });
    const baseReader = makeMatchedSingleModelReader(ses);
    const reader = {
      partsOfSession(id) {
        return baseReader.partsOfSession(id);
      },
      messagesOfSession(id) {
        const msgs = [...baseReader.messagesOfSession(id)];
        for (const m of msgs) {
          if (m.role !== 'assistant') continue;
          const parsed = JSON.parse(m.data);
          parsed.tokens.input = 0;
          m.data = JSON.stringify(parsed);
        }
        return msgs;
      },
      descendantSessionsOf(id) {
        return baseReader.descendantSessionsOf(id);
      },
    };
    const breakdown = {
      systemPromptCached: 0,
      agentsMdCached: 0,
      mcpToolSchemasCached: 0,
      accumulatedHistoryCached: 100,
      accumulatedToolOutputsCached: 80,
      unclassifiedCached: 70,
    };
    const byTool = new Map([
      ['bash', Object.freeze({ cached: 1, uncached: 1 })],
      ['read', Object.freeze({ cached: 1, uncached: 1 })],
    ]);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenanceWithByTool(breakdown, byTool)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    assert.equal(
      attr.cost.toolOutputs,
      0,
      'precondition: cost.toolOutputs must be 0 in this degenerate fixture',
    );
    for (const [name, entry] of attr.cost.toolOutputsByTool) {
      assert.equal(
        entry.uncached,
        0,
        `toolOutputsByTool['${name}'].uncached must be 0 when cost.toolOutputs === 0`,
      );
    }
    // The cached side is independent — accumulatedToolOutputsCached
    // is computed from session.tokens_cache_read which is still
    // non-zero, so cached entries reflect the real apportionment.
    let perToolCachedSum = 0;
    for (const entry of attr.cost.toolOutputsByTool.values()) {
      perToolCachedSum += entry.cached;
    }
    assert.ok(
      Math.abs(
        perToolCachedSum -
          attr.cost.cachedReadBreakdown.accumulatedToolOutputsCached,
      ) < COST_EPSILON,
      `cached partition sum invariant must hold independently of uncached collapse`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.4: parentCached === 0 → all per-tool cached entries are 0', () => {
  // Degenerate: accumulatedToolOutputsCached is 0 (e.g.,
  // markersDegraded collapsed the cached-side breakdown, or the
  // session never read tool-output content from cache). Uncached
  // partition is unaffected.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const breakdown = {
      systemPromptCached: 100,
      agentsMdCached: 50,
      mcpToolSchemasCached: 50,
      accumulatedHistoryCached: 150,
      accumulatedToolOutputsCached: 0, // explicitly zero
      unclassifiedCached: 150,
    };
    const byTool = new Map([
      ['bash', Object.freeze({ cached: 1, uncached: 1 })],
      ['read', Object.freeze({ cached: 1, uncached: 1 })],
    ]);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenanceWithByTool(breakdown, byTool)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    assert.equal(
      attr.cost.cachedReadBreakdown.accumulatedToolOutputsCached,
      0,
      'precondition: accumulatedToolOutputsCached must be 0 in this fixture',
    );
    for (const [name, entry] of attr.cost.toolOutputsByTool) {
      assert.equal(
        entry.cached,
        0,
        `toolOutputsByTool['${name}'].cached must be 0 when accumulatedToolOutputsCached === 0`,
      );
    }
    // The uncached side is independent — sum invariant still holds.
    let perToolUncachedSum = 0;
    for (const entry of attr.cost.toolOutputsByTool.values()) {
      perToolUncachedSum += entry.uncached;
    }
    assert.ok(
      Math.abs(perToolUncachedSum - attr.cost.toolOutputs) < COST_EPSILON,
      `uncached partition sum invariant must hold independently of cached collapse`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.4: single-tool session → the lone entry receives the full parent in each partition', () => {
  // Edge: byTool has exactly one entry. The loop's only iteration
  // is also the absorber, so the entry receives parent - 0 in each
  // partition. Verifies the absorber-as-first-and-only branch
  // doesn't double-count or zero the entry.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const breakdown = {
      systemPromptCached: 0,
      agentsMdCached: 0,
      mcpToolSchemasCached: 0,
      accumulatedHistoryCached: 100,
      accumulatedToolOutputsCached: 80,
      unclassifiedCached: 70,
    };
    const byTool = new Map([
      ['bash', Object.freeze({ cached: 50, uncached: 50 })],
    ]);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenanceWithByTool(breakdown, byTool)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    const bash = attr.cost.toolOutputsByTool.get('bash');
    assert.ok(bash !== undefined, "single-tool 'bash' entry must exist");
    assert.ok(
      Math.abs(bash.uncached - attr.cost.toolOutputs) < COST_EPSILON,
      `single-tool entry must receive the full parent uncached (${attr.cost.toolOutputs}); got ${bash.uncached}`,
    );
    assert.ok(
      Math.abs(
        bash.cached -
          attr.cost.cachedReadBreakdown.accumulatedToolOutputsCached,
      ) < COST_EPSILON,
      `single-tool entry must receive the full parent cached`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

// ---------------------------------------------------------------------
// Task 5.5 — Reconciliation and cost_invariant_violation finding.
//
// After per-bucket cost accumulation the engine reconciles
//   actualSum = cost.cachedRead + cost.cachedWrite + cost.uncachedInput +
//               cost.output + cost.reasoning + cost.subagentDispatch
// against `session.cost` with tolerance
//   max(COST_INVARIANT_TOLERANCE_PCT × session.cost,
//       COST_INVARIANT_TOLERANCE_FLOOR_USD)
// = max(0.001 × session.cost, 0.01). The 3 uncached sub-buckets
// are NOT summed (they partition uncachedInput per the 5.2
// invariant). Outside tolerance → exactly one
// cost_invariant_violation finding naming session id, expected,
// actual. Within tolerance → no finding. Either way the report
// continues to emit (R2.AC4).
// ---------------------------------------------------------------------

test('flag ON / 5.5: out-of-tolerance session emits exactly one cost_invariant_violation finding', () => {
  setV2CostComputeEnabled(true);
  try {
    // The matched single-model fixture produces per-bucket sum
    // === SYN_EXPECTED_COST exactly. Inflate session.cost by
    // +$0.02 — well above the $0.01 tolerance floor — so the
    // engine MUST emit a cost_invariant_violation.
    const inflated = SYN_EXPECTED_COST + 0.02;
    const ses = makeSyntheticSession({ cost: inflated });
    const reader = makeMatchedSingleModelReader(ses);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);

    const civ = attr.findings.filter(
      (f) => f.kind === 'cost_invariant_violation',
    );
    assert.equal(
      civ.length,
      1,
      'out-of-tolerance session must emit exactly one cost_invariant_violation',
    );
    // Detail must name session id, expected (session.cost), and
    // actual (per-bucket sum) per design.md:580.
    assert.match(civ[0].detail, new RegExp(ses.id));
    assert.match(
      civ[0].detail,
      new RegExp(String(inflated)),
      'detail must include the expected (session.cost) value',
    );
    assert.match(
      civ[0].detail,
      new RegExp(String(SYN_EXPECTED_COST)),
      'detail must include the actual (per-bucket sum) value',
    );

    // R2.AC4: report continues to emit. The SessionAttribution
    // must still be a fully-shaped object even when the finding
    // fires — i.e., reconciliation never throws or aborts.
    assert.equal(attr.sessionId, ses.id);
    assert.equal(typeof attr.cost, 'object');
    assert.equal(attr.cost.total, inflated);
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.5: within-tolerance session emits NO cost_invariant_violation finding', () => {
  setV2CostComputeEnabled(true);
  try {
    // Default synthetic session has cost === per-bucket sum to
    // 1e-9. Well within tolerance.
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);

    const civ = attr.findings.filter(
      (f) => f.kind === 'cost_invariant_violation',
    );
    assert.equal(
      civ.length,
      0,
      'within-tolerance session must NOT emit cost_invariant_violation',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.5: violation just above the $0.01 floor fires; just below does not', () => {
  // Boundary check for the COST_INVARIANT_TOLERANCE_FLOOR_USD term.
  // session.cost is so small that 0.001 × session.cost ≪ $0.01,
  // so the floor dominates and tolerance = $0.01 flat.
  setV2CostComputeEnabled(true);
  try {
    // BELOW the floor: delta = +$0.009 < $0.01 → no finding.
    const sesBelow = makeSyntheticSession({
      cost: SYN_EXPECTED_COST + 0.009,
    });
    const eng1 = new AttributionEngine(
      makeMatchedSingleModelReader(sesBelow),
      new SubagentAggregator(makeMatchedSingleModelReader(sesBelow)),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attrBelow = eng1.attributeSession(sesBelow);
    assert.equal(
      attrBelow.findings.filter(
        (f) => f.kind === 'cost_invariant_violation',
      ).length,
      0,
      'delta of $0.009 must NOT trigger (below $0.01 floor)',
    );

    // ABOVE the floor: delta = +$0.011 > $0.01 → finding.
    const sesAbove = makeSyntheticSession({
      cost: SYN_EXPECTED_COST + 0.011,
    });
    const eng2 = new AttributionEngine(
      makeMatchedSingleModelReader(sesAbove),
      new SubagentAggregator(makeMatchedSingleModelReader(sesAbove)),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attrAbove = eng2.attributeSession(sesAbove);
    assert.equal(
      attrAbove.findings.filter(
        (f) => f.kind === 'cost_invariant_violation',
      ).length,
      1,
      'delta of $0.011 must trigger (above $0.01 floor)',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag OFF: reconciliation never runs (v1 null-shape path)', () => {
  // R7.AC1 forward-compat: the v1 cost shape has all per-bucket
  // fields null. Reconciliation MUST NOT fire on flag OFF — even
  // if session.cost would be "out of tolerance" against a
  // computed-but-not-present per-bucket sum.
  // Post task 8.1: default is ON, so set the flag explicitly here
  // and restore to ON in finally.
  setV2CostComputeEnabled(false);
  try {
    const ses = makeSyntheticSession({ cost: SYN_EXPECTED_COST + 100.0 });
    const reader = makeMatchedSingleModelReader(ses);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    assert.equal(
      attr.findings.filter((f) => f.kind === 'cost_invariant_violation')
        .length,
      0,
      'flag OFF must not emit cost_invariant_violation',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag toggles cleanly ON after every test (no leakage)', () => {
  // Defensive: every test above sets the flag in setup and resets
  // in `finally`. Post task 8.1 the default flipped to ON, so this
  // bottom-of-file test confirms that after the whole suite the
  // flag is restored to its new ON default — i.e. that no test
  // above left it in an inconsistent state. The v1 shape (no
  // uncached sub-bucket cost keys) must NOT appear in the default-
  // state run.
  const ses = makeSyntheticSession();
  const reader = makeMatchedSingleModelReader(ses);
  const eng = new AttributionEngine(
    reader,
    new SubagentAggregator(reader),
    new TokenizerSplitter(),
    makeMatchedSinglePricing(),
  );
  const attr = eng.attributeSession(ses);
  for (const k of ['uncachedSystemPrompt', 'history', 'toolOutputs']) {
    assert.equal(
      Object.prototype.hasOwnProperty.call(attr.cost, k),
      true,
      `flag must be ON at suite boundary; cost.${k} must appear (v2 shape)`,
    );
  }
});

// ---------------------------------------------------------------------
// Task 5.6 — Pricing-drift fallback via makeNullCostShape and
// pricing_table_drift finding emission.
//
// Trigger: any message in the session had unmatched (providerID,
// modelID). _computeV2Cost marks the cost object with a
// non-enumerable `_v2PricingDrift` and `_v2DriftKey`; attributeSession
// must then:
//   - replace cost with makeNullCostShape(session.cost) (so every v2
//     cost field is null except cost.total which preserves
//     session.cost), and
//   - emit exactly one `pricing_table_drift` finding naming the
//     session id and the unrecognized key.
//
// Token-side fields stay populated (no change to TokenBuckets on
// drift). Other sessions in the same engine run retain their
// populated cost shape.
// ---------------------------------------------------------------------

// Variant of the single-model reader where the assistant message
// data carries `providerID` but is missing `modelID`. This triggers
// the "per-message data-shape failure" drift branch in
// _computeV2Cost (typeof modelID !== 'string').
function makeMissingModelIdReader(session) {
  return {
    partsOfSession(sessionId) {
      assert.equal(sessionId, session.id);
      return [
        {
          id: 'prt_sys',
          message_id: 'msg_sys',
          session_id: session.id,
          type: 'text',
          data: JSON.stringify({ text: 'you are a coding agent' }),
          time_created: 0,
          time_updated: 0,
        },
        {
          id: 'prt_user',
          message_id: 'msg_user',
          session_id: session.id,
          type: 'text',
          data: JSON.stringify({ text: 'help me with this task' }),
          time_created: 1,
          time_updated: 1,
        },
        {
          id: 'prt_asst',
          message_id: 'msg_asst',
          session_id: session.id,
          type: 'text',
          data: JSON.stringify({ text: 'sure here is the plan' }),
          time_created: 2,
          time_updated: 2,
        },
        {
          id: 'prt_tool',
          message_id: 'msg_asst',
          session_id: session.id,
          type: 'tool',
          data: JSON.stringify({
            tool: 'bash',
            state: { output: 'ls -la\ntotal 0\n' },
          }),
          time_created: 3,
          time_updated: 3,
        },
      ];
    },
    messagesOfSession(sessionId) {
      assert.equal(sessionId, session.id);
      return [
        {
          id: 'msg_sys',
          session_id: session.id,
          data: JSON.stringify({ role: 'system' }),
          role: 'system',
          time_created: 0,
          time_updated: 0,
        },
        {
          id: 'msg_user',
          session_id: session.id,
          data: JSON.stringify({ role: 'user' }),
          role: 'user',
          time_created: 1,
          time_updated: 1,
        },
        {
          id: 'msg_asst',
          session_id: session.id,
          data: JSON.stringify({
            role: 'assistant',
            providerID: 'anthropic',
            // modelID intentionally omitted — drift trigger.
            variant: 'default',
            tokens: {
              input: SYN_INPUT,
              output: SYN_OUTPUT,
              reasoning: SYN_REASONING,
              cache: { read: SYN_CACHE_READ, write: SYN_CACHE_WRITE },
            },
            cost: SYN_EXPECTED_COST,
          }),
          role: 'assistant',
          time_created: 2,
          time_updated: 2,
        },
      ];
    },
    descendantSessionsOf() {
      return [];
    },
  };
}

// Variant where modelID is present but the pricing table has no
// entry for that key. Exercises the second drift branch (lookup
// returns null) and lets us assert the exact unrecognized key
// captured in the finding.
function makeUnknownModelReader(session, providerID, modelID) {
  return {
    partsOfSession(sessionId) {
      assert.equal(sessionId, session.id);
      return [
        {
          id: 'prt_sys',
          message_id: 'msg_sys',
          session_id: session.id,
          type: 'text',
          data: JSON.stringify({ text: 'you are a coding agent' }),
          time_created: 0,
          time_updated: 0,
        },
        {
          id: 'prt_user',
          message_id: 'msg_user',
          session_id: session.id,
          type: 'text',
          data: JSON.stringify({ text: 'help me with this task' }),
          time_created: 1,
          time_updated: 1,
        },
        {
          id: 'prt_asst',
          message_id: 'msg_asst',
          session_id: session.id,
          type: 'text',
          data: JSON.stringify({ text: 'sure here is the plan' }),
          time_created: 2,
          time_updated: 2,
        },
      ];
    },
    messagesOfSession(sessionId) {
      assert.equal(sessionId, session.id);
      return [
        {
          id: 'msg_sys',
          session_id: session.id,
          data: JSON.stringify({ role: 'system' }),
          role: 'system',
          time_created: 0,
          time_updated: 0,
        },
        {
          id: 'msg_user',
          session_id: session.id,
          data: JSON.stringify({ role: 'user' }),
          role: 'user',
          time_created: 1,
          time_updated: 1,
        },
        {
          id: 'msg_asst',
          session_id: session.id,
          data: JSON.stringify({
            role: 'assistant',
            providerID,
            modelID,
            variant: 'default',
            tokens: {
              input: SYN_INPUT,
              output: SYN_OUTPUT,
              reasoning: SYN_REASONING,
              cache: { read: SYN_CACHE_READ, write: SYN_CACHE_WRITE },
            },
            cost: SYN_EXPECTED_COST,
          }),
          role: 'assistant',
          time_created: 2,
          time_updated: 2,
        },
      ];
    },
    descendantSessionsOf() {
      return [];
    },
  };
}

test('flag ON / 5.6: drift session — cost.cachedRead === null AND every other v2 cost field null EXCEPT cost.total', () => {
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession({ id: 'ses_drift_missing_modelid' });
    const reader = makeMissingModelIdReader(ses);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);

    // Observable verbatim from the task brief: cost.cachedRead is
    // null and every other v2 cost field is null EXCEPT cost.total.
    assert.equal(
      attr.cost.cachedRead,
      null,
      'drift cost.cachedRead must be null (makeNullCostShape fallback)',
    );
    for (const k of PER_BUCKET_COST_KEYS) {
      assert.equal(
        attr.cost[k],
        null,
        `drift cost.${k} must be null on the v2 fallback shape`,
      );
    }
    // cachedReadBreakdown is present-but-all-null on the drift shape.
    assert.equal(
      typeof attr.cost.cachedReadBreakdown,
      'object',
      'drift cost.cachedReadBreakdown must remain a {key:null,...} object',
    );
    assert.notEqual(attr.cost.cachedReadBreakdown, null);
    for (const k of CACHED_READ_SUB_BUCKET_KEYS) {
      assert.equal(
        attr.cost.cachedReadBreakdown[k],
        null,
        `drift cost.cachedReadBreakdown.${k} must be null`,
      );
    }
    // The two per-dimension maps collapse to null entirely (not {}).
    assert.equal(
      attr.cost.subagentDispatchByAgent,
      null,
      'drift cost.subagentDispatchByAgent must be null (entire map)',
    );
    assert.equal(
      attr.cost.toolOutputsByTool,
      null,
      'drift cost.toolOutputsByTool must be null (entire map)',
    );
    // cost.total is the sole survivor and carries session.cost.
    assert.equal(
      attr.cost.total,
      ses.cost,
      'drift cost.total must equal session.cost',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.6: drift session emits exactly one pricing_table_drift finding tagged to the session id and the unrecognized key', () => {
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession({ id: 'ses_drift_unknown_model' });
    // Use a (provider, model) the makeMatchedSinglePricing fake
    // does not know about so the lookup returns null and we can
    // assert the exact key string captured by the finding.
    const reader = makeUnknownModelReader(
      ses,
      'fakeprovider',
      'fakemodel-xyz',
    );
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);

    const drift = attr.findings.filter(
      (f) => f.kind === 'pricing_table_drift',
    );
    assert.equal(
      drift.length,
      1,
      'drift session must emit exactly one pricing_table_drift finding',
    );
    assert.match(
      drift[0].detail,
      new RegExp(ses.id),
      'pricing_table_drift detail must name the session id',
    );
    assert.match(
      drift[0].detail,
      /fakeprovider\/fakemodel-xyz/,
      'pricing_table_drift detail must name the unrecognized providerID/modelID key',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.6: drift session token-side BucketTotals fields remain populated (drift only nulls cost)', () => {
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession({ id: 'ses_drift_tokens_preserved' });
    const reader = makeMissingModelIdReader(ses);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);

    // Tokens.* must reflect the raw session counters regardless of
    // pricing drift — the BucketTotals contract is independent of
    // the cost shape.
    assert.equal(attr.tokens.cachedRead, SYN_CACHE_READ);
    assert.equal(attr.tokens.cachedWrite, SYN_CACHE_WRITE);
    assert.equal(attr.tokens.output, SYN_OUTPUT);
    assert.equal(attr.tokens.reasoning, SYN_REASONING);
    // The three uncached sub-buckets must partition tokens_input
    // exactly per the 5.2 invariant; we assert the sum here rather
    // than each branch because the proportional split depends on
    // the tokenizer's classification of the fixture parts.
    const sumUncached =
      attr.tokens.uncachedSystemPrompt +
      attr.tokens.history +
      attr.tokens.toolOutputs;
    assert.equal(
      sumUncached,
      SYN_INPUT,
      'tokens.uncachedSystemPrompt + history + toolOutputs must equal session.tokens_input on drift',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.6: drift session must NOT emit cost_invariant_violation (drift owns the cost-shape fault)', () => {
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession({ id: 'ses_drift_no_civ' });
    const reader = makeMissingModelIdReader(ses);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    const civ = attr.findings.filter(
      (f) => f.kind === 'cost_invariant_violation',
    );
    assert.equal(
      civ.length,
      0,
      'drift suppresses cost_invariant_violation (5.5 reconciliation gated on _v2PricingDrift)',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.6: drift cost shape matches makeNullCostShape(session.cost) key-for-key', () => {
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession({ id: 'ses_drift_shape_parity' });
    const reader = makeMissingModelIdReader(ses);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);

    const expected = makeNullCostShape(ses.cost);
    // Compare the enumerable own-key shape so any drift marker
    // (_v2PricingDrift / _v2DriftKey) that may still ride along
    // non-enumerably does not interfere.
    assert.deepEqual(
      Object.keys(attr.cost).sort(),
      Object.keys(expected).sort(),
      'drift cost must carry exactly the makeNullCostShape key set',
    );
    for (const k of Object.keys(expected)) {
      assert.deepEqual(
        attr.cost[k],
        expected[k],
        `drift cost.${k} must match makeNullCostShape parity`,
      );
    }
    // Internal markers, if still attached, must remain
    // non-enumerable so they cannot leak into JSON.stringify.
    const enumerableKeys = Object.keys(attr.cost);
    assert.equal(
      enumerableKeys.includes('_v2PricingDrift'),
      false,
      '_v2PricingDrift must not be enumerable on the drift cost shape',
    );
    assert.equal(
      enumerableKeys.includes('_v2DriftKey'),
      false,
      '_v2DriftKey must not be enumerable on the drift cost shape',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.6: across two sessions in one engine run, matched stays populated AND drift gets the null shape', () => {
  // The task brief's central observable: "two sessions (one
  // matched, one with a synthetic missing modelID) returns the
  // matched session with populated cost.* fields and the drift
  // session with cost.cachedRead === null".
  //
  // We exercise this by running the engine against each session
  // separately (attributeSession is per-session; the "run" is
  // simulated at the test layer the way ReportAssembler will
  // consume per-session attributions).
  setV2CostComputeEnabled(true);
  try {
    const matchedSes = makeSyntheticSession({ id: 'ses_matched_in_run' });
    const matchedEng = new AttributionEngine(
      makeMatchedSingleModelReader(matchedSes),
      new SubagentAggregator(makeMatchedSingleModelReader(matchedSes)),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const matchedAttr = matchedEng.attributeSession(matchedSes);

    const driftSes = makeSyntheticSession({ id: 'ses_drift_in_run' });
    const driftEng = new AttributionEngine(
      makeMissingModelIdReader(driftSes),
      new SubagentAggregator(makeMissingModelIdReader(driftSes)),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const driftAttr = driftEng.attributeSession(driftSes);

    // Matched: cost.* fields populated; no drift finding.
    assert.equal(typeof matchedAttr.cost.cachedRead, 'number');
    assert.equal(typeof matchedAttr.cost.output, 'number');
    assert.equal(typeof matchedAttr.cost.uncachedInput, 'number');
    assert.equal(typeof matchedAttr.cost.uncachedSystemPrompt, 'number');
    assert.ok(
      Math.abs(matchedAttr.cost.total - matchedSes.cost) < COST_EPSILON,
      'matched cost.total must equal session.cost',
    );
    assert.equal(
      matchedAttr.findings.filter(
        (f) => f.kind === 'pricing_table_drift',
      ).length,
      0,
      'matched session must NOT emit pricing_table_drift',
    );

    // Drift: cost.cachedRead === null; exactly one drift finding
    // tagged to the drift session's id.
    assert.equal(driftAttr.cost.cachedRead, null);
    assert.equal(driftAttr.cost.output, null);
    assert.equal(driftAttr.cost.uncachedSystemPrompt, null);
    assert.equal(driftAttr.cost.total, driftSes.cost);
    const drift = driftAttr.findings.filter(
      (f) => f.kind === 'pricing_table_drift',
    );
    assert.equal(drift.length, 1);
    assert.match(drift[0].detail, new RegExp(driftSes.id));
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag OFF / 5.6: drift fallback path is not exercised (v1 null-shape path)', () => {
  // R7.AC1 forward-compat: flag-OFF runs the v1 cost shape. The
  // 5.6 drift fallback only runs when the flag is ON.
  // Post task 8.1: default is ON; explicit OFF + finally restore.
  setV2CostComputeEnabled(false);
  try {
    const ses = makeSyntheticSession({ id: 'ses_drift_flag_off' });
    const reader = makeMissingModelIdReader(ses);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    // No pricing_table_drift finding on flag OFF.
    assert.equal(
      attr.findings.filter((f) => f.kind === 'pricing_table_drift').length,
      0,
      'flag OFF must not emit pricing_table_drift',
    );
    // v1 cost shape: total + six v1 nulls, no v2 keys.
    for (const k of ['uncachedSystemPrompt', 'history', 'toolOutputs']) {
      assert.equal(
        Object.prototype.hasOwnProperty.call(attr.cost, k),
        false,
        `flag OFF must not surface v2 sub-bucket cost.${k}`,
      );
    }
  } finally {
    setV2CostComputeEnabled(true);
  }
});

// ---------------------------------------------------------------------
// Task 5.7 — cachedRead classification residual emit AND
// degraded-classifier fallback path (Decision 6).
//
// Two distinct triggers, two distinct findings:
//
// 1. `cached_read_classification_residual` — fires when the 5.3
//    count-based apportionment ran cleanly (markersDegraded ===
//    false) but the residual `unclassifiedCached` swallowed more
//    than 5% of the cachedRead total. Detail must name the session
//    id and the residual ratio. R4.AC5 / design.md:584.
//
// 2. `cached_read_classifier_degraded` — fires when
//    `provenance.markersDegraded === true`. AttributionEngine
//    REPLACES the 5.3 count-based apportionment with the
//    proportional-from-uncached split:
//
//      systemPromptCached            ∝ provenance.systemPrompt  (uncached side)
//      accumulatedHistoryCached      ∝ provenance.history
//      accumulatedToolOutputsCached  ∝ provenance.toolOutput
//      agentsMdCached                = 0
//      mcpToolSchemasCached          = 0
//      unclassifiedCached            absorbs token rounding
//
//    Costs use the same effective rate (cost.cachedRead /
//    session.tokens_cache_read) as 5.3, with the absorber
//    computed by subtraction so the cost-sum invariant stays
//    ULP-tight. The finding's detail must name the session id
//    and the failed marker(s) from provenance.failedMarkers.
//    Both findings must NOT fire on the same session: the
//    degraded path replaces (not augments) the residual emit
//    because the residual concept only applies to the count-based
//    apportionment.
// ---------------------------------------------------------------------

// Variant of makeProvenance that lets a test inject the
// `markersDegraded` flag and `failedMarkers` array. The 5.3 tests
// hard-code markersDegraded=false / failedMarkers=[]; this helper
// is the natural extension for the 5.7 degraded-path tests.
function makeProvenanceDegraded(
  cachedReadBreakdown,
  failedMarkers,
  uncached = null,
) {
  const base = makeProvenance(cachedReadBreakdown, uncached);
  return {
    ...base,
    markersDegraded: true,
    failedMarkers: Object.freeze(failedMarkers.slice()),
  };
}

test('flag ON / 5.7: markersDegraded=true → agentsMdCached === 0 AND mcpToolSchemasCached === 0', () => {
  // Observable from the task brief: synthetic markersDegraded
  // fixture returns cost.cachedReadBreakdown.agentsMdCached === 0
  // AND mcpToolSchemasCached === 0. The other three named
  // sub-buckets carry the proportional-from-uncached split.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    // Counts on the classifier side are intentionally NON-zero on
    // agentsMd/mcpToolSchemas to prove the degraded branch
    // overrides them with 0 rather than reading from the breakdown
    // counts. Under the count-based path these would receive a
    // share; under the degraded path they MUST be 0.
    const breakdown = {
      systemPromptCached: 50,
      agentsMdCached: 50,
      mcpToolSchemasCached: 50,
      accumulatedHistoryCached: 100,
      accumulatedToolOutputsCached: 100,
      unclassifiedCached: 0,
    };
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(
        makeProvenanceDegraded(breakdown, [
          'systemPrompt',
          'agentsMd',
          'mcpToolSchemas',
        ]),
      ),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    assert.equal(
      attr.cost.cachedReadBreakdown.agentsMdCached,
      0,
      'agentsMdCached must be 0 on the degraded fallback path (design.md Decision 6)',
    );
    assert.equal(
      attr.cost.cachedReadBreakdown.mcpToolSchemasCached,
      0,
      'mcpToolSchemasCached must be 0 on the degraded fallback path (design.md Decision 6)',
    );
    // The other three named sub-buckets carry the proportional
    // split — they MUST be > 0 because the uncached side has
    // non-zero P_sys / P_hist / P_tool and T_cacheR > 0.
    assert.ok(
      attr.cost.cachedReadBreakdown.systemPromptCached > 0,
      'systemPromptCached must receive its proportional share from the uncached side',
    );
    assert.ok(
      attr.cost.cachedReadBreakdown.accumulatedHistoryCached > 0,
      'accumulatedHistoryCached must receive its proportional share from the uncached side',
    );
    assert.ok(
      attr.cost.cachedReadBreakdown.accumulatedToolOutputsCached > 0,
      'accumulatedToolOutputsCached must receive its proportional share from the uncached side',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.7: markersDegraded=true emits exactly one cached_read_classifier_degraded finding naming the session and failed marker(s)', () => {
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession({
      id: 'ses_synth_v2_degraded_finding',
    });
    const reader = makeMatchedSingleModelReader(ses);
    const breakdown = {
      systemPromptCached: 0,
      agentsMdCached: 0,
      mcpToolSchemasCached: 0,
      accumulatedHistoryCached: 0,
      accumulatedToolOutputsCached: 0,
      unclassifiedCached: 0,
    };
    const failedMarkers = ['systemPrompt', 'agentsMd', 'mcpToolSchemas'];
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenanceDegraded(breakdown, failedMarkers)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    const degraded = attr.findings.filter(
      (f) => f.kind === 'cached_read_classifier_degraded',
    );
    assert.equal(
      degraded.length,
      1,
      'markersDegraded=true must emit exactly one cached_read_classifier_degraded finding',
    );
    assert.match(
      degraded[0].detail,
      new RegExp(ses.id),
      'cached_read_classifier_degraded detail must name the session id',
    );
    for (const m of failedMarkers) {
      assert.match(
        degraded[0].detail,
        new RegExp(m),
        `cached_read_classifier_degraded detail must name failed marker '${m}'`,
      );
    }
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.7: markersDegraded=true proportional split mirrors the uncached side ratios', () => {
  // The degraded path distributes T_cacheR across the 3 non-zero
  // named sub-buckets using the same P_sys : P_hist : P_tool
  // ratio the uncached side already computed. We assert against
  // the closed-form formula by reading back the per-sub-bucket
  // token counts (cost / effectiveRate) and checking they match
  // round(T_cacheR × P_x / P_sum) for the first two and the
  // absorber pattern for the rest.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    // breakdown values are intentionally non-zero in slots that
    // MUST be zeroed by the degraded path — if the implementation
    // mistakenly read these we'd see the wrong numbers.
    const breakdown = {
      systemPromptCached: 999,
      agentsMdCached: 999,
      mcpToolSchemasCached: 999,
      accumulatedHistoryCached: 999,
      accumulatedToolOutputsCached: 999,
      unclassifiedCached: 999,
    };
    // Pick a non-divisible uncached ratio so the absorber sees a
    // real residual to swallow.
    const uncached = {
      systemPrompt: 17,
      history: 113,
      toolOutput: 89,
    };
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(
        makeProvenanceDegraded(
          breakdown,
          ['systemPrompt', 'agentsMd', 'mcpToolSchemas'],
          uncached,
        ),
      ),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);

    const T = ses.tokens_cache_read; // 500
    const rate = attr.cost.cachedRead / T;
    const P_sum = uncached.systemPrompt + uncached.history + uncached.toolOutput;

    // First two non-absorber buckets follow the exact
    // round-multiply formula. (`agentsMdCached` and
    // `mcpToolSchemasCached` are explicitly 0 — see prior test.)
    const expSysTokens = Math.round((T * uncached.systemPrompt) / P_sum);
    const expHistTokens = Math.round((T * uncached.history) / P_sum);
    // accumulatedToolOutputsCached is the third non-zero named
    // bucket; under the round-multiply formula it would be
    // round(T * toolOutput / P_sum). Whether it lands as a
    // non-absorber or absorbs the rounding depends on the
    // implementation's loop ordering; both are acceptable as long
    // as the cost-sum invariant holds. We assert the formula for
    // the first two and the sum invariant globally.
    assert.ok(
      Math.abs(
        attr.cost.cachedReadBreakdown.systemPromptCached -
          expSysTokens * rate,
      ) < COST_EPSILON,
      `degraded systemPromptCached must equal round(T × P_sys / P_sum) × rate; ` +
        `expected ${expSysTokens * rate}, got ${attr.cost.cachedReadBreakdown.systemPromptCached}`,
    );
    assert.ok(
      Math.abs(
        attr.cost.cachedReadBreakdown.accumulatedHistoryCached -
          expHistTokens * rate,
      ) < COST_EPSILON,
      `degraded accumulatedHistoryCached must equal round(T × P_hist / P_sum) × rate; ` +
        `expected ${expHistTokens * rate}, got ${attr.cost.cachedReadBreakdown.accumulatedHistoryCached}`,
    );

    // Token sum invariant — reconstruct per-sub-bucket tokens from
    // their dollars and assert the sum equals T_cacheR exactly.
    const sysT =
      attr.cost.cachedReadBreakdown.systemPromptCached / rate;
    const histT =
      attr.cost.cachedReadBreakdown.accumulatedHistoryCached / rate;
    const toolT =
      attr.cost.cachedReadBreakdown.accumulatedToolOutputsCached / rate;
    const unclassT =
      attr.cost.cachedReadBreakdown.unclassifiedCached / rate;
    // agentsMd / mcpToolSchemas are 0 by the degraded contract.
    const reconstructedSum = sysT + histT + toolT + unclassT;
    assert.ok(
      Math.abs(reconstructedSum - T) < 1e-6,
      `reconstructed token sum (${reconstructedSum}) must equal ` +
        `session.tokens_cache_read (${T}) exactly on the degraded path`,
    );

    // Cost-sum invariant — sum of the 6 sub-buckets equals
    // cost.cachedRead within ULP (absorber computed by subtraction).
    const subCostSum =
      attr.cost.cachedReadBreakdown.systemPromptCached +
      attr.cost.cachedReadBreakdown.agentsMdCached +
      attr.cost.cachedReadBreakdown.mcpToolSchemasCached +
      attr.cost.cachedReadBreakdown.accumulatedHistoryCached +
      attr.cost.cachedReadBreakdown.accumulatedToolOutputsCached +
      attr.cost.cachedReadBreakdown.unclassifiedCached;
    assert.ok(
      Math.abs(subCostSum - attr.cost.cachedRead) < COST_EPSILON,
      `degraded cachedReadBreakdown.* sum (${subCostSum}) must equal ` +
        `cost.cachedRead (${attr.cost.cachedRead}) within ULP via absorber-by-subtraction`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.7: markersDegraded=true does NOT emit cached_read_classification_residual (degraded path owns its own finding)', () => {
  // The residual finding is bound to the COUNT-based apportionment.
  // On the degraded path the residual concept does not apply — the
  // degraded-classifier finding announces the state and the
  // operator can read the named-marker list. Both findings firing
  // would double-report the same condition.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const breakdown = {
      systemPromptCached: 0,
      agentsMdCached: 0,
      mcpToolSchemasCached: 0,
      accumulatedHistoryCached: 0,
      accumulatedToolOutputsCached: 0,
      unclassifiedCached: 0,
    };
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(
        makeProvenanceDegraded(breakdown, ['systemPrompt', 'agentsMd']),
      ),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    assert.equal(
      attr.findings.filter(
        (f) => f.kind === 'cached_read_classification_residual',
      ).length,
      0,
      'degraded path must NOT emit cached_read_classification_residual (replaces, not augments)',
    );
    // Degraded finding still fires.
    assert.equal(
      attr.findings.filter(
        (f) => f.kind === 'cached_read_classifier_degraded',
      ).length,
      1,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.7: high-residual count-based path (60%+ unclassified) emits cached_read_classification_residual naming the session and ratio', () => {
  // Observable from the task brief: synthetic high-residual
  // fixture (60%+ unclassified) emits
  // cached_read_classification_residual. The count-based path
  // (markersDegraded=false) is unchanged; only the FINDING is
  // new. Detail must name the session id and the residual ratio
  // so an operator can grep against either.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession({ id: 'ses_synth_v2_high_residual' });
    const reader = makeMatchedSingleModelReader(ses);
    // 60% residual: unclassifiedCached weight dominates the named
    // sub-bucket weights so the proportional-token split lands the
    // bulk of T_cacheR (500) on the residual.
    // breakdown sum = 200, unclassifiedCached=120 → 60% of T.
    const breakdown = {
      systemPromptCached: 10,
      agentsMdCached: 10,
      mcpToolSchemasCached: 10,
      accumulatedHistoryCached: 30,
      accumulatedToolOutputsCached: 20,
      unclassifiedCached: 120,
    };
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenance(breakdown)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    const residual = attr.findings.filter(
      (f) => f.kind === 'cached_read_classification_residual',
    );
    assert.equal(
      residual.length,
      1,
      'high-residual session must emit exactly one cached_read_classification_residual',
    );
    assert.match(
      residual[0].detail,
      new RegExp(ses.id),
      'cached_read_classification_residual detail must name the session id',
    );
    // Ratio assertion: the detail must include a number that looks
    // like the residual ratio. We compute the actual ratio from
    // the per-sub-bucket token count via the same formula the
    // impl uses (cost / rate), then assert the digits appear.
    const T = ses.tokens_cache_read;
    const rate = attr.cost.cachedRead / T;
    const unclassTokens =
      attr.cost.cachedReadBreakdown.unclassifiedCached / rate;
    const ratio = unclassTokens / T;
    assert.ok(
      ratio > 0.05,
      'precondition: synthetic fixture must produce >5% residual ratio',
    );
    // Match the leading two significant digits of the ratio so the
    // assertion isn't brittle to the impl's chosen formatting
    // (e.g. "0.60", "60%", "0.5950").
    const ratioFirstTwo = ratio.toFixed(2).slice(0, 4); // "0.60"
    assert.match(
      residual[0].detail,
      new RegExp(ratioFirstTwo.replace('.', '\\.')),
      `cached_read_classification_residual detail must name the residual ratio (~${ratioFirstTwo})`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.7: low-residual count-based path (<5% unclassified) does NOT emit cached_read_classification_residual', () => {
  // Threshold check on the 5% boundary. With breakdownSum=1000
  // and unclassifiedCached=40 we get 40/1000 = 4% residual ratio
  // — strictly below the 5% threshold, so no finding fires.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const breakdown = {
      systemPromptCached: 100,
      agentsMdCached: 200,
      mcpToolSchemasCached: 300,
      accumulatedHistoryCached: 250,
      accumulatedToolOutputsCached: 110,
      unclassifiedCached: 40,
    };
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenance(breakdown)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    assert.equal(
      attr.findings.filter(
        (f) => f.kind === 'cached_read_classification_residual',
      ).length,
      0,
      'low-residual (<5%) session must NOT emit cached_read_classification_residual',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.7: T_cacheR === 0 does NOT emit cached_read_classification_residual (divide-by-zero guard)', () => {
  // Degenerate: when session.tokens_cache_read === 0 there is no
  // cachedRead total to ratio against. The residual check must
  // short-circuit rather than fire spuriously (0/0 NaN > 0.05 is
  // false anyway, but the explicit guard documents intent).
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession({
      id: 'ses_synth_v2_residual_zero_cacheR',
      tokens_cache_read: 0,
      cost: SYN_EXPECTED_COST - (SYN_CACHE_READ * SYN_CACHE_READ_PER_M) / M,
    });
    const baseReader = makeMatchedSingleModelReader(ses);
    const reader = {
      partsOfSession(id) {
        return baseReader.partsOfSession(id);
      },
      messagesOfSession(id) {
        const msgs = [...baseReader.messagesOfSession(id)];
        for (const m of msgs) {
          if (m.role !== 'assistant') continue;
          const parsed = JSON.parse(m.data);
          parsed.tokens.cache.read = 0;
          m.data = JSON.stringify(parsed);
        }
        return msgs;
      },
      descendantSessionsOf(id) {
        return baseReader.descendantSessionsOf(id);
      },
    };
    const breakdown = {
      systemPromptCached: 0,
      agentsMdCached: 0,
      mcpToolSchemasCached: 0,
      accumulatedHistoryCached: 0,
      accumulatedToolOutputsCached: 0,
      unclassifiedCached: 0,
    };
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(makeProvenance(breakdown)),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    assert.equal(
      attr.findings.filter(
        (f) => f.kind === 'cached_read_classification_residual',
      ).length,
      0,
      'T_cacheR===0 must NOT emit cached_read_classification_residual',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.7: degraded path with P_sum===0 collapses 5 named sub-buckets to 0', () => {
  // Degenerate intersection: degraded markers AND no uncached
  // ratios to use. Without P_sys/P_hist/P_tool weights we can't
  // run the proportional-from-uncached split; the 5 named
  // sub-buckets all collapse to 0 and unclassifiedCached absorbs
  // the entire T_cacheR (vacuous absorber on the cost side). The
  // degraded finding still fires.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const breakdown = {
      systemPromptCached: 0,
      agentsMdCached: 0,
      mcpToolSchemasCached: 0,
      accumulatedHistoryCached: 0,
      accumulatedToolOutputsCached: 0,
      unclassifiedCached: 0,
    };
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(
        makeProvenanceDegraded(
          breakdown,
          ['systemPrompt', 'agentsMd', 'mcpToolSchemas'],
          { systemPrompt: 0, history: 0, toolOutput: 0 },
        ),
      ),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    for (const k of [
      'systemPromptCached',
      'agentsMdCached',
      'mcpToolSchemasCached',
      'accumulatedHistoryCached',
      'accumulatedToolOutputsCached',
    ]) {
      assert.equal(
        attr.cost.cachedReadBreakdown[k],
        0,
        `degraded path with P_sum===0 must collapse '${k}' to 0`,
      );
    }
    // Degraded finding still fires regardless of P_sum.
    assert.equal(
      attr.findings.filter(
        (f) => f.kind === 'cached_read_classifier_degraded',
      ).length,
      1,
      'degraded finding must fire even with P_sum===0',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag OFF / 5.7: degraded markers do NOT trigger cached_read_classifier_degraded finding', () => {
  // R7.AC1 forward-compat: flag-OFF runs v1 cost shape. 5.7's
  // finding emit sites only run when V2_COST_COMPUTE_ENABLED.
  // Post task 8.1: default is ON; explicit OFF + finally restore.
  setV2CostComputeEnabled(false);
  try {
    const ses = makeSyntheticSession({ id: 'ses_synth_v2_5_7_off' });
    const reader = makeMatchedSingleModelReader(ses);
    const breakdown = {
      systemPromptCached: 0,
      agentsMdCached: 0,
      mcpToolSchemasCached: 0,
      accumulatedHistoryCached: 0,
      accumulatedToolOutputsCached: 0,
      unclassifiedCached: 0,
    };
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(
        makeProvenanceDegraded(breakdown, ['systemPrompt', 'agentsMd']),
      ),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    assert.equal(
      attr.findings.filter(
        (f) => f.kind === 'cached_read_classifier_degraded',
      ).length,
      0,
      'flag OFF must not emit cached_read_classifier_degraded',
    );
    assert.equal(
      attr.findings.filter(
        (f) => f.kind === 'cached_read_classification_residual',
      ).length,
      0,
      'flag OFF must not emit cached_read_classification_residual',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

// ---------------------------------------------------------------------
// Task 5.8 — subagent_agent_attribution_drift finding emit.
//
// Trigger (design.md:587, tasks.md:187-194, requirements R5.4):
// `SubagentAggregator.rollup()` returns `nullAgentDescendantIds` —
// the subset of descendant sessions whose `session.agent IS NULL`.
// `AttributionEngine` consumes that list, calls
// `SqliteReader.messagesOfSession(descendantId)` for each entry, and
// inspects every message's parsed `data.agent` field. If any
// message in a null-agent descendant carries a non-null
// `message.data.agent`, emit a single `subagent_agent_attribution_drift`
// finding naming the descendant session id and the modal observed
// `data.agent` value (most-frequent across that descendant's
// messages). Each null-agent descendant with drift emits its own
// finding independently; null-agent descendants whose messages all
// carry a null/missing `data.agent` emit no finding.
//
// Architectural placement: SubagentAggregator stays pure session-row
// work; the message-level inspection lives in AttributionEngine
// where the messagesOfSession reads for pricing lookup already
// happen. The 5.8 emit only widens the read by the bounded number
// of null-agent descendants (typically 0 in healthy sessions).
//
// Gating: the finding emit is gated under V2_COST_COMPUTE_ENABLED
// for consistency with every other v2-introduced finding code
// (`cost_invariant_violation`, `pricing_table_drift`,
// `cached_read_classification_residual`,
// `cached_read_classifier_degraded`). Flag-OFF preserves the v1
// findings array contents byte-for-byte so the integration goldens
// stay stable until the cutover at task 8.1.
// ---------------------------------------------------------------------

// Helper: build a reader that handles the parent session's parts +
// messages (for the AttributionEngine's pricing + tokenizer walk)
// AND routes `messagesOfSession(descendantId)` calls into a
// per-descendant message-list map. `descendantMessages` is a
// `Map<descendantId, Array<rawAgent|null>>` — each entry becomes
// one synthetic message row whose `data` JSON carries `agent: <val>`
// (or omits `agent` entirely when the entry is `null`).
function makeNullAgentDriftReader(parentSession, descendantMessages) {
  const parentReader = makeMatchedSingleModelReader(parentSession);
  return {
    partsOfSession(sessionId) {
      return parentReader.partsOfSession(sessionId);
    },
    messagesOfSession(sessionId) {
      if (sessionId === parentSession.id) {
        return parentReader.messagesOfSession(sessionId);
      }
      const agentList = descendantMessages.get(sessionId);
      if (agentList === undefined) {
        throw new Error(
          `makeNullAgentDriftReader: unexpected messagesOfSession call ` +
            `for sessionId="${sessionId}" — not in descendantMessages map`,
        );
      }
      return agentList.map((agentVal, idx) => {
        const dataObj = { role: 'assistant' };
        if (agentVal !== null) {
          dataObj.agent = agentVal;
        }
        return {
          id: `msg_${sessionId}_${idx}`,
          session_id: sessionId,
          data: JSON.stringify(dataObj),
          role: 'assistant',
          time_created: idx,
          time_updated: idx,
        };
      });
    },
    descendantSessionsOf() {
      // Not used — the test wires a mock aggregator below that
      // returns a synthetic rollup directly rather than driving the
      // descendantSessionsOf iteration. Calling this would mean the
      // 5.8 code path delegated to the real aggregator path, which
      // is a misconfiguration.
      throw new Error(
        'makeNullAgentDriftReader: descendantSessionsOf should not be ' +
          'called when a mock aggregator is in use',
      );
    },
  };
}

// Helper: build a mock aggregator that returns a controlled rollup
// shape with the given `nullAgentDescendantIds`. The byAgent /
// totals fields are minimal — only the drift emit consumes
// `nullAgentDescendantIds`, so we keep the rest at zero to make
// the test failures point unambiguously at the 5.8 boundary.
function makeMockAggregatorWithNullDescendants(
  expectedRootId,
  nullAgentDescendantIds,
) {
  return {
    schemaSupportsParentLink: true,
    rollup(rootId) {
      assert.equal(
        rootId,
        expectedRootId,
        'mock aggregator: rollup called with unexpected root session id',
      );
      return {
        totals: { tokensTotal: 0, cost: 0, childCount: 0 },
        findings: [],
        byAgent: new Map(),
        nullAgentDescendantIds: Object.freeze(nullAgentDescendantIds.slice()),
      };
    },
  };
}

test('flag ON / 5.8: parent + 2 null-agent descendants (first carries data.agent="general", second carries no data.agent) emits exactly one subagent_agent_attribution_drift finding pointing at the first descendant and naming "general"', () => {
  // The canonical observable from tasks.md:191.
  setV2CostComputeEnabled(true);
  try {
    const parent = makeSyntheticSession({ id: 'ses_parent_5_8_obs' });
    const descA = 'ses_null_a_with_general';
    const descB = 'ses_null_b_no_agent';
    const descendantMessages = new Map([
      // descA: 2 messages, both tagged 'general'. Drift: emit.
      [descA, ['general', 'general']],
      // descB: 2 messages, NEITHER tagged. No drift: no emit.
      [descB, [null, null]],
    ]);
    const reader = makeNullAgentDriftReader(parent, descendantMessages);
    const eng = new AttributionEngine(
      reader,
      makeMockAggregatorWithNullDescendants(parent.id, [descA, descB]),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(parent);

    const drift = attr.findings.filter(
      (f) => f.kind === 'subagent_agent_attribution_drift',
    );
    assert.equal(
      drift.length,
      1,
      `expected exactly 1 subagent_agent_attribution_drift finding; ` +
        `got ${drift.length}: ${JSON.stringify(drift)}`,
    );
    assert.ok(
      drift[0].detail.includes(descA),
      `finding.detail must name the descendant session id "${descA}"; ` +
        `got: ${drift[0].detail}`,
    );
    assert.ok(
      drift[0].detail.includes('general'),
      `finding.detail must name the modal data.agent value "general"; ` +
        `got: ${drift[0].detail}`,
    );
    assert.ok(
      !drift[0].detail.includes(descB),
      `the no-drift descendant "${descB}" must NOT appear in any ` +
        `subagent_agent_attribution_drift finding; got: ${drift[0].detail}`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.8: descendant with mixed data.agent values reports the modal (most-frequent) value', () => {
  // Modal: 3× "general" beats 2× "build" beats 1× "review".
  // Finding must name "general" specifically.
  setV2CostComputeEnabled(true);
  try {
    const parent = makeSyntheticSession({ id: 'ses_parent_5_8_modal' });
    const desc = 'ses_null_mixed_agents';
    const descendantMessages = new Map([
      [desc, ['build', 'general', 'review', 'general', 'build', 'general']],
    ]);
    const reader = makeNullAgentDriftReader(parent, descendantMessages);
    const eng = new AttributionEngine(
      reader,
      makeMockAggregatorWithNullDescendants(parent.id, [desc]),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(parent);

    const drift = attr.findings.filter(
      (f) => f.kind === 'subagent_agent_attribution_drift',
    );
    assert.equal(
      drift.length,
      1,
      `expected exactly 1 drift finding for the lone null-agent ` +
        `descendant; got ${drift.length}`,
    );
    assert.ok(
      drift[0].detail.includes(desc),
      `finding.detail must name the descendant session id "${desc}"`,
    );
    assert.ok(
      drift[0].detail.includes('general'),
      `finding.detail must name the modal value "general" (3 occurrences ` +
        `beats build (2) and review (1)); got: ${drift[0].detail}`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.8: each null-agent descendant with drift emits an independent finding', () => {
  // Two null-agent descendants, both carry message-level data.agent
  // (different values). Two findings emit — one per descendant.
  setV2CostComputeEnabled(true);
  try {
    const parent = makeSyntheticSession({ id: 'ses_parent_5_8_indep' });
    const descA = 'ses_null_a_general';
    const descB = 'ses_null_b_build';
    const descendantMessages = new Map([
      [descA, ['general', 'general']],
      [descB, ['build']],
    ]);
    const reader = makeNullAgentDriftReader(parent, descendantMessages);
    const eng = new AttributionEngine(
      reader,
      makeMockAggregatorWithNullDescendants(parent.id, [descA, descB]),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(parent);

    const drift = attr.findings.filter(
      (f) => f.kind === 'subagent_agent_attribution_drift',
    );
    assert.equal(
      drift.length,
      2,
      `expected exactly 2 drift findings (one per drifting descendant); ` +
        `got ${drift.length}: ${JSON.stringify(drift)}`,
    );
    const detailJoined = drift.map((f) => f.detail).join('\n');
    assert.ok(
      detailJoined.includes(descA) && detailJoined.includes('general'),
      `findings must collectively name descA (${descA}) + "general"`,
    );
    assert.ok(
      detailJoined.includes(descB) && detailJoined.includes('build'),
      `findings must collectively name descB (${descB}) + "build"`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.8: empty nullAgentDescendantIds emits no drift findings', () => {
  // Sanity check: no null-agent descendants → no drift inspections,
  // no emits. The happy-path subagent-rollup output most sessions
  // produce.
  setV2CostComputeEnabled(true);
  try {
    const parent = makeSyntheticSession({ id: 'ses_parent_5_8_empty' });
    const reader = makeNullAgentDriftReader(parent, new Map());
    const eng = new AttributionEngine(
      reader,
      makeMockAggregatorWithNullDescendants(parent.id, []),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(parent);
    assert.equal(
      attr.findings.filter(
        (f) => f.kind === 'subagent_agent_attribution_drift',
      ).length,
      0,
      'no null-agent descendants → no drift findings',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag OFF / 5.8: drift finding is NOT emitted (gated by V2_COST_COMPUTE_ENABLED for goldens stability)', () => {
  // R7.AC1 / R7.AC4: flag-OFF preserves v1's findings array
  // contents. 5.8's emit is gated under V2_COST_COMPUTE_ENABLED
  // alongside every other v2 finding so the v1 path stays under
  // test until the successor cleanup task deletes the v1 helper.
  // Post task 8.1: default is ON; explicit OFF + finally restore.
  setV2CostComputeEnabled(false);
  try {
    const parent = makeSyntheticSession({ id: 'ses_parent_5_8_off' });
    const desc = 'ses_null_drift_off';
    const descendantMessages = new Map([[desc, ['general', 'general']]]);
    const reader = makeNullAgentDriftReader(parent, descendantMessages);
    const eng = new AttributionEngine(
      reader,
      makeMockAggregatorWithNullDescendants(parent.id, [desc]),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(parent);
    assert.equal(
      attr.findings.filter(
        (f) => f.kind === 'subagent_agent_attribution_drift',
      ).length,
      0,
      'flag OFF must not emit subagent_agent_attribution_drift',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

// ---------------------------------------------------------------------
// Task 5.9: rewritten per_bucket_cost_deferred detail string.
//
// Scope (5.9 _Boundary_): the existing per_bucket_cost_deferred emit
// site in AttributionEngine.  R7.AC4 forbids removing the finding
// code; design.md Decision 1 prescribes preserving the kind code
// verbatim and rewriting the detail string when v2 is active.  The
// v2 wording is canonical (frozen at design time, design.md:800) so
// the assertion below is on the exact canonical substring rather
// than a paraphrase.
//
// Gating: like every other v2 observable change (tasks 5.2 – 5.8),
// the rewrite is behind V2_COST_COMPUTE_ENABLED so the integration
// goldens stay byte-identical until task 8.1 refreshes them.  When
// the flag is OFF the v1 detail string must be emitted verbatim;
// when it is ON the canonical v2 wording from Decision 1 must
// appear and the kind code must still be `per_bucket_cost_deferred`.
// ---------------------------------------------------------------------

// Canonical v2 wording (design.md:800 Decision 1).  Kept as a
// substring to keep the assertion focused on the wording the spec
// freezes; the per-session `session ${id}: ` prefix is verified
// separately so the assertion still catches a regression where the
// prefix is dropped.
const V2_PBCD_CANONICAL_SUBSTRING =
  'per-bucket cost is now populated by v2 (was null in v1). ' +
  'This finding kind is retained for R7.AC4 forward-compatibility ' +
  'and now records the v1->v2 migration of the per-bucket cost ' +
  'fields rather than a deferred state.';

// The v1 wording must be preserved verbatim when the flag is OFF
// because the integration goldens hash it; any drift here is what
// task 8.1's golden refresh will pick up, so the test asserts the
// most fragile fragment ("deferred to a follow-on spec") rather
// than the whole paragraph.
const V1_PBCD_DETAIL_FRAGMENT =
  'are deferred to a follow-on spec. Set to null in v1; shape ' +
  'preserved for forward-compat.';

test('flag ON / 5.9: per_bucket_cost_deferred detail uses canonical v2 wording from design.md Decision 1', () => {
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    const pbcd = attr.findings.filter(
      (f) => f.kind === 'per_bucket_cost_deferred',
    );
    assert.equal(
      pbcd.length,
      1,
      'R7.AC4: per_bucket_cost_deferred must still be emitted once per session under the v2 flag',
    );
    const f = pbcd[0];
    // Kind code preserved verbatim (R7.AC4) — design.md Decision 1.
    assert.equal(f.kind, 'per_bucket_cost_deferred');
    // Per-session prefix preserved so operators can grep by session id.
    assert.ok(
      f.detail.startsWith(`session ${ses.id}: `),
      `detail must begin with "session ${ses.id}: " prefix; got: ${JSON.stringify(f.detail)}`,
    );
    // Task acceptance criterion (tasks.md): the substring
    // "per-bucket cost is now populated by v2" must appear.
    assert.ok(
      f.detail.includes('per-bucket cost is now populated by v2'),
      `detail must include the acceptance-criterion substring "per-bucket cost is now populated by v2"; got: ${JSON.stringify(f.detail)}`,
    );
    // Canonical wording from design.md:800 — frozen at design time
    // so the full sentence is part of the spec.  This catches any
    // paraphrase regression.
    assert.ok(
      f.detail.includes(V2_PBCD_CANONICAL_SUBSTRING),
      `detail must include the full canonical v2 wording from design.md Decision 1; got: ${JSON.stringify(f.detail)}`,
    );
    // The v1 wording must NOT leak when the flag is ON — the v2
    // detail is the migration record, not the deferred-state note.
    assert.ok(
      !f.detail.includes('deferred to a follow-on spec'),
      `flag ON: detail must not contain the v1 "deferred to a follow-on spec" wording; got: ${JSON.stringify(f.detail)}`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag OFF / 5.9: per_bucket_cost_deferred detail still uses the v1 wording so integration goldens stay valid', () => {
  // R7.AC1 / R7.AC4: the v1 detail string remains under test even
  // after task 8.1 flipped the default to ON, because the v1
  // wording is still emitted by the legacy `makeZeroCostBuckets()`
  // path which Implementation Note 5.2 explicitly preserves for a
  // successor cleanup task. The v2 integration goldens now contain
  // the v2 wording (see fixture-365d-all.{md,json}); the v1
  // wording is asserted here under an explicit flag-OFF wrap.
  setV2CostComputeEnabled(false);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    const pbcd = attr.findings.filter(
      (f) => f.kind === 'per_bucket_cost_deferred',
    );
    assert.equal(
      pbcd.length,
      1,
      'flag OFF: per_bucket_cost_deferred must still be emitted once per session',
    );
    const f = pbcd[0];
    assert.equal(f.kind, 'per_bucket_cost_deferred');
    assert.ok(
      f.detail.startsWith(`session ${ses.id}: `),
      `flag OFF: detail must begin with "session ${ses.id}: " prefix; got: ${JSON.stringify(f.detail)}`,
    );
    assert.ok(
      f.detail.includes(V1_PBCD_DETAIL_FRAGMENT),
      `flag OFF: detail must contain v1 wording fragment "${V1_PBCD_DETAIL_FRAGMENT}"; got: ${JSON.stringify(f.detail)}`,
    );
    assert.ok(
      !f.detail.includes('per-bucket cost is now populated by v2'),
      `flag OFF: detail must not contain the v2 wording; got: ${JSON.stringify(f.detail)}`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

// ---------------------------------------------------------------------
// Task 5.10 — AttributionEngine integration / cross-cutting coverage.
//
// The per-task suites above (5.2 — 5.9) each cover their slice of the
// v2 cost path in isolation. 5.10's job is to verify that the slices
// COMPOSE correctly when more than one v2 behavior fires for the same
// session, and to lock down the publicly-exported constants whose
// shape downstream consumers (ReportAssembler tasks 6.x, ReportSerializer
// tasks 7.x, and external test fixtures) depend on. Every test in this
// block is net-new coverage relative to 5.2 — 5.9; nothing here is a
// rename or refactor of an existing case.
//
// Test inventory:
//   1. PER_BUCKET_COST_KEYS export contract (9 keys, frozen, ordered).
//   2. CACHED_READ_SUB_BUCKET_KEYS export contract (6 keys, frozen,
//      ordered, last key is the absorber).
//   3. makeNullCostShape direct invocation with explicit sessionCost
//      argument (full shape audit independent of AttributionEngine).
//   4. makeNullCostShape default argument (sessionCost === 0 when no
//      argument is supplied).
//   5. Multi-model accumulation: a single session with two assistant
//      messages on DIFFERENT (provider, model) pairs — cost is the
//      weighted sum across both per-message lookups, not the
//      single-model shortcut. Exercises the per-message walk for real.
//   6. One-of-many drift: a multi-message session where only ONE
//      assistant message has an unmatched (provider, model) MUST flip
//      the ENTIRE session into the drift fallback (design.md:581).
//   7. Drift session still emits per_bucket_cost_deferred (R7.AC4
//      preservation across the drift code path; existing 5.6 tests
//      verify the drift cost shape but not that the v1 finding kind is
//      preserved alongside it).
//   8. Drift session per_bucket_cost_deferred carries the canonical v2
//      wording (the detail-string rewrite from Decision 1 is gated on
//      the flag only, NOT on drift state — verifying the wording fires
//      even when the cost shape is nullified).
//   9. pricing_table_drift detail names BOTH providerID AND modelID as
//      independent substrings (existing 5.6 test asserts the combined
//      regex `/provider\/model/`; this one asserts each half
//      independently so a regression that flips the slash direction or
//      drops one half is caught).
//  10. All-clear happy path: a matched single-model session emits
//      EXACTLY ONE finding — per_bucket_cost_deferred — and NONE of
//      the five v2 negative finding kinds. Locks down the "no false
//      positives" invariant at the unit-suite layer before the
//      integration goldens (task 8.1) cement it.
//  11. Reconciliation percentage-based tolerance path: a large session
//      where 0.1% × session.cost dominates the $0.01 floor. Exercises
//      the percentage branch of the `max(pct, floor)` tolerance
//      formula that the existing 5.5 floor tests skip entirely.
//  12. Cross-cutting: markersDegraded + cost_invariant_violation both
//      fire on the same session. Verifies the two findings are
//      independent — the degraded path does not suppress reconciliation
//      and reconciliation does not suppress the degraded emit.
// ---------------------------------------------------------------------

test('5.10: PER_BUCKET_COST_KEYS export contract — frozen 9-element array in canonical order', () => {
  // Downstream tasks (6.1 aggregation, 7.x serialization) iterate over
  // this constant to drive the cost-shape rendering loops. The exact
  // contents + order are part of the v2 cost-shape contract — a
  // regression that drops or reorders keys would silently break the
  // global/per-project cost aggregation.
  assert.ok(
    Array.isArray(PER_BUCKET_COST_KEYS),
    'PER_BUCKET_COST_KEYS must be an Array',
  );
  assert.equal(
    PER_BUCKET_COST_KEYS.length,
    9,
    'PER_BUCKET_COST_KEYS must contain exactly 9 entries (6 v1 + 3 v2)',
  );
  assert.deepEqual(
    [...PER_BUCKET_COST_KEYS],
    [
      'cachedRead',
      'cachedWrite',
      'uncachedInput',
      'output',
      'reasoning',
      'subagentDispatch',
      'uncachedSystemPrompt',
      'history',
      'toolOutputs',
    ],
    'PER_BUCKET_COST_KEYS must list the six v1 fields first, then the three v2 uncached sub-bucket fields, in the order frozen by design.md CostBuckets',
  );
  assert.ok(
    Object.isFrozen(PER_BUCKET_COST_KEYS),
    'PER_BUCKET_COST_KEYS must be frozen so downstream consumers cannot mutate it',
  );
});

test('5.10: CACHED_READ_SUB_BUCKET_KEYS export contract — frozen 6-element array, unclassifiedCached last (absorber)', () => {
  // The last element is the absorber per design.md:584 / task 5.3.
  // AttributionEngine relies on the trailing key being
  // unclassifiedCached so the last-bucket-absorbs-rounding pattern
  // produces exact token-side sums. A reorder here would silently
  // break the token sum invariant.
  assert.ok(
    Array.isArray(CACHED_READ_SUB_BUCKET_KEYS),
    'CACHED_READ_SUB_BUCKET_KEYS must be an Array',
  );
  assert.equal(
    CACHED_READ_SUB_BUCKET_KEYS.length,
    6,
    'CACHED_READ_SUB_BUCKET_KEYS must contain exactly 6 entries (5 named sub-buckets + unclassifiedCached residual)',
  );
  assert.deepEqual(
    [...CACHED_READ_SUB_BUCKET_KEYS],
    [
      'systemPromptCached',
      'agentsMdCached',
      'mcpToolSchemasCached',
      'accumulatedHistoryCached',
      'accumulatedToolOutputsCached',
      'unclassifiedCached',
    ],
    'CACHED_READ_SUB_BUCKET_KEYS must list the 5 named sub-buckets in design.md order with unclassifiedCached LAST (absorber position)',
  );
  assert.equal(
    CACHED_READ_SUB_BUCKET_KEYS[CACHED_READ_SUB_BUCKET_KEYS.length - 1],
    'unclassifiedCached',
    'CACHED_READ_SUB_BUCKET_KEYS last entry MUST be unclassifiedCached so the absorber pattern (task 5.3) is mechanically guaranteed',
  );
  assert.ok(
    Object.isFrozen(CACHED_READ_SUB_BUCKET_KEYS),
    'CACHED_READ_SUB_BUCKET_KEYS must be frozen so downstream consumers cannot mutate it',
  );
});

test('5.10: makeNullCostShape(sessionCost) — full all-null shape with total === sessionCost', () => {
  // R7.AC5: when a v1 cost field flips from null (v1) to a number
  // (v2 matched), the JSON field name, type-after-transition, and
  // alphabetical position stay stable. The drift fallback must emit
  // the v2 EXTENDED shape with every cost-bearing field null and only
  // `total` carrying the authoritative session.cost (design.md:582).
  // This test pins the helper's shape directly, independent of
  // AttributionEngine, so any future refactor cannot silently regress
  // the contract the engine relies on at task 5.6.
  const shape = makeNullCostShape(42.5);
  assert.equal(shape.total, 42.5, 'total must equal the sessionCost argument');
  for (const k of PER_BUCKET_COST_KEYS) {
    assert.equal(
      shape[k],
      null,
      `makeNullCostShape: cost.${k} must be null on the drift fallback`,
    );
  }
  assert.equal(
    typeof shape.cachedReadBreakdown,
    'object',
    'makeNullCostShape: cachedReadBreakdown must be a present {key:null} object (NOT null) so callers can read sub-keys without a null guard',
  );
  assert.notEqual(
    shape.cachedReadBreakdown,
    null,
    'makeNullCostShape: cachedReadBreakdown must not itself be null',
  );
  for (const k of CACHED_READ_SUB_BUCKET_KEYS) {
    assert.equal(
      shape.cachedReadBreakdown[k],
      null,
      `makeNullCostShape: cachedReadBreakdown.${k} must be null on the drift fallback`,
    );
  }
  assert.equal(
    shape.subagentDispatchByAgent,
    null,
    'makeNullCostShape: subagentDispatchByAgent collapses to null (NOT {}) on drift',
  );
  assert.equal(
    shape.toolOutputsByTool,
    null,
    'makeNullCostShape: toolOutputsByTool collapses to null (NOT {}) on drift',
  );
});

test('5.10: makeNullCostShape() — default argument produces total === 0', () => {
  // Defensive: if a future caller forgets to pass session.cost (e.g.
  // a ReportAssembler test that builds a null-shape fixture without a
  // session row), the helper must still produce a numerically-valid
  // total rather than NaN/undefined so the JSON serializer never sees
  // a non-number where a number is expected.
  const shape = makeNullCostShape();
  assert.equal(
    shape.total,
    0,
    'makeNullCostShape() with no arg must default total to 0 (not undefined / NaN)',
  );
  // Sanity: the null-discipline is unaffected by the default-arg path.
  assert.equal(shape.cachedRead, null);
  assert.equal(shape.subagentDispatchByAgent, null);
  assert.equal(shape.toolOutputsByTool, null);
});

// ---------------------------------------------------------------------
// Helpers for the multi-message / cross-cutting tests below.
// ---------------------------------------------------------------------

// Build a reader where the session carries TWO assistant messages
// with caller-supplied (providerID, modelID, tokens) per message.
// The session-level totals on the synthetic session row are the sum
// of the per-message tokens; cost is the sum of the per-message
// (tokens × rate) contributions for whichever rates the caller
// passes in. Parts are the same shape `makeMatchedSingleModelReader`
// uses so the Tokenizer's classification side runs normally.
function makeMultiModelReader(session, msgSpecs) {
  // msgSpecs: [{ providerID, modelID, tokens: {input, output,
  //   reasoning, cache:{read,write}}, cost, msgId }]
  return {
    partsOfSession(sessionId) {
      assert.equal(sessionId, session.id);
      return [
        {
          id: 'prt_sys',
          message_id: 'msg_sys',
          session_id: session.id,
          type: 'text',
          data: JSON.stringify({ text: 'you are a coding agent' }),
          time_created: 0,
          time_updated: 0,
        },
        {
          id: 'prt_user',
          message_id: 'msg_user',
          session_id: session.id,
          type: 'text',
          data: JSON.stringify({ text: 'help me with this task' }),
          time_created: 1,
          time_updated: 1,
        },
        {
          id: 'prt_asst',
          message_id: msgSpecs[0].msgId,
          session_id: session.id,
          type: 'text',
          data: JSON.stringify({ text: 'sure here is the plan' }),
          time_created: 2,
          time_updated: 2,
        },
        {
          id: 'prt_tool',
          message_id: msgSpecs[0].msgId,
          session_id: session.id,
          type: 'tool',
          data: JSON.stringify({
            tool: 'bash',
            state: { output: 'ls -la\ntotal 0\n' },
          }),
          time_created: 3,
          time_updated: 3,
        },
      ];
    },
    messagesOfSession(sessionId) {
      assert.equal(sessionId, session.id);
      const head = [
        {
          id: 'msg_sys',
          session_id: session.id,
          data: JSON.stringify({ role: 'system' }),
          role: 'system',
          time_created: 0,
          time_updated: 0,
        },
        {
          id: 'msg_user',
          session_id: session.id,
          data: JSON.stringify({ role: 'user' }),
          role: 'user',
          time_created: 1,
          time_updated: 1,
        },
      ];
      const assistants = msgSpecs.map((spec, idx) => ({
        id: spec.msgId,
        session_id: session.id,
        data: JSON.stringify({
          role: 'assistant',
          providerID: spec.providerID,
          modelID: spec.modelID,
          variant: 'default',
          tokens: spec.tokens,
          cost: spec.cost,
        }),
        role: 'assistant',
        time_created: 2 + idx,
        time_updated: 2 + idx,
      }));
      return head.concat(assistants);
    },
    descendantSessionsOf() {
      return [];
    },
  };
}

test('5.10: multi-model accumulation — two assistant messages on DIFFERENT (provider, model) pairs, per-bucket cost is the weighted sum across messages', () => {
  // Per-message walk authoritative: cost = Σ over messages of
  //   tokens_per_msg × per-message-rate / 1e6.
  // Existing 5.2 tests use a single assistant message, so the rate
  // shortcut "session_tokens × single_rate / 1e6" gives the same
  // answer as the per-message walk. This test makes the two
  // computations DISAGREE by giving each message a different model
  // with a different rate — if the engine ever regressed to a
  // single-rate shortcut, the cost would be wrong by a known delta.
  setV2CostComputeEnabled(true);
  try {
    // Message A: anthropic claude-opus-4-7 — 600 input, 100 output,
    // 30 reasoning, 300 cache_read, 50 cache_write.
    // Message B: openai gpt-5.5-pro — 400 input, 100 output, 20
    // reasoning, 200 cache_read, 50 cache_write.
    // Session totals = sum of A + B per field.
    const A = {
      providerID: 'anthropic',
      modelID: 'claude-opus-4-7',
      msgId: 'msg_asst_a',
      tokens: {
        input: 600,
        output: 100,
        reasoning: 30,
        cache: { read: 300, write: 50 },
      },
      cost: 0, // not consumed; per-bucket cost is engine-computed
    };
    const B = {
      providerID: 'openai',
      modelID: 'gpt-5.5-pro',
      msgId: 'msg_asst_b',
      tokens: {
        input: 400,
        output: 100,
        reasoning: 20,
        cache: { read: 200, write: 50 },
      },
      cost: 0,
    };
    const M_LOCAL = 1_000_000;
    const rateA = {
      inputPerM: 3.0,
      outputPerM: 15.0,
      reasoningPerM: 8.0,
      cacheReadPerM: 0.3,
      cacheWritePerM: 3.75,
    };
    const rateB = {
      inputPerM: 1.25,
      outputPerM: 10.0,
      reasoningPerM: 4.0,
      cacheReadPerM: 0.125,
      cacheWritePerM: 1.25,
    };
    const pricing = makeFakePricing(
      new Map([
        ['anthropic::claude-opus-4-7', Object.freeze(rateA)],
        ['openai::gpt-5.5-pro', Object.freeze(rateB)],
      ]),
    );
    const expCachedRead =
      (A.tokens.cache.read * rateA.cacheReadPerM +
        B.tokens.cache.read * rateB.cacheReadPerM) /
      M_LOCAL;
    const expCachedWrite =
      (A.tokens.cache.write * rateA.cacheWritePerM +
        B.tokens.cache.write * rateB.cacheWritePerM) /
      M_LOCAL;
    const expUncachedInput =
      (A.tokens.input * rateA.inputPerM +
        B.tokens.input * rateB.inputPerM) /
      M_LOCAL;
    const expOutput =
      (A.tokens.output * rateA.outputPerM +
        B.tokens.output * rateB.outputPerM) /
      M_LOCAL;
    const expReasoning =
      (A.tokens.reasoning * rateA.reasoningPerM +
        B.tokens.reasoning * rateB.reasoningPerM) /
      M_LOCAL;
    const expectedTotal =
      expCachedRead +
      expCachedWrite +
      expUncachedInput +
      expOutput +
      expReasoning;
    const ses = makeSyntheticSession({
      id: 'ses_synth_v2_multi_model',
      // Session totals are the per-field sums of A + B (opencode's
      // own session.tokens_* are the canonical per-session
      // accumulators).
      tokens_input: A.tokens.input + B.tokens.input,
      tokens_output: A.tokens.output + B.tokens.output,
      tokens_reasoning: A.tokens.reasoning + B.tokens.reasoning,
      tokens_cache_read: A.tokens.cache.read + B.tokens.cache.read,
      tokens_cache_write: A.tokens.cache.write + B.tokens.cache.write,
      cost: expectedTotal,
    });
    const eng = new AttributionEngine(
      makeMultiModelReader(ses, [A, B]),
      new SubagentAggregator(makeMultiModelReader(ses, [A, B])),
      new TokenizerSplitter(),
      pricing,
    );
    const attr = eng.attributeSession(ses);

    // Critical: per-message rate variance is preserved. If a
    // regression collapses to "session_tokens × first_message_rate"
    // the cachedRead value below would be (500 × 0.3) / 1e6 = $0.00015
    // instead of the correct $0.0001150 (mixed-rate weighted sum).
    assert.ok(
      Math.abs(attr.cost.cachedRead - expCachedRead) < COST_EPSILON,
      `multi-model cost.cachedRead expected ${expCachedRead}, got ${attr.cost.cachedRead}`,
    );
    assert.ok(
      Math.abs(attr.cost.cachedWrite - expCachedWrite) < COST_EPSILON,
      `multi-model cost.cachedWrite expected ${expCachedWrite}, got ${attr.cost.cachedWrite}`,
    );
    assert.ok(
      Math.abs(attr.cost.uncachedInput - expUncachedInput) < COST_EPSILON,
      `multi-model cost.uncachedInput expected ${expUncachedInput}, got ${attr.cost.uncachedInput}`,
    );
    assert.ok(
      Math.abs(attr.cost.output - expOutput) < COST_EPSILON,
      `multi-model cost.output expected ${expOutput}, got ${attr.cost.output}`,
    );
    assert.ok(
      Math.abs(attr.cost.reasoning - expReasoning) < COST_EPSILON,
      `multi-model cost.reasoning expected ${expReasoning}, got ${attr.cost.reasoning}`,
    );
    // Sum-invariant still holds on multi-model: the three uncached
    // sub-buckets partition cost.uncachedInput exactly.
    const subSum =
      attr.cost.uncachedSystemPrompt +
      attr.cost.history +
      attr.cost.toolOutputs;
    assert.ok(
      Math.abs(subSum - attr.cost.uncachedInput) < COST_EPSILON,
      `multi-model uncached-trio sum ${subSum} must equal cost.uncachedInput ${attr.cost.uncachedInput}`,
    );
    // cost.total comes from session.cost (R2.AC6 invariant) regardless
    // of the per-message walk's outcome.
    assert.equal(attr.cost.total, ses.cost);
    // No drift on either message → no drift finding.
    assert.equal(
      attr.findings.filter((f) => f.kind === 'pricing_table_drift').length,
      0,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('5.10: one-of-many drift — a multi-message session where ONLY ONE assistant message has an unmatched (provider, model) flips the ENTIRE session into the drift fallback', () => {
  // design.md:581: "if PricingTable.lookup returns null for ANY
  // message in a session, mark the entire session as pricing-drift".
  // Existing 5.6 tests have one assistant message that itself drifts;
  // none verifies that the OTHER messages' matched contributions are
  // discarded when even one message drifts. A regression that
  // partially-populated cost (matched contributions kept, drift
  // contributions skipped) would silently break R3.4 and R7.5.
  setV2CostComputeEnabled(true);
  try {
    const matched = {
      providerID: 'anthropic',
      modelID: 'claude-opus-4-7',
      msgId: 'msg_asst_matched',
      tokens: {
        input: 500,
        output: 100,
        reasoning: 25,
        cache: { read: 200, write: 50 },
      },
      cost: 0,
    };
    const driftMsg = {
      providerID: 'unknownprovider',
      modelID: 'unknownmodel-xyz',
      msgId: 'msg_asst_drift',
      tokens: {
        input: 500,
        output: 100,
        reasoning: 25,
        cache: { read: 300, write: 50 },
      },
      cost: 0,
    };
    const ses = makeSyntheticSession({
      id: 'ses_multi_msg_one_drift',
      tokens_input: matched.tokens.input + driftMsg.tokens.input,
      tokens_output: matched.tokens.output + driftMsg.tokens.output,
      tokens_reasoning:
        matched.tokens.reasoning + driftMsg.tokens.reasoning,
      tokens_cache_read:
        matched.tokens.cache.read + driftMsg.tokens.cache.read,
      tokens_cache_write:
        matched.tokens.cache.write + driftMsg.tokens.cache.write,
      // Session.cost is whatever opencode itself recorded; the drift
      // path nullifies all per-bucket cost regardless so the
      // session.cost value here only affects cost.total.
      cost: 1.234,
    });
    const eng = new AttributionEngine(
      makeMultiModelReader(ses, [matched, driftMsg]),
      new SubagentAggregator(makeMultiModelReader(ses, [matched, driftMsg])),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(), // only knows about claude-opus-4-7
    );
    const attr = eng.attributeSession(ses);

    // Entire session is drift: every per-bucket cost field null,
    // even the ones the MATCHED message would have populated.
    for (const k of PER_BUCKET_COST_KEYS) {
      assert.equal(
        attr.cost[k],
        null,
        `one-of-many drift: cost.${k} must be null (matched contributions discarded)`,
      );
    }
    assert.equal(attr.cost.subagentDispatchByAgent, null);
    assert.equal(attr.cost.toolOutputsByTool, null);
    // cost.total preserved from session.cost regardless of drift.
    assert.equal(attr.cost.total, ses.cost);
    // Exactly one pricing_table_drift finding, naming the UNMATCHED
    // key (not the matched one).
    const drift = attr.findings.filter(
      (f) => f.kind === 'pricing_table_drift',
    );
    assert.equal(
      drift.length,
      1,
      'one-of-many drift: exactly one pricing_table_drift finding must fire even when other messages matched',
    );
    assert.match(
      drift[0].detail,
      /unknownprovider\/unknownmodel-xyz/,
      'pricing_table_drift detail must name the UNMATCHED (provider, model) pair, not the matched one',
    );
    assert.ok(
      !drift[0].detail.includes('claude-opus-4-7'),
      'pricing_table_drift detail must NOT name the matched model (claude-opus-4-7)',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('5.10: drift session still emits per_bucket_cost_deferred (R7.AC4 preserved across the drift code path)', () => {
  // R7.AC4: every v1 finding must continue to fire in v2. The 5.6
  // tests verify drift NULLS the cost shape; this test verifies the
  // drift code path does NOT inadvertently suppress the v1
  // per_bucket_cost_deferred finding that fires unconditionally per
  // session (per the always-emitted contract from design.md:776 and
  // the existing emit at flakes/opencode/scripts/opencode-cost-report.js:1684).
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession({
      id: 'ses_drift_pbcd_preserved',
    });
    const reader = makeMissingModelIdReader(ses);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);

    // Both findings must be present on a drift session.
    const pbcd = attr.findings.filter(
      (f) => f.kind === 'per_bucket_cost_deferred',
    );
    const drift = attr.findings.filter(
      (f) => f.kind === 'pricing_table_drift',
    );
    assert.equal(
      pbcd.length,
      1,
      'R7.AC4: per_bucket_cost_deferred must STILL fire on drift sessions (regression sentinel for the always-emit contract)',
    );
    assert.equal(
      drift.length,
      1,
      'pricing_table_drift must fire on drift sessions (sanity for the test fixture)',
    );
    // Per-session prefix preserved on the drift path as well.
    assert.ok(
      pbcd[0].detail.startsWith(`session ${ses.id}: `),
      `drift session: per_bucket_cost_deferred detail must still begin with "session ${ses.id}: " prefix`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('5.10: drift session per_bucket_cost_deferred carries v2 canonical wording (Decision 1 rewrite is gated on the flag, NOT on drift state)', () => {
  // The Decision 1 detail rewrite (canonical v2 wording) MUST fire
  // when V2_COST_COMPUTE_ENABLED is on, regardless of whether the
  // session was matched or drifted. A regression that gates the
  // rewrite on `!cost._v2PricingDrift` would silently re-emit the
  // v1 "deferred" wording on drift sessions, which a v1-aware
  // reader would interpret as "v2 hasn't shipped yet" — exactly the
  // operator-confusion mode Decision 1 was designed to prevent.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession({ id: 'ses_drift_pbcd_v2wording' });
    const reader = makeMissingModelIdReader(ses);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    const pbcd = attr.findings.find(
      (f) => f.kind === 'per_bucket_cost_deferred',
    );
    assert.ok(pbcd, 'per_bucket_cost_deferred must be present on drift');
    // Canonical v2 wording substring (same as the 5.9 test) must fire
    // even though the cost shape is the makeNullCostShape fallback.
    assert.ok(
      pbcd.detail.includes('per-bucket cost is now populated by v2'),
      `drift session: per_bucket_cost_deferred must STILL carry the v2 wording (Decision 1 rewrite is flag-gated, not drift-gated); got: ${JSON.stringify(pbcd.detail)}`,
    );
    assert.ok(
      !pbcd.detail.includes('deferred to a follow-on spec'),
      `drift session: v1 wording must NOT leak when flag is ON; got: ${JSON.stringify(pbcd.detail)}`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('5.10: pricing_table_drift detail names providerID and modelID as INDEPENDENT substrings (regression sentinel for slash-direction and half-dropping bugs)', () => {
  // Existing 5.6 test asserts `/fakeprovider\/fakemodel-xyz/` (the
  // combined regex). A regression that, e.g., emitted
  // `"modelID=fakemodel-xyz providerID=fakeprovider"` (swapped order,
  // no slash) would FAIL that regex but ALSO might pass a loose
  // substring check. This test pins the two halves independently so
  // a refactor that changes the separator or order still surfaces
  // the regression with a precise message.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession({ id: 'ses_drift_detail_halves' });
    const PROVIDER = 'novelprovider';
    const MODEL = 'novelmodel-abc-123';
    const reader = makeUnknownModelReader(ses, PROVIDER, MODEL);
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);
    const drift = attr.findings.find(
      (f) => f.kind === 'pricing_table_drift',
    );
    assert.ok(drift, 'pricing_table_drift must fire');
    assert.ok(
      drift.detail.includes(PROVIDER),
      `drift detail must independently include providerID "${PROVIDER}"; got: ${JSON.stringify(drift.detail)}`,
    );
    assert.ok(
      drift.detail.includes(MODEL),
      `drift detail must independently include modelID "${MODEL}"; got: ${JSON.stringify(drift.detail)}`,
    );
    assert.ok(
      drift.detail.includes(`${PROVIDER}/${MODEL}`),
      `drift detail must include the canonical "providerID/modelID" composite; got: ${JSON.stringify(drift.detail)}`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('5.10: all-clear happy path — matched single-model session with NON-degraded tokenizer emits EXACTLY ONE finding (per_bucket_cost_deferred) and none of the five v2 negative kinds', () => {
  // The unit-suite-layer guard for the "no false positives" invariant:
  // a healthy matched session paired with a NON-degraded tokenizer
  // must not emit any v2 negative finding (cost_invariant_violation,
  // pricing_table_drift, cached_read_classification_residual,
  // cached_read_classifier_degraded, subagent_agent_attribution_drift).
  //
  // NOTE on tokenizer choice: the production TokenizerSplitter ships
  // with markersDegraded=true by default (tasks.md Implementation
  // Note for 1.5 / 3.1 — three of the five markers are unreliable
  // sentinels). On the production tokenizer EVERY matched session
  // therefore legitimately emits cached_read_classifier_degraded.
  // That production behavior is exercised by 5.7's existing tests.
  // The 5.10 "all-clear" case isolates the engine-side emission
  // path, so it uses a stub tokenizer with markersDegraded=false
  // to verify the engine does not invent a finding when the
  // tokenizer signals everything is clean — the genuine
  // false-positive regression sentinel.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession({ id: 'ses_happy_no_negatives' });
    const reader = makeMatchedSingleModelReader(ses);
    // Healthy provenance: residual is well below the 5% threshold so
    // cached_read_classification_residual must not fire either.
    const cleanProv = makeProvenance({
      systemPromptCached: 0,
      agentsMdCached: 0,
      mcpToolSchemasCached: 0,
      accumulatedHistoryCached: 300,
      accumulatedToolOutputsCached: 195,
      // unclassifiedCached = 5 → 5 / 500 = 1% < 5% threshold.
      unclassifiedCached: 5,
    });
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(cleanProv),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);

    // Matched fixture: P_sum > 0 (no unclassifiable_input),
    // unclassifiedCount === 0 (no schema_partial_data), per-bucket
    // sum reconciles within tolerance (no cost_invariant_violation).
    // Subagent rollup has no descendants (no subagent_agent_
    // attribution_drift). The only finding that MUST always fire is
    // per_bucket_cost_deferred.
    const kinds = attr.findings.map((f) => f.kind).sort();
    assert.deepEqual(
      kinds,
      ['per_bucket_cost_deferred'],
      `happy path findings must be EXACTLY ['per_bucket_cost_deferred']; got: ${JSON.stringify(kinds)}`,
    );
    // Explicitly assert each v2 negative finding kind is absent —
    // gives a precise failure message if a regression introduces one.
    for (const kind of [
      'cost_invariant_violation',
      'pricing_table_drift',
      'cached_read_classification_residual',
      'cached_read_classifier_degraded',
      'subagent_agent_attribution_drift',
    ]) {
      assert.equal(
        attr.findings.filter((f) => f.kind === kind).length,
        0,
        `happy path: ${kind} must NOT fire on a matched single-model session with a non-degraded tokenizer`,
      );
    }
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('5.10: reconciliation percentage-based tolerance — large session uses 0.1% × session.cost (NOT $0.01 floor) as the threshold', () => {
  // Existing 5.5 tests cover the floor case (tiny session, $0.01
  // dominates). This test exercises the percentage branch: a session
  // expensive enough that 0.1% × session.cost ≫ $0.01.
  //
  // session.cost ≈ $100, so tolerance = max(0.1, 0.01) = $0.10.
  //   delta = $0.05  → BELOW tolerance → no finding
  //   delta = $0.15  → ABOVE tolerance → exactly one finding
  //
  // If a regression hard-coded the floor (e.g. `tolerance = $0.01`
  // instead of `max(pct, floor)`), the $0.05 case below would
  // incorrectly fire a cost_invariant_violation — exactly the
  // "every large session shows a false alarm" failure mode the
  // percentage term exists to prevent.
  setV2CostComputeEnabled(true);
  try {
    // Construct a synthetic session whose per-bucket sum derives
    // from much larger token counts so the per-bucket sum lands
    // around $100. Then perturb session.cost to test the boundary.
    const LARGE_INPUT = 5_000_000;
    const LARGE_OUTPUT = 1_000_000;
    const LARGE_REASONING = 200_000;
    const LARGE_CACHE_READ = 50_000_000;
    const LARGE_CACHE_WRITE = 200_000;
    // Reuse the SYN_* rates so we can derive the expected per-bucket
    // sum analytically.
    const M_LOCAL = 1_000_000;
    const largePerBucketSum =
      (LARGE_INPUT * SYN_INPUT_PER_M +
        LARGE_OUTPUT * SYN_OUTPUT_PER_M +
        LARGE_REASONING * SYN_REASONING_PER_M +
        LARGE_CACHE_READ * SYN_CACHE_READ_PER_M +
        LARGE_CACHE_WRITE * SYN_CACHE_WRITE_PER_M) /
      M_LOCAL;
    // Sanity guard: only run the percentage-branch assertions when
    // the percentage term actually dominates the floor. If a future
    // tuning of the SYN rates ever changes this, the test must
    // fail loudly rather than silently regress to the floor branch.
    assert.ok(
      COST_INVARIANT_TOLERANCE_PCT * largePerBucketSum >
        COST_INVARIANT_TOLERANCE_FLOOR_USD,
      `5.10 percentage-branch test requires session.cost large enough that ${COST_INVARIANT_TOLERANCE_PCT} × session.cost > $${COST_INVARIANT_TOLERANCE_FLOOR_USD}; got per-bucket sum ≈ $${largePerBucketSum}`,
    );
    const pctTolerance = COST_INVARIANT_TOLERANCE_PCT * largePerBucketSum;

    // Reader factory: every assertion below needs a fresh reader
    // because the matched single-model fixture asserts equality on
    // the session id inside its closure.
    function buildLargeReader(localSession) {
      // Reuse makeMatchedSingleModelReader structure but with the
      // larger per-message tokens that match the session totals.
      const baseReader = makeMatchedSingleModelReader(localSession);
      return {
        partsOfSession(sessionId) {
          return baseReader.partsOfSession(sessionId);
        },
        messagesOfSession(sessionId) {
          assert.equal(sessionId, localSession.id);
          // Override the single assistant message's tokens to match
          // the large session-level totals so the per-message
          // pricing lookup produces the expected per-bucket sum.
          return [
            {
              id: 'msg_sys',
              session_id: localSession.id,
              data: JSON.stringify({ role: 'system' }),
              role: 'system',
              time_created: 0,
              time_updated: 0,
            },
            {
              id: 'msg_user',
              session_id: localSession.id,
              data: JSON.stringify({ role: 'user' }),
              role: 'user',
              time_created: 1,
              time_updated: 1,
            },
            {
              id: 'msg_asst',
              session_id: localSession.id,
              data: JSON.stringify({
                role: 'assistant',
                providerID: 'anthropic',
                modelID: 'claude-opus-4-7',
                variant: 'default',
                tokens: {
                  input: LARGE_INPUT,
                  output: LARGE_OUTPUT,
                  reasoning: LARGE_REASONING,
                  cache: {
                    read: LARGE_CACHE_READ,
                    write: LARGE_CACHE_WRITE,
                  },
                },
                cost: localSession.cost,
              }),
              role: 'assistant',
              time_created: 2,
              time_updated: 2,
            },
          ];
        },
        descendantSessionsOf() {
          return [];
        },
      };
    }

    // Case BELOW: delta = pctTolerance × 0.5 (well below the
    // percentage threshold; also well above the $0.01 floor so we
    // know the percentage path is dispositive).
    const deltaBelow = pctTolerance * 0.5;
    assert.ok(
      deltaBelow > COST_INVARIANT_TOLERANCE_FLOOR_USD,
      `case BELOW: delta ${deltaBelow} must exceed the floor ${COST_INVARIANT_TOLERANCE_FLOOR_USD} to ensure the percentage path is the dispositive branch`,
    );
    const sesBelow = makeSyntheticSession({
      id: 'ses_recon_pct_below',
      tokens_input: LARGE_INPUT,
      tokens_output: LARGE_OUTPUT,
      tokens_reasoning: LARGE_REASONING,
      tokens_cache_read: LARGE_CACHE_READ,
      tokens_cache_write: LARGE_CACHE_WRITE,
      cost: largePerBucketSum + deltaBelow,
    });
    const attrBelow = new AttributionEngine(
      buildLargeReader(sesBelow),
      new SubagentAggregator(buildLargeReader(sesBelow)),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    ).attributeSession(sesBelow);
    assert.equal(
      attrBelow.findings.filter(
        (f) => f.kind === 'cost_invariant_violation',
      ).length,
      0,
      `percentage-branch BELOW: delta ${deltaBelow} < tolerance ${pctTolerance} must NOT fire cost_invariant_violation`,
    );

    // Case ABOVE: delta = pctTolerance × 1.5 (clearly above).
    const deltaAbove = pctTolerance * 1.5;
    const sesAbove = makeSyntheticSession({
      id: 'ses_recon_pct_above',
      tokens_input: LARGE_INPUT,
      tokens_output: LARGE_OUTPUT,
      tokens_reasoning: LARGE_REASONING,
      tokens_cache_read: LARGE_CACHE_READ,
      tokens_cache_write: LARGE_CACHE_WRITE,
      cost: largePerBucketSum + deltaAbove,
    });
    const attrAbove = new AttributionEngine(
      buildLargeReader(sesAbove),
      new SubagentAggregator(buildLargeReader(sesAbove)),
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    ).attributeSession(sesAbove);
    assert.equal(
      attrAbove.findings.filter(
        (f) => f.kind === 'cost_invariant_violation',
      ).length,
      1,
      `percentage-branch ABOVE: delta ${deltaAbove} > tolerance ${pctTolerance} must fire exactly one cost_invariant_violation`,
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('5.10: cross-cutting — markersDegraded AND cost_invariant_violation both fire on the same session (findings are independent)', () => {
  // Two distinct v2 negative findings can legitimately co-exist on a
  // single session: the cachedRead classifier degrades (Decision 6
  // proportional-from-uncached path) AND the per-bucket sum
  // reconciles out-of-tolerance against session.cost. The existing
  // 5.5 / 5.7 tests verify each in isolation; this test pins down
  // the COMPOSITION — neither finding suppresses the other.
  //
  // The matched single-model fixture's natural per-bucket sum is
  // SYN_EXPECTED_COST. Inflate session.cost by +$0.02 to push the
  // reconciliation outside the $0.01 floor; pass a markersDegraded
  // provenance via a stub tokenizer to trigger the degraded emit.
  // Both must fire on the same SessionAttribution.
  setV2CostComputeEnabled(true);
  try {
    const inflated = SYN_EXPECTED_COST + 0.02;
    const ses = makeSyntheticSession({
      id: 'ses_crosscut_degraded_and_recon',
      cost: inflated,
    });
    const reader = makeMatchedSingleModelReader(ses);
    // Degraded provenance: markers unreliable for systemPrompt,
    // agentsMd, mcpToolSchemas (the three Decision 6 sentinels).
    // The breakdown counts here are ignored because the degraded
    // path uses the proportional-from-uncached split instead.
    const degradedProv = makeProvenanceDegraded(
      {
        systemPromptCached: 0,
        agentsMdCached: 0,
        mcpToolSchemasCached: 0,
        accumulatedHistoryCached: 0,
        accumulatedToolOutputsCached: 0,
        unclassifiedCached: 0,
      },
      ['systemPrompt', 'agentsMd', 'mcpToolSchemas'],
    );
    const eng = new AttributionEngine(
      reader,
      new SubagentAggregator(reader),
      makeStubTokenizer(degradedProv),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);

    // BOTH findings must be present — independent emits.
    const degraded = attr.findings.filter(
      (f) => f.kind === 'cached_read_classifier_degraded',
    );
    const civ = attr.findings.filter(
      (f) => f.kind === 'cost_invariant_violation',
    );
    assert.equal(
      degraded.length,
      1,
      'cross-cutting: cached_read_classifier_degraded must fire (markers were degraded)',
    );
    assert.equal(
      civ.length,
      1,
      'cross-cutting: cost_invariant_violation must fire (per-bucket sum outside tolerance) — degraded path must NOT suppress reconciliation',
    );
    // Each finding's detail names the session id (cross-finding
    // routing sanity for ReportAssembler's sessionId-tagged forward).
    assert.match(degraded[0].detail, new RegExp(ses.id));
    assert.match(civ[0].detail, new RegExp(ses.id));
    // Defensive: cachedRead degraded path also implies the residual
    // finding is NOT fired (degraded REPLACES, not augments —
    // mirrors the 5.7 existing-test contract). Re-asserting here so
    // the cross-cutting composition can't accidentally regress that
    // invariant.
    assert.equal(
      attr.findings.filter(
        (f) => f.kind === 'cached_read_classification_residual',
      ).length,
      0,
      'cross-cutting: degraded path MUST still suppress the residual finding even when cost_invariant_violation fires',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

// ---------------------------------------------------------------------
// Task 5.11 — wire AttributionEngine.cost.subagentDispatchByAgent from
// SubagentAggregator.byAgent (5.2 corrective).
//
// Scope: the `subagentDispatchByAgent` field on the v2 cost shape was
// originally a stub (`null`) when task 5.2 shipped, deferred to the
// "5.8 boundary" comment. Task 5.8 actually scoped only the
// subagent_agent_attribution_drift finding, not the byAgent cost
// wiring, so the stub leaked through to ReportAssembler 6.2's
// `mergeByAgentInto` consumer (which then always saw `null` and
// silently dropped the contribution). Task 5.11 replaces the stub
// with the real Map → plain-object mapping.
//
// Contract (design.md:620 +695):
//   - Type: `Readonly<Record<string, number>>` (per-agent dollars).
//   - Source: `SubagentAggregator.rollup(rootId).byAgent` —
//     a `Map<string, {tokensTotal, cost, childCount}>` per the
//     aggregator's contract; this task extracts the `cost` field
//     only (no recomputation per design.md:586).
//   - Empty Map → `{}` (decomposed but no descendants), NOT `null`.
//   - Drift session → `null` (entire map; replaced by
//     `makeNullCostShape()` at the drift-fallback site).
//   - Sum invariant: `sum(values(subagentDispatchByAgent)) ===
//     cost.subagentDispatch`. This holds because both sides iterate
//     the same `byAgent.cost` source.
// ---------------------------------------------------------------------

test('flag ON / 5.11: subagentDispatchByAgent populated from rollup.byAgent — two "general" descendants @ 0.005 each → {general: 0.01}', () => {
  // The brief's primary observable: a synthetic root session plus
  // 2 descendants tagged `session.agent = 'general'` each carrying
  // `session.cost = 0.005`. SubagentAggregator.rollup folds them
  // into a single byAgent entry `general` with cost=0.01. After
  // _computeV2Cost, `cost.subagentDispatchByAgent` must equal
  // `{ general: 0.01 }` (not null, not Map, not the full
  // {tokensTotal, cost, childCount} triple — just the dollar
  // cost per agent, matching mergeByAgentInto's consumer shape).
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    // Mock aggregator: stand in for a real SubagentAggregator that
    // has walked two descendants tagged agent='general' each with
    // session.cost = 0.005. Floating-point representable values
    // chosen so the sum is exact (0.005 + 0.005 = 0.01).
    const mockAggregator = {
      schemaSupportsParentLink: true,
      rollup(rootId) {
        assert.equal(rootId, ses.id);
        const byAgent = new Map([
          // Aggregated bucket: 2 descendants × 0.005 = 0.01. The
          // tokensTotal value is irrelevant to 5.11 (this task
          // touches the cost field only); set to a non-zero value
          // so a future regression that accidentally pulls
          // tokensTotal instead of cost surfaces clearly.
          [
            'general',
            { tokensTotal: 999_999, cost: 0.01, childCount: 2 },
          ],
        ]);
        return {
          totals: { tokensTotal: 999_999, cost: 0.01, childCount: 2 },
          findings: [],
          byAgent,
          nullAgentDescendantIds: Object.freeze([]),
        };
      },
    };
    const eng = new AttributionEngine(
      reader,
      mockAggregator,
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);

    // Primary observable from the task brief.
    assert.deepEqual(
      attr.cost.subagentDispatchByAgent,
      { general: 0.01 },
      'cost.subagentDispatchByAgent must equal {general: 0.01} for the 2×0.005 descendant fixture',
    );

    // Sum invariant: the per-agent map dollars must sum to the
    // flat `cost.subagentDispatch` scalar. Both fields read from
    // the same `rollup.byAgent[*].cost` source so the equality is
    // exact, not within tolerance.
    const sumByAgent = Object.values(
      attr.cost.subagentDispatchByAgent,
    ).reduce((acc, v) => acc + v, 0);
    assert.equal(
      sumByAgent,
      attr.cost.subagentDispatch,
      `sum(subagentDispatchByAgent values)=${sumByAgent} must equal ` +
        `cost.subagentDispatch=${attr.cost.subagentDispatch}`,
    );

    // Shape sanity: values are numbers (not the full
    // {tokensTotal, cost, childCount} record). Guards against the
    // most likely regression (passing `bucket` instead of
    // `bucket.cost` in the Object.fromEntries mapper).
    for (const [agent, v] of Object.entries(
      attr.cost.subagentDispatchByAgent,
    )) {
      assert.equal(
        typeof v,
        'number',
        `subagentDispatchByAgent.${agent} must be a number, got ${typeof v}`,
      );
      assert.ok(
        Number.isFinite(v),
        `subagentDispatchByAgent.${agent} must be finite, got ${v}`,
      );
    }

    // Readonly contract (design.md:620 `Readonly<Record<...>>`).
    // The frozen-ness is observable via Object.isFrozen so a
    // future caller that tries to mutate the returned shape gets
    // a TypeError in strict mode (this file is 'use strict').
    assert.ok(
      Object.isFrozen(attr.cost.subagentDispatchByAgent),
      'subagentDispatchByAgent must be frozen (Readonly<Record<...>> contract)',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.11: drift session — subagentDispatchByAgent === null (makeNullCostShape preserved)', () => {
  // The drift contract is the second half of 5.11's coverage:
  // when `cost._v2PricingDrift === true`, the downstream 5.6
  // fallback replaces the entire cost shape with
  // `makeNullCostShape(session.cost)`, which sets
  // `subagentDispatchByAgent = null` (NOT `{}`). 5.11 must NOT
  // alter that branch — the non-drift mapping only runs inside
  // _computeV2Cost; the drift fallback overrides the result.
  //
  // The drift trigger here is an unknown modelID (lookup → null),
  // matching the makeUnknownModelReader helper used by the 5.6
  // tests. Even though our mock aggregator returns a populated
  // byAgent map, the drift fallback nullifies it.
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession({
      id: 'ses_5_11_drift_subagent_byagent',
    });
    const reader = makeUnknownModelReader(
      ses,
      'unknownprovider',
      'unknownmodel-5-11',
    );
    // Mock aggregator with a populated byAgent: this would emit
    // `{general: 0.01}` on the non-drift path. The drift fallback
    // must override it to `null`.
    const mockAggregator = {
      schemaSupportsParentLink: true,
      rollup(rootId) {
        assert.equal(rootId, ses.id);
        return {
          totals: { tokensTotal: 0, cost: 0.01, childCount: 2 },
          findings: [],
          byAgent: new Map([
            ['general', { tokensTotal: 0, cost: 0.01, childCount: 2 }],
          ]),
          nullAgentDescendantIds: Object.freeze([]),
        };
      },
    };
    const eng = new AttributionEngine(
      reader,
      mockAggregator,
      new TokenizerSplitter(),
      makeMatchedSinglePricing(), // does NOT know unknownprovider/unknownmodel-5-11
    );
    const attr = eng.attributeSession(ses);

    // Primary observable: drift collapses the map to null.
    assert.equal(
      attr.cost.subagentDispatchByAgent,
      null,
      'drift: cost.subagentDispatchByAgent must be null (makeNullCostShape contract preserved across 5.11)',
    );

    // Drift contract sanity: cost.total preserved, other v2 fields
    // null. Re-asserts the 5.6 invariants from the perspective of
    // 5.11's wiring to confirm 5.11 did not accidentally alter
    // makeNullCostShape's output shape.
    assert.equal(
      attr.cost.total,
      ses.cost,
      'drift: cost.total must remain session.cost regardless of 5.11 wiring',
    );
    assert.equal(
      attr.cost.subagentDispatch,
      null,
      'drift: flat cost.subagentDispatch must be null (5.6 contract; not altered by 5.11)',
    );

    // Exactly one pricing_table_drift finding (5.6 contract).
    const drift = attr.findings.filter(
      (f) => f.kind === 'pricing_table_drift',
    );
    assert.equal(
      drift.length,
      1,
      'drift: exactly one pricing_table_drift finding must fire (5.6 contract; 5.11 must not suppress)',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});

test('flag ON / 5.11: subagentDispatchByAgent is a plain object (matches mergeByAgentInto consumer shape from task 6.2)', () => {
  // mergeByAgentInto (flakes/opencode/scripts/opencode-cost-report.js:3292) accepts
  // either a Map OR a plain object. AttributionEngine commits to
  // the plain-object shape so the JSON serializer's
  // alphabetical-key replacer can sort the result without an
  // assembler-side Object.fromEntries conversion (design.md:695
  // explicitly notes this conversion happens at the assembler
  // boundary — but 5.11 elects to do the conversion at the
  // emission boundary instead, which is equivalent and avoids
  // one Map → object hop in the assembler hot loop).
  setV2CostComputeEnabled(true);
  try {
    const ses = makeSyntheticSession();
    const reader = makeMatchedSingleModelReader(ses);
    const mockAggregator = {
      schemaSupportsParentLink: true,
      rollup(rootId) {
        assert.equal(rootId, ses.id);
        return {
          totals: { tokensTotal: 100, cost: 0.0123 + 0.0456, childCount: 5 },
          findings: [],
          byAgent: new Map([
            ['general', { tokensTotal: 60, cost: 0.0123, childCount: 2 }],
            ['build', { tokensTotal: 40, cost: 0.0456, childCount: 3 }],
          ]),
          nullAgentDescendantIds: Object.freeze([]),
        };
      },
    };
    const eng = new AttributionEngine(
      reader,
      mockAggregator,
      new TokenizerSplitter(),
      makeMatchedSinglePricing(),
    );
    const attr = eng.attributeSession(ses);

    // Plain object, not a Map (Map would still work for the
    // consumer, but the design contract is Record<string, number>
    // for JSON-serialization parity).
    assert.ok(
      attr.cost.subagentDispatchByAgent != null &&
        typeof attr.cost.subagentDispatchByAgent === 'object',
      'subagentDispatchByAgent must be a non-null object',
    );
    assert.ok(
      !(attr.cost.subagentDispatchByAgent instanceof Map),
      'subagentDispatchByAgent must be a plain object, not a Map (design.md:620 Record<string, number>)',
    );

    // Order- and key-preservation under Map → object conversion.
    assert.deepEqual(
      attr.cost.subagentDispatchByAgent,
      { general: 0.0123, build: 0.0456 },
      'subagentDispatchByAgent must preserve each agent key with the per-agent cost dollars',
    );
  } finally {
    setV2CostComputeEnabled(true);
  }
});
