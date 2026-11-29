#!/usr/bin/env node
/*
 * opencode-cost-report.js — diagnostic CLI entry point for the
 * opencode session cost-attribution report.
 *
 * Spec: .kiro/specs/opencode-cost-diagnosis.
 *
 * Task 1.3 landed the stub. Task 2.1 added the SQLite Reader's
 * open/close lifecycle + schema-drift detection. Task 2.2 (this
 * revision) layers the four iteration methods —
 * rootSessionsMatching, descendantSessionsOf, partsOfSession,
 * messagesOfSession — onto the same class. All four return lazy
 * iterables (better-sqlite3 StatementIterator) so large sessions do
 * not buffer entirely in memory. SQL is parameterized end-to-end;
 * no string concatenation of user input. Subsequent 3.x–5.x tasks
 * layer the attribution, tokenizer, reporter, and argument-parser
 * surfaces onto the same file (or split once it grows beyond
 * one-screen-of-purpose, per design.md File Structure Plan lines
 * 200-211).
 *
 * The stub --help / no-args / unknown-args behavior from 1.3 is
 * preserved verbatim and ONLY runs when this file is executed as a
 * script (require.main === module). When required as a module by the
 * test suite under flakes/opencode/tests/opencode-cost-diagnosis/, only the named
 * exports below are surfaced — there are no top-level side effects.
 *
 * Invoked from `flakes/opencode/scripts/opencode-cost-report.nix`, which is a
 * `writeShellApplication` that sets NODE_PATH to the vendored deps
 * tree produced by `pkgs.opencode-cost-diagnosis-deps`
 * (flakes/opencode/overlays/diagnostics.nix) and execs `node` against this file.
 *
 * Design references:
 *   - design.md SQLite Reader component (lines 408-540)
 *   - design.md schema-drift Implementation Notes (lines 525-539)
 *   - requirements.md Requirement 5 (schema-drift detection) and
 *     Requirement 6 (read-only safety; AC4 names the expected DB
 *     path on missing-DB exit)
 */
'use strict';

const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const Database = require('better-sqlite3');

/* ------------------------------------------------------------------ *
 * Pinned schema baseline
 * ------------------------------------------------------------------ */

// Semver range this build of the diagnostic supports. design.md does
// not pin a specific string; the range below brackets opencode releases
// around the 2026-05-16 verification baseline (when the v1 migration
// set was confirmed live on the Shopify host) and is intentionally
// generous so unrelated opencode point releases don't trigger spurious
// drift warnings — schema drift is detected by the migration-set check
// below, not by parsing opencode's version string. Tightened/bumped in
// future tasks if a new migration lands.
//
// MUST stay in sync with EXPECTED_VERSION_RANGE in
// flakes/opencode/scripts/opencode-cost-diagnosis-smoke-test.nix. The smoke test
// greps for this literal string in `--supported-opencode-version`
// output, so a one-sided update will fire its version_mismatch label.
const SUPPORTED_VERSION_RANGE = '>=0.18.0 <0.30.0';

// Pinned set of `data_migration.name` rows the reader expects to see.
// design.md:539 records this as the v1 baseline, verified live on
// 2026-05-16. Object.freeze prevents accidental mutation from any
// downstream caller that imports the constant.
//
// MUST stay in sync with SUPPORTED_MIGRATIONS (bash array) in
// flakes/opencode/scripts/opencode-cost-diagnosis-smoke-test.nix. The smoke test
// runs `SELECT name FROM data_migration ORDER BY name` directly via
// the sqlite3 CLI and compares against that array, so a one-sided
// update — adding a migration name here but not in the bash array,
// or vice versa — will surface as schema_drift on the next
// `darwin-rebuild switch`.
const SUPPORTED_MIGRATION_SET = Object.freeze(['session_usage_from_messages']);

/* ------------------------------------------------------------------ *
 * SchemaDriftError
 * ------------------------------------------------------------------ */

class SchemaDriftError extends Error {
  constructor(detectedMigrationSet, supportedMigrationSet, supportedVersionRange) {
    const detected = [...detectedMigrationSet].sort();
    const supported = [...supportedMigrationSet].sort();
    const added = detected.filter((n) => !supported.includes(n));
    const removed = supported.filter((n) => !detected.includes(n));

    const drift = [];
    if (added.length > 0) drift.push(`unexpected: [${added.join(', ')}]`);
    if (removed.length > 0) drift.push(`missing: [${removed.join(', ')}]`);

    const message =
      `opencode schema drift detected: data_migration table does not match the pinned baseline.\n` +
      `  detected:  [${detected.join(', ')}]\n` +
      `  supported: [${supported.join(', ')}]\n` +
      `  drift:     ${drift.join('; ') || '(set difference)'}\n` +
      `  supported opencode version range: ${supportedVersionRange}\n` +
      `\n` +
      `Recommended next action: re-verify the opencode-cost-diagnosis spec's\n` +
      `pinned migration set against the current opencode release, then either\n` +
      `(a) update SUPPORTED_MIGRATION_SET in flakes/opencode/scripts/opencode-cost-report.js\n` +
      `and re-run the smoke test, or (b) pin opencode back to a release within\n` +
      `the supported version range (${supportedVersionRange}).`;

    super(message);
    this.name = 'SchemaDriftError';
    this.detectedMigrationSet = detected;
    this.supportedMigrationSet = supported;
    this.supportedVersionRange = supportedVersionRange;
  }
}

/* ------------------------------------------------------------------ *
 * SqliteReader
 *
 * Read-only access to the opencode session DB, with a schema-drift
 * gate on open() and lazy iteration over the four row sets the rest
 * of the pipeline needs (root sessions matching a filter, the
 * recursive descendant tree of a root, parts of a single session,
 * and messages of a single session with role pre-parsed).
 * ------------------------------------------------------------------ */

class SqliteReader {
  constructor() {
    this._db = null;
  }

  get supportedVersionRange() {
    return SUPPORTED_VERSION_RANGE;
  }

  /**
   * Open the opencode session DB read-only and verify schema is at
   * the pinned baseline. On drift, throws SchemaDriftError carrying
   * both sets + the version range. On missing-DB, throws an Error
   * whose message names the expected path verbatim (R6.AC4).
   *
   * @param {string} dbPath absolute path to opencode-stable.db
   */
  open(dbPath) {
    if (this._db !== null) {
      throw new Error(
        `SqliteReader.open: already open against a database; call close() first`,
      );
    }

    let db;
    try {
      db = new Database(dbPath, { readonly: true, fileMustExist: true });
    } catch (e) {
      // better-sqlite3 throws SqliteError with code 'SQLITE_CANTOPEN'
      // when fileMustExist:true and the path is missing, or a plain
      // Error from Node's underlying open() on ENOENT/EACCES paths
      // that don't make it as far as SQLite. Either way, surface the
      // expected path so an operator can act on it without spelunking
      // a stack trace (R6.AC4).
      const cause = e && e.message ? e.message : String(e);
      const wrapped = new Error(
        `opencode session database not found or not readable at ${dbPath}: ${cause}`,
      );
      wrapped.cause = e;
      wrapped.dbPath = dbPath;
      throw wrapped;
    }

    // Schema-drift check runs once per open(); if it throws, we
    // release the underlying handle before propagating so the caller
    // doesn't have to close a reader whose open() failed.
    try {
      const detected = this._readMigrationSet(db);
      if (!setsEqual(detected, SUPPORTED_MIGRATION_SET)) {
        throw new SchemaDriftError(
          detected,
          SUPPORTED_MIGRATION_SET,
          SUPPORTED_VERSION_RANGE,
        );
      }
    } catch (e) {
      try {
        db.close();
      } catch {
        // Best-effort cleanup; the original error is what the caller
        // wanted to know about.
      }
      throw e;
    }

    this._db = db;
  }

  /**
   * Reads the data_migration table and returns the sorted set of
   * applied migration names. Public so the smoke test in 6.3 can
   * inspect the live schema without going through open() (and so the
   * argument parser in 5.3 can implement --supported-opencode-version
   * by reading SUPPORTED_MIGRATION_SET directly).
   *
   * Requires an open reader.
   */
  detectMigrationSet() {
    if (this._db === null) {
      throw new Error(
        `SqliteReader.detectMigrationSet: reader is not open; call open() first`,
      );
    }
    return this._readMigrationSet(this._db);
  }

  // Internal: shared between open()'s drift check and the public
  // detectMigrationSet(). Sorted so callers (and the drift check)
  // can rely on deterministic ordering.
  _readMigrationSet(db) {
    const rows = db
      .prepare('SELECT name FROM data_migration ORDER BY name')
      .all();
    return rows.map((r) => r.name).sort();
  }

  /**
   * Iterate root sessions (parent_id IS NULL) matching the given
   * filter. Filter fields are AND-combined; absent / null fields are
   * not applied. SQL is parameterized — no user input is ever
   * concatenated into the query string.
   *
   * For task 2.2 cwdPattern is treated as an exact match. The
   * Session Selector (task 5.2) is the layer that translates a glob
   * into a SQL LIKE pattern and re-invokes this method; the design
   * intentionally keeps glob semantics out of the reader.
   *
   * Returns better-sqlite3's StatementIterator, which fetches one
   * row per `next()` call and so does not materialize the full
   * result set in memory.
   *
   * @param {{
   *   timeRangeStart?: number,
   *   timeRangeEnd?: number,
   *   sessionId?: string,
   *   cwdPattern?: string,
   * }} filter
   * @returns {Iterable<object>} session rows in (time_created, id) ASC
   */
  rootSessionsMatching(filter) {
    this._ensureOpen('rootSessionsMatching');
    const f = filter || {};
    const clauses = ['parent_id IS NULL'];
    const params = [];
    if (f.timeRangeStart != null) {
      clauses.push('time_created >= ?');
      params.push(f.timeRangeStart);
    }
    if (f.timeRangeEnd != null) {
      clauses.push('time_created < ?');
      params.push(f.timeRangeEnd);
    }
    if (f.sessionId != null) {
      clauses.push('id = ?');
      params.push(f.sessionId);
    }
    if (f.cwdPattern != null) {
      clauses.push('directory = ?');
      params.push(f.cwdPattern);
    }
    const sql =
      `SELECT * FROM session WHERE ${clauses.join(' AND ')} ` +
      `ORDER BY time_created ASC, id ASC`;
    return this._db.prepare(sql).iterate(...params);
  }

  /**
   * Iterate the recursive descendants of `rootSessionId` (direct
   * children + grandchildren + …, walking via parent_id). Used by
   * the Subagent Aggregator (task 3.1) to roll subagent token
   * totals up to the originating root.
   *
   * @param {string} rootSessionId
   * @returns {Iterable<object>} session rows
   */
  descendantSessionsOf(rootSessionId) {
    this._ensureOpen('descendantSessionsOf');
    const sql = `
      WITH RECURSIVE descendants AS (
        SELECT * FROM session WHERE parent_id = ?
        UNION ALL
        SELECT s.* FROM session s
        JOIN descendants d ON s.parent_id = d.id
      )
      SELECT * FROM descendants
    `;
    return this._db.prepare(sql).iterate(rootSessionId);
  }

  /**
   * Iterate parts of a single session in (time_created, id) ASC
   * order. The Tokenizer Splitter (task 4.x) needs deterministic
   * ordering both for prompt-composition reasoning and for stable
   * test snapshots.
   *
   * Schema reality (live opencode, confirmed via
   * `sqlite3 ~/.local/share/opencode/opencode-stable.db
   * ".schema part"`): the `part` table has NO top-level `type`
   * column. The part kind lives INSIDE the `data` JSON blob as
   * `{ "type": "text", ... }` etc. The design document
   * (PartRow interface, design.md:482-491) and the v1 fixture
   * earlier assumed `type` was a column; both were wrong against
   * the production schema, and the consequence — every live part
   * classified as "unknown type" — surfaced via the diagnostic's
   * own fail-loud findings rather than corrupting attribution
   * silently.
   *
   * We preserve the consumer-facing PartRow contract (downstream
   * code reads `part.type` and `part.data` directly) by parsing
   * `data` once per row inside the iterator and synthesising the
   * `type` field on the returned object. Malformed JSON or a
   * missing `type` field both resolve to `null`, mirroring
   * messagesOfSession's role-synthesis behaviour, so the
   * TokenizerSplitter's existing classification logic (which
   * routes unrecognised types to `unclassifiedCount`) handles
   * the edge cases without needing to be aware of the schema
   * change.
   *
   * @param {string} sessionId
   * @returns {Iterable<object>} part rows with `type` added
   */
  partsOfSession(sessionId) {
    this._ensureOpen('partsOfSession');
    const inner = this._db
      .prepare(
        'SELECT id, message_id, session_id, time_created, time_updated, data ' +
          'FROM part WHERE session_id = ? ' +
          'ORDER BY time_created ASC, id ASC',
      )
      .iterate(sessionId);
    return {
      [Symbol.iterator]() {
        return {
          next() {
            const step = inner.next();
            if (step.done) return { value: undefined, done: true };
            const row = step.value;
            let type = null;
            try {
              const parsed = JSON.parse(row.data);
              if (parsed && typeof parsed.type === 'string') {
                type = parsed.type;
              }
            } catch {
              // Malformed JSON → type stays null. The full data
              // blob is preserved on the row so the Tokenizer
              // can still attempt its own JSON.parse and surface
              // a schema_partial_data finding for the operator.
            }
            return { value: { ...row, type }, done: false };
          },
          // Forward early-termination (for…of break, throw, etc.) to
          // the inner better-sqlite3 StatementIterator so it releases
          // the underlying sqlite3_stmt. Without this, a partial
          // iteration would leave the connection "busy executing a
          // query" and any subsequent close() / re-query would throw.
          return(value) {
            if (typeof inner.return === 'function') inner.return();
            return { value, done: true };
          },
        };
      },
    };
  }

  /**
   * Iterate messages of a single session in time_created ASC order,
   * with `role` pre-parsed out of `message.data` JSON. Defaults to
   * null when the JSON is missing a `role` field or fails to parse,
   * so downstream callers can rely on the field being present even
   * for malformed rows without re-parsing the blob themselves.
   *
   * The wrapper iterator parses one row at a time inside `next()`,
   * preserving the laziness of the underlying StatementIterator —
   * roleless rows do not force a full table read.
   *
   * @param {string} sessionId
   * @returns {Iterable<object>} message rows with `role` added
   */
  messagesOfSession(sessionId) {
    this._ensureOpen('messagesOfSession');
    const inner = this._db
      .prepare(
        'SELECT * FROM message WHERE session_id = ? ' +
          'ORDER BY time_created ASC',
      )
      .iterate(sessionId);
    return {
      [Symbol.iterator]() {
        return {
          next() {
            const step = inner.next();
            if (step.done) return { value: undefined, done: true };
            const row = step.value;
            let role = null;
            try {
              const parsed = JSON.parse(row.data);
              if (parsed && typeof parsed.role === 'string') {
                role = parsed.role;
              }
            } catch {
              // Malformed JSON → role stays null. The full data blob
              // is preserved on the row so callers can introspect.
            }
            return { value: { ...row, role }, done: false };
          },
          // Forward early-termination (for…of break, throw, etc.) to
          // the inner better-sqlite3 StatementIterator so it releases
          // the underlying sqlite3_stmt. Without this, a partial
          // iteration would leave the connection "busy executing a
          // query" and any subsequent close() / re-query would throw.
          return(value) {
            if (typeof inner.return === 'function') inner.return();
            return { value, done: true };
          },
        };
      },
    };
  }

  // Internal guard for iteration methods; keeps each method's
  // "reader is not open" error self-identifying so an operator can
  // see which API was misused without a stack-trace dive.
  _ensureOpen(method) {
    if (this._db === null) {
      throw new Error(
        `SqliteReader.${method}: reader is not open; call open() first`,
      );
    }
  }

  /**
   * Releases the underlying file handle. Safe to call multiple times
   * and safe to call before open() — the latter matters because
   * open()'s drift-failure path may want to call close() defensively
   * during test teardown.
   */
  close() {
    if (this._db === null) return;
    try {
      this._db.close();
    } finally {
      this._db = null;
    }
  }
}

/* ------------------------------------------------------------------ *
 * PricingTable
 *
 * Domain-layer service that loads the bundled
 * `opencode-cost-report-pricing.json` once at construction, exposes
 * `(providerID, modelID) -> Rates` lookups, and surfaces operator-
 * visible pin metadata. See design.md § PricingTable (lines 389-453)
 * and requirements 3.1, 3.2, 3.3, 3.4.
 *
 * Variant-blind (Decision 2 in design.md Open Decisions): consumes
 * only the base `cost.*` rates; the `variant` dimension is ignored.
 *
 * Rate-substitution rule: every Rates object returned by `lookup`
 * carries exactly five number-valued fields — `inputPerM`,
 * `outputPerM`, `reasoningPerM`, `cacheReadPerM`, `cacheWritePerM`.
 * If the upstream JSON omits any of `cost.reasoning`,
 * `cost.cache_read`, or `cost.cache_write` for a given model (e.g.
 * Anthropic Claude omits reasoning; the gpt-5.5-pro pin omits both
 * cache rates), the corresponding Rates field substitutes to `0`.
 * `lookup` never throws for missing rates, and the Rates shape is
 * always complete. `cost.input` and `cost.output` are required —
 * a per-model entry that lacks both is treated as malformed and
 * surfaces at construction time (see Validation below).
 *
 * Drift posture: unknown `(providerID, modelID)` keys return `null`.
 * Loud-failure for unrecognized models happens one layer up — the
 * AttributionEngine (task 5.6) emits the pricing-drift finding and
 * falls back to v1's null-cost shape. This class is a pure lookup;
 * it does not log or throw on misses.
 *
 * Validation: the constructor validates the top-level shape
 * (`pinDate`, `pinSource`, `models`) and throws a clear, actionable
 * error on missing file, JSON parse failure, or missing top-level
 * key. Per-model entries are validated eagerly (and cached) so any
 * cost-shape problem surfaces at construction rather than at the
 * first lookup against the offending key.
 *
 * Integration note (task 5.1 boundary, NOT this task): the Nix
 * wrapper sets `OPENCODE_COST_PRICING_PATH` to the store path of
 * the JSON; `main()` reads the env var and passes the path into
 * this constructor; `AttributionEngine` gains a third constructor
 * parameter `pricingTable`. None of that wiring lives in 2.1.
 * ------------------------------------------------------------------ */

class PricingTable {
  constructor(pricingJsonPath) {
    if (typeof pricingJsonPath !== 'string' || pricingJsonPath.length === 0) {
      throw new Error(
        'PricingTable: pricingJsonPath must be a non-empty string ' +
          '(got ' + JSON.stringify(pricingJsonPath) + ').',
      );
    }

    let raw;
    try {
      raw = fs.readFileSync(pricingJsonPath, 'utf8');
    } catch (err) {
      throw new Error(
        'PricingTable: failed to read pricing JSON at ' +
          pricingJsonPath + ': ' + err.message,
      );
    }

    let parsed;
    try {
      parsed = JSON.parse(raw);
    } catch (err) {
      throw new Error(
        'PricingTable: failed to parse pricing JSON at ' +
          pricingJsonPath + ': ' + err.message,
      );
    }

    if (parsed === null || typeof parsed !== 'object' || Array.isArray(parsed)) {
      throw new Error(
        'PricingTable: pricing JSON at ' + pricingJsonPath +
          ' must be a JSON object at the top level.',
      );
    }

    // Validate top-level keys named by design.md:438 and the task brief.
    for (const required of ['pinDate', 'pinSource', 'models']) {
      if (!Object.prototype.hasOwnProperty.call(parsed, required)) {
        throw new Error(
          'PricingTable: pricing JSON at ' + pricingJsonPath +
            ' is missing the required top-level key "' + required + '".',
        );
      }
    }

    if (typeof parsed.pinDate !== 'string') {
      throw new Error(
        'PricingTable: pricing JSON at ' + pricingJsonPath +
          ' has non-string pinDate (expected ISO 8601 date string).',
      );
    }
    if (typeof parsed.pinSource !== 'string') {
      throw new Error(
        'PricingTable: pricing JSON at ' + pricingJsonPath +
          ' has non-string pinSource.',
      );
    }
    if (
      parsed.models === null ||
      typeof parsed.models !== 'object' ||
      Array.isArray(parsed.models)
    ) {
      throw new Error(
        'PricingTable: pricing JSON at ' + pricingJsonPath +
          ' "models" must be an object keyed by providerID.',
      );
    }

    // Eagerly build the (providerID, modelID) -> Rates lookup table.
    // Cache by Map keyed on `${providerID}::${modelID}` so `lookup`
    // is a single hash probe and so repeated calls return the same
    // frozen Rates object reference (design.md:439 postcondition).
    this._rates = new Map();
    const knownModels = [];

    for (const providerID of Object.keys(parsed.models)) {
      const providerEntry = parsed.models[providerID];
      if (
        providerEntry === null ||
        typeof providerEntry !== 'object' ||
        Array.isArray(providerEntry)
      ) {
        throw new Error(
          'PricingTable: pricing JSON at ' + pricingJsonPath +
            ' has non-object provider entry for "' + providerID + '".',
        );
      }

      for (const modelID of Object.keys(providerEntry)) {
        const modelEntry = providerEntry[modelID];
        if (
          modelEntry === null ||
          typeof modelEntry !== 'object' ||
          Array.isArray(modelEntry) ||
          modelEntry.cost === null ||
          typeof modelEntry.cost !== 'object' ||
          Array.isArray(modelEntry.cost)
        ) {
          throw new Error(
            'PricingTable: pricing JSON at ' + pricingJsonPath +
              ' model ' + providerID + '/' + modelID +
              ' is missing a "cost" object.',
          );
        }

        const cost = modelEntry.cost;

        // cost.input and cost.output are required per requirement 3.2;
        // every model the bundled JSON ships and every plausible
        // models.dev entry carries them. Treat absence as malformed.
        if (typeof cost.input !== 'number') {
          throw new Error(
            'PricingTable: pricing JSON at ' + pricingJsonPath +
              ' model ' + providerID + '/' + modelID +
              ' is missing required numeric cost.input.',
          );
        }
        if (typeof cost.output !== 'number') {
          throw new Error(
            'PricingTable: pricing JSON at ' + pricingJsonPath +
              ' model ' + providerID + '/' + modelID +
              ' is missing required numeric cost.output.',
          );
        }

        // cost.reasoning / cost.cache_read / cost.cache_write are
        // optional in the upstream schema; missing values substitute
        // to 0 (design.md:730, task 1.2 forward-flag). A value that
        // is present but non-numeric is a schema violation, not a
        // substitution case — fail loudly.
        const reasoningPerM = readOptionalRate(
          cost, 'reasoning', pricingJsonPath, providerID, modelID,
        );
        const cacheReadPerM = readOptionalRate(
          cost, 'cache_read', pricingJsonPath, providerID, modelID,
        );
        const cacheWritePerM = readOptionalRate(
          cost, 'cache_write', pricingJsonPath, providerID, modelID,
        );

        const rates = Object.freeze({
          inputPerM: cost.input,
          outputPerM: cost.output,
          reasoningPerM,
          cacheReadPerM,
          cacheWritePerM,
        });

        this._rates.set(providerID + '::' + modelID, rates);
        knownModels.push(Object.freeze({ providerID, modelID }));
      }
    }

    // Immutable accessors per design.md:440 invariant.
    const pinMetadata = { pinDate: parsed.pinDate, pinSource: parsed.pinSource };
    if (typeof parsed.pinVersion === 'string') {
      pinMetadata.pinVersion = parsed.pinVersion;
    }
    this._pinMetadata = Object.freeze(pinMetadata);
    this._knownModels = Object.freeze(knownModels);
  }

  /**
   * Look up rates by (providerID, modelID). Returns the cached
   * `Rates` object on hit (same reference across calls), `null` on
   * miss. Never throws.
   */
  lookup(providerID, modelID) {
    if (typeof providerID !== 'string' || typeof modelID !== 'string') {
      return null;
    }
    const hit = this._rates.get(providerID + '::' + modelID);
    return hit === undefined ? null : hit;
  }

  get pinMetadata() {
    return this._pinMetadata;
  }

  get knownModels() {
    return this._knownModels;
  }
}

/**
 * Read an optional per-million rate from a `cost` object. Missing
 * keys substitute to 0 (design.md:730 — `reasoning?` plus the same
 * rule applied to the cache rates per the task 1.2 forward-flag).
 * Present-but-non-numeric values are a schema violation and throw.
 */
function readOptionalRate(cost, key, pricingJsonPath, providerID, modelID) {
  if (!Object.prototype.hasOwnProperty.call(cost, key)) {
    return 0;
  }
  const value = cost[key];
  if (typeof value !== 'number') {
    throw new Error(
      'PricingTable: pricing JSON at ' + pricingJsonPath +
        ' model ' + providerID + '/' + modelID +
        ' has non-numeric cost.' + key + ' (got ' +
        JSON.stringify(value) + ').',
    );
  }
  return value;
}

/* ------------------------------------------------------------------ *
 * SubagentAggregator
 *
 * Recursive parent_id rollup of descendant-session token + cost
 * totals into a single SubagentBucketTotals record for the
 * originating root session. Used by the Attribution Engine (task
 * 3.3) to populate the `subagentDispatch` bucket on the root's
 * SessionAttribution.
 *
 * Topology: walks descendants via the Reader's
 * `descendantSessionsOf(rootId)`, which already implements the
 * recursive CTE on `session.parent_id`. The CTE itself does not
 * detect cycles — the SQL is `parent_id = d.id` joined unboundedly
 * — so a malformed DB whose parent_id chain forms a loop will yield
 * an infinite row stream. Cycle defence lives here: a `visited` Set
 * keyed by session id is consulted before counting each row;
 * duplicates trigger exactly one `schema_partial_data` finding per
 * cycle and bail out of the subtree by skipping the rest of the
 * iterator.
 *
 * The visited set is seeded with the root id so the root itself
 * (which descendantSessionsOf never returns anyway) cannot become
 * a phantom self-cycle, and so that if a descendant's parent_id
 * incorrectly points back at the root we treat it as a cycle on
 * first re-encounter.
 *
 * Per design.md lines 671-681 the interface signature is
 * `rollup(rootSessionId): SubagentBucketTotals`. We return
 * `{totals, findings}` instead so the Attribution Engine receives
 * findings without a second method call or instance-state read;
 * see aggregator.test.js header for the deviation rationale.
 *
 * `schemaSupportsParentLink` is true in v1 because the 2.1
 * schema-drift check verified the pinned migration set, which
 * implicitly guarantees the parent_id column. The accessor exists
 * for the 5.3 fallback contract (future opencode change drops the
 * column) but in v1 the drift check fails-loudly before this
 * accessor is consulted.
 *
 * Per-descendant token sum follows requirements 2.3 (e) + task
 * 3.1: tokens_input + tokens_output + tokens_cache_read +
 * tokens_cache_write + tokens_reasoning. SubagentBucketTotals'
 * design field is `tokensTotal: number` (single sum across all
 * kinds), not per-bucket, because the Attribution Engine consumes
 * it as one number to plug into the parent's subagentDispatch
 * bucket.
 * ------------------------------------------------------------------ */

class SubagentAggregator {
  constructor(reader) {
    this._reader = reader;
  }

  get schemaSupportsParentLink() {
    // v1 baseline: the schema-drift check in SqliteReader.open()
    // already verifies the pinned migration set, which includes
    // parent_id. A future opencode release that drops parent_id
    // would fail open() with SchemaDriftError before any
    // aggregator method is reachable, so v1 returns true
    // unconditionally. The accessor exists for the 5.3 fallback
    // contract that future implementations can flip.
    return true;
  }

  /**
   * Roll up all descendants of `rootSessionId` into a single
   * SubagentBucketTotals + a findings array.
   *
   * v2 (task 4.1) extends the return shape with `byAgent` and
   * `nullAgentDescendantIds` per design.md:515-565. The v1 keys
   * (`totals`, `findings`) are preserved verbatim so the existing
   * AttributionEngine forward-of-findings path at
   * `flakes/opencode/scripts/opencode-cost-report.js:925-927` continues to work
   * unchanged. The new fields are additive.
   *
   * Per-agent grouping rules (design.md:528-529, requirements
   * 5.1 / 5.2 / 5.4):
   *
   *   1. Walk descendants ONCE (preserving the v1 cycle bailout).
   *      During the walk, accumulate per-raw-agent buckets in a
   *      temporary Map keyed by the raw `session.agent` value
   *      (string for known agents, JS `null` for NULL rows). Also
   *      collect the IDs of NULL-agent rows into
   *      `nullAgentDescendantIds` for AttributionEngine's
   *      per-message drift check (task 5.8).
   *   2. After the walk, compute
   *      `threshold = max(SUBAGENT_BELOW_THRESHOLD_PCT *
   *      totalDescendantCount, SUBAGENT_BELOW_THRESHOLD_CHILD_FLOOR)`.
   *      Build the final `byAgent` Map by re-keying each raw
   *      bucket:
   *        - NULL agent → SUBAGENT_NULL_AGENT_LABEL
   *        - known agent with childCount < threshold →
   *          SUBAGENT_BELOW_THRESHOLD_LABEL
   *        - known agent with childCount >= threshold → keep
   *          its agent type as the key.
   *      Multiple raw buckets folding into the same final key
   *      are summed.
   *
   * Architectural strictness (design.md:530, 558): only session.*
   * rows via `SqliteReader.descendantSessionsOf`. No message-row
   * access. The drift finding is owned by AttributionEngine.
   *
   * Sum invariants (design.md:557):
   *   sum(byAgent[*].tokensTotal) === totals.tokensTotal
   *   sum(byAgent[*].cost)        === totals.cost
   *   sum(byAgent[*].childCount)  === totals.childCount
   *   nullAgentDescendantIds.length ===
   *     byAgent.get(SUBAGENT_NULL_AGENT_LABEL)?.childCount ?? 0
   *
   * @param {string} rootSessionId
   * @returns {{
   *   totals: { tokensTotal: number, cost: number, childCount: number },
   *   findings: Array<{ kind: string, detail: string }>,
   *   byAgent: Map<string, { tokensTotal: number, cost: number, childCount: number }>,
   *   nullAgentDescendantIds: ReadonlyArray<string>,
   * }}
   */
  rollup(rootSessionId) {
    // Fresh per-call state. Both `visited` and `findings` MUST be
    // local — instance-state caching would bleed cycle findings
    // and visited-ids from one rollup() into the next and break
    // the per-root attribution contract. The aggregator.test.js
    // "does not memoize across calls" test guards this. The same
    // requirement applies to the v2 additions (`rawByAgent`,
    // `nullAgentDescendantIds`).
    const visited = new Set([rootSessionId]);
    const findings = [];
    let tokensTotal = 0;
    let cost = 0;
    let childCount = 0;
    // One finding per detected cycle. The recursive CTE can revisit
    // many rows once a cycle exists; we deduplicate so the operator
    // sees one actionable finding per malformed link, not noise.
    let cycleEmitted = false;

    // Per-raw-agent collection, populated during the single
    // descendant walk. Keys are the raw `session.agent` value
    // (string OR JS `null`). The threshold + null fold runs after
    // the walk so we only iterate descendants once (the recursive
    // CTE behind `descendantSessionsOf` should not be re-driven).
    const rawByAgent = new Map();
    const nullAgentDescendantIds = [];

    // Iterate the recursive descendants. The for…of loop's early
    // termination forwards into the StatementIterator's return()
    // hook (see messagesOfSession's wrapper for the same pattern),
    // so a hard break on cycle detection releases the underlying
    // sqlite3_stmt and prevents the recursive CTE from materialising
    // unbounded rows.
    for (const session of this._reader.descendantSessionsOf(rootSessionId)) {
      if (visited.has(session.id)) {
        if (!cycleEmitted) {
          findings.push({
            kind: 'schema_partial_data',
            detail:
              `subagent rollup: parent_id cycle detected at session ` +
              `${session.id} in descendant chain from root ` +
              `${rootSessionId}; bailing out of subtree, partial ` +
              `subagent totals may be reported`,
          });
          cycleEmitted = true;
        }
        // Bail out of the entire descendant walk on first cycle.
        // The alternative — `continue` past the duplicate row —
        // still trusts the recursive CTE to terminate, but in a
        // true loop the CTE will keep emitting the same duplicate
        // rows forever and the visited check will fire every time
        // without ever advancing. break is the only safe response.
        break;
      }
      visited.add(session.id);
      const descTokens =
        (session.tokens_input || 0) +
        (session.tokens_output || 0) +
        (session.tokens_cache_read || 0) +
        (session.tokens_cache_write || 0) +
        (session.tokens_reasoning || 0);
      const descCost = session.cost || 0;
      tokensTotal += descTokens;
      cost += descCost;
      childCount += 1;

      // Per-agent accumulation. `session.agent` is TEXT NULL in
      // the live schema (flakes/opencode/scripts/opencode-cost-report.js:303 +
      // sqlite3 `.schema session`); `== null` catches both
      // undefined (defensive) and SQL NULL (which better-sqlite3
      // surfaces as JS null). The null-agent IDs branch into
      // `nullAgentDescendantIds` for AttributionEngine's task 5.8
      // drift check.
      const agentKey = session.agent == null ? null : session.agent;
      let bucket = rawByAgent.get(agentKey);
      if (!bucket) {
        bucket = { tokensTotal: 0, cost: 0, childCount: 0 };
        rawByAgent.set(agentKey, bucket);
      }
      bucket.tokensTotal += descTokens;
      bucket.cost += descCost;
      bucket.childCount += 1;
      if (agentKey === null) {
        nullAgentDescendantIds.push(session.id);
      }
    }

    // Threshold + null-fold pass (design.md:529).
    //
    // Floor semantics: max(pct * N, floor) means an agent with
    // childCount < floor folds regardless of N. With the v1.5
    // defaults (PCT=0.01, FLOOR=1) this is identical to "fold
    // when childCount < max(0.01 * N, 1)" — which on tiny N
    // collapses to "fold when childCount < 1" (i.e. never; every
    // present agent has childCount >= 1). The floor matters on
    // larger N (e.g. N=200 → threshold=2 → single-occurrence
    // agents fold).
    const threshold = Math.max(
      SUBAGENT_BELOW_THRESHOLD_PCT * childCount,
      SUBAGENT_BELOW_THRESHOLD_CHILD_FLOOR,
    );
    const byAgent = new Map();
    const addToBucket = (key, src) => {
      let dst = byAgent.get(key);
      if (!dst) {
        dst = { tokensTotal: 0, cost: 0, childCount: 0 };
        byAgent.set(key, dst);
      }
      dst.tokensTotal += src.tokensTotal;
      dst.cost += src.cost;
      dst.childCount += src.childCount;
    };
    for (const [agentKey, bucket] of rawByAgent) {
      if (agentKey === null) {
        addToBucket(SUBAGENT_NULL_AGENT_LABEL, bucket);
      } else if (bucket.childCount < threshold) {
        addToBucket(SUBAGENT_BELOW_THRESHOLD_LABEL, bucket);
      } else {
        addToBucket(agentKey, bucket);
      }
    }
    // Freeze entries to honour the ReadonlyMap contract from
    // design.md:546. Map.prototype lacks a structural freeze
    // primitive (Object.freeze on a Map is a no-op against .set
    // / .delete), so entry-level freeze is the strongest portable
    // guarantee — accidental mutation through `result.byAgent.get(k)`
    // throws in strict mode. nullAgentDescendantIds gets the
    // proper frozen-array treatment.
    for (const bucket of byAgent.values()) {
      Object.freeze(bucket);
    }
    Object.freeze(nullAgentDescendantIds);

    return {
      totals: { tokensTotal, cost, childCount },
      findings,
      byAgent,
      nullAgentDescendantIds,
    };
  }
}

/* ------------------------------------------------------------------ *
 * TokenizerSplitter
 *
 * Walks the parts of one session and accumulates per-provenance
 * token counts using tiktoken's `cl100k_base` encoding. Lazy-init
 * + per-process cache the encoder (design.md:752-753); the rest of
 * the pipeline (Attribution Engine, task 3.3) constructs a single
 * Tokenizer per CLI invocation and shares it across every session.
 *
 * Classification rules (design.md:766-787; tasks.md:209-214):
 *
 *   - part.type == "text" AND messages.get(part.message_id).role
 *     == "system"                                  → systemPrompt
 *   - part.type == "text" AND role ∈ {user, assistant}
 *                                                  → history
 *   - part.type == "tool" AND part.data.state.output is a non-empty
 *     string                                       → toolOutput
 *   - part.type == "reasoning"                     → SKIP (counted
 *     in tokens_reasoning, not in the input bucket)
 *   - part.type ∈ {step-start, step-finish, compaction, agent,
 *     patch, file}                                 → SKIP (metadata,
 *     not in prompt body)
 *   - everything else                              → unclassifiedCount
 *
 * Text content extraction matches the on-disk shape that
 * SqliteReader.partsOfSession returns: `part.data` is a JSON string
 * (better-sqlite3 returns the raw TEXT column). We parse it once per
 * part and then read `data.text` for text/reasoning/metadata-style
 * parts and `data.state.output` for tool parts.
 *
 * Unknown-type contribution: the design says "Tokens summed across
 * parts whose part.type did not match any classification rule"
 * (design.md:806-810), so we DO encode the part's content rather
 * than counting "1 per unknown part". We try the text body first,
 * then the tool-output body, then fall back to JSON-stringifying
 * the parsed data so even a part with a completely novel shape
 * accrues some signal — the Attribution Engine (3.3) only needs
 * "did anything land here?" as the trigger for its
 * schema_partial_data finding.
 *
 * Text-part fallback (role lookup miss): a text part whose
 * `message_id` isn't in the `messages` Map, or whose message row
 * has `role` neither "system" nor "user" nor "assistant", goes to
 * unclassifiedCount — NOT silently into a default bucket. The
 * design's 5.4 contract ("fail loud, not silent") means anything
 * the classifier can't place must end up where 3.3 can surface it.
 *
 * What we deliberately do NOT do here:
 *
 *   - We don't free the tiktoken encoder. Per the task brief, the
 *     "memory leak" of holding the encoder for the process lifetime
 *     is acceptable for a one-shot CLI — correctness over tidy.
 *   - We don't filter "cached-prefix" parts. The design mentions
 *     this for completeness (lines 757-758) but the v1 opencode
 *     part rows carry no cache marker; the cached/uncached split
 *     comes from session.tokens_cache_read / .tokens_cache_write
 *     totals, which the Attribution Engine reads directly. The
 *     Tokenizer's output is consumed only as proportions over the
 *     three classified buckets.
 * ------------------------------------------------------------------ */

// Skipped non-classified part types per design.md:777-780. Built
// once as a Set so the per-part lookup is O(1). Module-scope so we
// don't allocate a fresh Set on every classifyAndCount call.
const TOKENIZER_SKIPPED_TYPES = Object.freeze(
  new Set(['reasoning', 'step-start', 'step-finish', 'compaction', 'agent', 'patch', 'file']),
);

class TokenizerSplitter {
  /**
   * @param {Readonly<{
   *   systemPrompt: unknown,
   *   agentsMd: unknown,
   *   mcpToolSchemas: unknown,
   *   accumulatedHistory: unknown,
   *   accumulatedToolOutputs: unknown,
   * }>} [markers=DEFAULT_MARKERS] cachedRead classifier markers
   *   keyed by sub-bucket name (minus the `Cached` suffix). Each
   *   value is either `MARKER_UNRELIABLE_SENTINEL` (the classifier
   *   cannot reliably classify parts into that sub-bucket — they
   *   collapse into `unclassifiedCached` and `markersDegraded`
   *   flips to `true`) or `MARKER_BY_STRUCTURE` (dispatch by
   *   `message.role` / `part.type`). Production callers pass no
   *   argument; the default is `DEFAULT_MARKERS` from task 1.5,
   *   which encodes the bundled production constants. Unit tests
   *   inject alternative maps to exercise the happy path and the
   *   all-broken path independently of the production defaults.
   */
  constructor(markers = DEFAULT_MARKERS) {
    // Lazy-init sentinel. The constructor MUST NOT call
    // get_encoding — task brief lazy-init contract, reader.test.js
    // -style white-box assertion in tokenizer.test.js, AND the
    // operational requirement that a `--help` / `--supported-opencode-version`
    // run (task 5.x) doesn't pay tiktoken's startup cost.
    this._encoding = null;

    // Hold the marker map for per-call dispatch. Computed once per
    // instance: the set of marker names whose value is the
    // unreliable sentinel becomes the `failedMarkers` array on
    // every classifyAndCount return, and the boolean `markersDegraded`
    // flag is derived from that. Doing this at construction (not
    // per-call) avoids re-walking the same five-entry map on every
    // session in a multi-session run.
    this._markers = markers;
    const failed = [];
    for (const name of [
      'systemPrompt',
      'agentsMd',
      'mcpToolSchemas',
      'accumulatedHistory',
      'accumulatedToolOutputs',
    ]) {
      if (markers[name] === MARKER_UNRELIABLE_SENTINEL) {
        failed.push(name);
      }
    }
    this._failedMarkers = Object.freeze(failed);
    this._markersDegraded = failed.length > 0;
  }

  /**
   * Returns the cached tiktoken encoder, initializing it on first
   * call. Subsequent calls reuse the same instance for the lifetime
   * of this TokenizerSplitter (and, in normal CLI use, the lifetime
   * of the process).
   */
  _ensureEncoding() {
    if (this._encoding === null) {
      // Require lazily: keeps the constructor cheap and lets a unit
      // test that exercises only the no-encoder paths (e.g. the
      // "every metadata type is skipped" test) avoid pulling
      // tiktoken in at all. The require() result is cached by Node
      // so a second invocation of _ensureEncoding (different
      // TokenizerSplitter instance) does not re-traverse the module
      // graph.
      const { get_encoding } = require('tiktoken');
      this._encoding = get_encoding('cl100k_base');
    }
    return this._encoding;
  }

  /**
   * Compute per-provenance token counts for the parts of a single
   * session.
   *
   * @param {Iterable<object>} parts          part rows in any order;
   *   we treat them independently so the StatementIterator from
   *   SqliteReader.partsOfSession can be passed in directly (a for-of
   *   walk is the only iteration shape we use).
   * @param {ReadonlyMap<string, object>} messages
   *   map keyed by message.id with a `role` field on each value
   *   (SqliteReader.messagesOfSession already pre-parses it).
   * @returns {{
   *   systemPrompt: number,
   *   history: number,
   *   toolOutput: number,
   *   unclassifiedCount: number,
   *   cachedReadBreakdown: {
   *     systemPromptCached: number,
   *     agentsMdCached: number,
   *     mcpToolSchemasCached: number,
   *     accumulatedHistoryCached: number,
   *     accumulatedToolOutputsCached: number,
   *     unclassifiedCached: number,
   *   },
   *   markersDegraded: boolean,
   *   failedMarkers: ReadonlyArray<string>,
   *   byTool: ReadonlyMap<string, { cached: number, uncached: number }>,
   * }} TokenizerProvenance. The four v1 keys are always present
   *   (consumed by AttributionEngine's existing Flow 2). The v2
   *   additions — cachedReadBreakdown's six sub-buckets, the
   *   markersDegraded boolean, the failedMarkers array, and the
   *   byTool per-tool decomposition — surface the cachedRead
   *   classifier state introduced in task 3.1 and the per-tool
   *   dimension introduced in task 3.2 (design.md TokenizerSplitter
   *   (extended) lines 454-514, Decision 6 lines 829-836). The v2
   *   fields are computed in the SAME single-pass walk as the v1
   *   fields; every part contributes to exactly one v1 bucket AND
   *   exactly one v2 cachedRead sub-bucket. AttributionEngine
   *   (task 5.7) consumes markersDegraded / failedMarkers to choose
   *   between Strategy A and the proportional-from-uncached
   *   fallback; AttributionEngine (task 5.4) consumes byTool to
   *   compute per-tool dollar contributions; ReportSerializer
   *   surfaces the cachedRead breakdown, byTool, and the
   *   degraded-state finding.
   *
   * Cached/uncached partition for byTool (Approach C from task 3.2
   * brief): each tool part contributes its full tiktoken count to
   * BOTH `cached` and `uncached`. The apparent double-counting does
   * NOT survive into dollars because AttributionEngine apportions
   * session-level cachedRead dollars and uncached input dollars
   * across the per-tool weights INDEPENDENTLY — each side is
   * normalized within its own dollar total. Tool parts that
   * contribute 0 tokens to v1 toolOutput (state.output absent or
   * empty) do NOT create a byTool key. The literal name
   * "(unknown-tool)" is used as the residual for tool parts whose
   * tool-name field is missing or non-string under BOTH probes.
   *
   * Tool-name extraction tries `data.name` first (per design.md
   * TokenizerSplitter Service Interface lines 504-510) AND falls
   * back to `data.tool` when `data.name` is missing/non-string —
   * because the real opencode tool-part payload uses `tool` rather
   * than `name`, while the design spec and any future migration to
   * `name` both remain honored. See `## Implementation Notes` for
   * task 3.2 in `.kiro/specs/v2-diagnosis/tasks.md` for the
   * rationale.
   */
  classifyAndCount(parts, messages) {
    const enc = this._ensureEncoding();

    // v1 buckets — semantics unchanged from the pre-task-3.1
    // contract. AttributionEngine's existing Flow 2 depends on
    // these four keys remaining stable.
    let systemPrompt = 0;
    let history = 0;
    let toolOutput = 0;
    let unclassifiedCount = 0;

    // v2 cachedRead sub-buckets — populated in parallel during the
    // same per-part walk. Per-part the rule is:
    //
    //   role=system text  → if markers.systemPrompt is by-structure,
    //                        systemPromptCached; if unreliable,
    //                        unclassifiedCached. (agentsMd and
    //                        mcpToolSchemas markers contribute to
    //                        the static markersDegraded fact but do
    //                        not gate per-part dispatch — there is
    //                        no content-shape signal beyond `role`
    //                        in the structural dispatch case.)
    //   role=user|assistant text → if markers.accumulatedHistory is
    //                        by-structure, accumulatedHistoryCached;
    //                        if unreliable, unclassifiedCached.
    //   type=tool         → if markers.accumulatedToolOutputs is
    //                        by-structure, accumulatedToolOutputsCached;
    //                        if unreliable, unclassifiedCached.
    //   Anything else     → unclassifiedCached.
    //
    // The unreliable sentinel checks read `this._markers` rather
    // than re-reading the module-level constants so that a
    // unit-test-injected markers map controls the dispatch.
    let systemPromptCached = 0;
    let agentsMdCached = 0; // populated only by future content-shape grep; today always 0
    let mcpToolSchemasCached = 0; // ditto
    let accumulatedHistoryCached = 0;
    let accumulatedToolOutputsCached = 0;
    let unclassifiedCached = 0;

    // v2 byTool — per-tool decomposition of tool-output tokens
    // (task 3.2 / Requirement 6.1, 6.2). Keyed by literal tool name
    // extracted defensively from `part.data.name` first (per
    // design.md Service Interface), then `part.data.tool` as a
    // fallback for the real opencode payload shape; non-string /
    // missing under BOTH probes fold into the residual key
    // `(unknown-tool)`. Each entry holds a `{ cached, uncached }`
    // pair both populated from the same tiktoken count (Approach C
    // from the 3.2 task brief); AttributionEngine apportions
    // session dollars across the partitions independently so the
    // equal-value bookkeeping doesn't over-count downstream.
    const byTool = new Map();

    const systemPromptMarkerReliable =
      this._markers.systemPrompt !== MARKER_UNRELIABLE_SENTINEL;
    const accumulatedHistoryMarkerReliable =
      this._markers.accumulatedHistory !== MARKER_UNRELIABLE_SENTINEL;
    const accumulatedToolOutputsMarkerReliable =
      this._markers.accumulatedToolOutputs !== MARKER_UNRELIABLE_SENTINEL;

    for (const part of parts) {
      const type = part.type;

      // Skipped types short-circuit before parsing data — saves a
      // JSON.parse per skipped row, which matters for long sessions
      // where step-start / step-finish parts dominate. Applies to
      // BOTH the v1 and v2 splits (a metadata part contributes
      // zero to every bucket, cached or uncached).
      if (TOKENIZER_SKIPPED_TYPES.has(type)) {
        continue;
      }

      // Parse data once per part. The DB-backed path sends in a
      // string; synthetic tests may send in an already-parsed
      // object — accept either so unit tests don't have to mimic
      // better-sqlite3's TEXT-column shape exactly.
      let data;
      if (typeof part.data === 'string') {
        try {
          data = JSON.parse(part.data);
        } catch {
          // Malformed JSON: treat as unknown content. We can't
          // extract a text body so the part falls through to the
          // unclassified branch via the type test below; that's
          // already the right behavior for `text` / `tool` types
          // whose payloads aren't parseable.
          data = null;
        }
      } else {
        data = part.data;
      }

      if (type === 'text') {
        const text = (data && typeof data.text === 'string') ? data.text : '';
        if (text.length === 0) {
          // Empty text body: no tokens to bucket. Skip rather than
          // unclassify — a zero-length text part isn't a schema
          // surprise, just an empty turn.
          continue;
        }
        const message = messages.get(part.message_id);
        const role = message && typeof message.role === 'string' ? message.role : null;
        const tokens = enc.encode(text).length;
        if (role === 'system') {
          systemPrompt += tokens;
          // cachedRead dispatch: systemPrompt marker decides whether
          // the part has a named home or falls into the residual.
          if (systemPromptMarkerReliable) {
            systemPromptCached += tokens;
          } else {
            unclassifiedCached += tokens;
          }
        } else if (role === 'user' || role === 'assistant') {
          history += tokens;
          if (accumulatedHistoryMarkerReliable) {
            accumulatedHistoryCached += tokens;
          } else {
            unclassifiedCached += tokens;
          }
        } else {
          // Text part whose role we can't resolve (missing message
          // row, malformed message.data, or a role value opencode
          // adds later that isn't system/user/assistant). The 5.4
          // fail-loud contract says: surface, don't silently bucket.
          unclassifiedCount += tokens;
          // Same logic on the cached side: no resolvable role
          // means no defensible named sub-bucket.
          unclassifiedCached += tokens;
        }
      } else if (type === 'tool') {
        const output = data && data.state && typeof data.state.output === 'string'
          ? data.state.output
          : '';
        if (output.length > 0) {
          const tokens = enc.encode(output).length;
          toolOutput += tokens;
          if (accumulatedToolOutputsMarkerReliable) {
            accumulatedToolOutputsCached += tokens;
          } else {
            unclassifiedCached += tokens;
          }
          // byTool dispatch: extract the tool name defensively from
          // either of the two known fields. Primary probe is
          // `data.name` (per design.md TokenizerSplitter Service
          // Interface lines 504-510 / task 3.2 acceptance criterion 2).
          // Fallback probe is `data.tool` — the field the real
          // opencode tool-part payload actually uses today. Either
          // string value produces a real key; missing or non-string
          // (number, null, object, undefined) under BOTH probes
          // fold into the literal residual "(unknown-tool)". See
          // `## Implementation Notes` for task 3.2 in
          // `.kiro/specs/v2-diagnosis/tasks.md` for the rationale.
          // We populate byTool ONLY for tool parts that contributed
          // >0 tokens to v1 toolOutput — pending / running /
          // empty-output tool parts must NOT pollute byTool with
          // zero-count entries (task brief REFACTOR guidance:
          // omit cleanly).
          let name;
          if (data && typeof data.name === 'string') {
            name = data.name;
          } else if (data && typeof data.tool === 'string') {
            name = data.tool;
          } else {
            name = '(unknown-tool)';
          }
          const existing = byTool.get(name);
          if (existing === undefined) {
            byTool.set(name, { cached: tokens, uncached: tokens });
          } else {
            // Aggregate across multiple parts under the same tool
            // name. Replace rather than mutate so we can freeze
            // each final entry uniformly at the end of the walk.
            byTool.set(name, {
              cached: existing.cached + tokens,
              uncached: existing.uncached + tokens,
            });
          }
        }
        // Tool parts whose state.output is absent or empty (pending
        // / running / errored-without-body) contribute 0. They are
        // NOT unclassified — the design rule covers tool parts
        // explicitly; the "no output" condition is just an empty
        // contribution. Same rationale extends to byTool: a
        // zero-token tool part has no per-tool weight to record.
      } else {
        // Unknown part.type. Extract whatever content we can find
        // so the Attribution Engine sees a non-zero count (its
        // trigger for the schema_partial_data finding). Fallback
        // order matches the most-likely content carriers in
        // opencode's part.data shape.
        let content = '';
        if (data && typeof data.text === 'string') {
          content = data.text;
        } else if (data && data.state && typeof data.state.output === 'string') {
          content = data.state.output;
        } else if (data !== null && data !== undefined) {
          // Last-resort fallback: serialize the whole parsed data
          // blob so we count *something* proportional to the part's
          // size. Better an over-count than a silent zero.
          try {
            content = JSON.stringify(data);
          } catch {
            content = '';
          }
        }
        if (content.length > 0) {
          const tokens = enc.encode(content).length;
          unclassifiedCount += tokens;
          // Unknown part.type has no named cachedRead sub-bucket;
          // mirror the v1 unclassified behavior on the cached side.
          unclassifiedCached += tokens;
        }
      }
    }

    // Freeze each byTool entry so downstream consumers
    // (AttributionEngine 5.4, ReportAssembler 6.2) cannot mutate
    // per-tool counts by reference. Map itself can't be made
    // truly read-only via Object.freeze (Map.prototype.set is not
    // a frozen own property), but freezing the entries blocks the
    // primary mutation risk: a consumer that does
    // `byTool.get(name).cached++` for a per-tool accumulator.
    for (const [name, entry] of byTool) {
      byTool.set(name, Object.freeze(entry));
    }

    return {
      // v1 fields — UNCHANGED contract.
      systemPrompt,
      history,
      toolOutput,
      unclassifiedCount,
      // v2 cachedRead breakdown.
      cachedReadBreakdown: {
        systemPromptCached,
        agentsMdCached,
        mcpToolSchemasCached,
        accumulatedHistoryCached,
        accumulatedToolOutputsCached,
        unclassifiedCached,
      },
      // v2 degraded-marker signal. Computed STATICALLY at constructor
      // time from the marker map; included on every return so
      // downstream consumers (AttributionEngine 5.7, ReportSerializer)
      // get the signal even when `parts` is empty.
      markersDegraded: this._markersDegraded,
      failedMarkers: this._failedMarkers,
      // v2 per-tool decomposition (task 3.2 / Requirement 6.1, 6.2).
      // Always a Map (possibly empty); see classifyAndCount JSDoc
      // for the cached/uncached partition semantics.
      byTool,
    };
  }
}

/* ------------------------------------------------------------------ *
 * AttributionEngine
 *
 * Per-session 5-bucket attribution composer. Wires the SQLite Reader,
 * Subagent Aggregator, and Tokenizer Splitter together and produces
 * one SessionAttribution per root session: authoritative buckets
 * straight from opencode + the recursive subagent rollup, uncached
 * sub-buckets from the Flow 2 proportional split, cost.total from
 * session.cost, and findings flowing through from the aggregator plus
 * the Engine's own per-session findings.
 *
 * Per design.md:617-624 the published signature is
 * `attributeSession(session, parts, subagentBucket)`. We adopt the
 * simpler one-arg variant the task brief sanctions: the Engine
 * already has the reader + aggregator + tokenizer in its constructor,
 * so re-asking the caller to materialize parts / messages / the
 * subagent rollup is just busywork. The reader's iteration methods
 * are lazy (StatementIterator), so the Engine itself controls when
 * to spend the I/O. See task 3.3 brief lines on signature deviation
 * for the rationale.
 *
 * Flow 2 proportional math (design.md:574-586; tasks.md:240-245):
 *
 *   T_input = session.tokens_input
 *   P_sys   = Tokenizer.classifyAndCount(parts, messages).systemPrompt
 *   P_hist  = Tokenizer.classifyAndCount(parts, messages).history
 *   P_tool  = Tokenizer.classifyAndCount(parts, messages).toolOutput
 *   P_sum   = P_sys + P_hist + P_tool
 *
 *   bucket_sys  = round(T_input * P_sys  / P_sum)
 *   bucket_hist = round(T_input * P_hist / P_sum)
 *   bucket_tool = T_input - bucket_sys - bucket_hist   // last-bucket
 *                                                      // absorbs
 *                                                      // rounding
 *
 *   INVARIANT: bucket_sys + bucket_hist + bucket_tool == T_input
 *
 * When P_sum is 0 (all parts skipped or unclassified — degenerate
 * case where the Tokenizer can't see any classifiable content) we
 * can't divide and we don't try to: all three uncached sub-buckets
 * collapse to 0 and an `unclassifiable_input` finding fires. This
 * intentionally violates the INVARIANT in the sum-correctness sense
 * (0+0+0 != T_input), but the finding makes the gap visible and the
 * Reporter (4.2) is responsible for showing T_input as
 * "unattributed" in that case. The INVARIANT exit-5 enforcement
 * below treats this branch as a special case: the violation is
 * expected when the finding fired, so we do NOT throw.
 *
 * Findings emitted per session (design.md:591-603; tasks.md:246-250):
 *
 *   - per_bucket_cost_deferred — ALWAYS emitted, every session.
 *     Operator-facing reminder that the per-bucket cost.* fields are
 *     null and that a follow-on spec is the trigger to populate them.
 *   - unclassifiable_input — emitted when P_sum == 0.
 *   - schema_partial_data — emitted when
 *     provenance.unclassifiedCount > 0, naming the count. The task
 *     brief notes the part.type-name list is acceptable as a
 *     placeholder for v1 since the Tokenizer's ProvenanceCounts
 *     intentionally doesn't expose type names; the count alone is
 *     sufficient signal.
 *   - findings forwarded from SubagentAggregator.rollup() (cycle
 *     detection, parent_id fallback, etc.) flow through verbatim.
 *
 * NOT emitted by the Engine: `caching_not_enabled`. That's a
 * report-level (global) finding emitted by 4.2 when the sum of
 * tokens_cache_read across every in-scope session is 0.
 *
 * State: nothing cached across attributeSession() calls. Each call
 * builds its own visited set / findings array / messages Map. The
 * Tokenizer's encoder is cached for the lifetime of the
 * TokenizerSplitter instance (its own contract), but that's
 * orthogonal — the encoder is stateless w.r.t. attribution.
 * ------------------------------------------------------------------ */

class AttributionEngine {
  constructor(reader, aggregator, tokenizer, pricingTable) {
    this._reader = reader;
    this._aggregator = aggregator;
    this._tokenizer = tokenizer;
    // Task 5.1: pricingTable is wired through the constructor +
    // main() per design.md §PricingTable Implementation Notes and
    // §AttributionEngine (extended). 5.1 only stores the reference;
    // the per-message cost-compute path that *consumes* this table
    // is task 5.2's boundary. Accept null/undefined so existing
    // 3-param call sites (older tests / standalone unit harnesses)
    // keep working without per-test pricing fixtures.
    this._pricingTable = pricingTable == null ? null : pricingTable;
  }

  /**
   * Compute the SessionAttribution for one root session.
   *
   * @param {object} session a session row from SqliteReader (any
   *   shape that has the documented column names).
   * @returns {{
   *   sessionId: string,
   *   directory: string,
   *   agent: string|null,
   *   model: string|null,
   *   timeCreated: number,
   *   timeUpdated: number,
   *   tokens: {
   *     cachedRead: number, cachedWrite: number,
   *     uncachedSystemPrompt: number, history: number,
   *     toolOutputs: number, output: number, reasoning: number,
   *     subagentDispatch: number,
   *   },
   *   cost: {
   *     total: number,
   *     cachedRead: null, cachedWrite: null, uncachedInput: null,
   *     output: null, reasoning: null, subagentDispatch: null,
   *   },
   *   findings: Array<{ kind: string, detail: string }>,
   * }}
   */
  attributeSession(session) {
    const findings = [];

    // ── Subagent rollup ──────────────────────────────────────────
    // Aggregator returns {totals, findings}; the totals' tokensTotal
    // plugs straight into the subagentDispatch bucket and the
    // findings (cycle / fallback) flow through verbatim.
    const rollup = this._aggregator.rollup(session.id);
    const subagentDispatch = rollup.totals.tokensTotal || 0;
    for (const f of rollup.findings) {
      findings.push(f);
    }

    // ── Tokenizer proportional split ─────────────────────────────
    // Materialize parts + the role-keyed messages map. The reader's
    // iteration methods return lazy iterables; we drain them into
    // arrays / a Map because the Tokenizer needs a finite parts
    // walk AND the part→message lookup requires random access. For
    // typical session sizes (tens to low-hundreds of parts) this
    // is negligible; large-session memory pressure is a known
    // accepted cost documented in design.md performance notes.
    const parts = [];
    for (const p of this._reader.partsOfSession(session.id)) {
      parts.push(p);
    }
    const messages = new Map();
    for (const m of this._reader.messagesOfSession(session.id)) {
      messages.set(m.id, m);
    }
    const provenance = this._tokenizer.classifyAndCount(parts, messages);
    const P_sys = provenance.systemPrompt;
    const P_hist = provenance.history;
    const P_tool = provenance.toolOutput;
    const P_sum = P_sys + P_hist + P_tool;
    const T_input = session.tokens_input || 0;

    let uncachedSystemPrompt;
    let history;
    let toolOutputs;
    let unclassifiableFired = false;
    if (P_sum === 0) {
      // Degenerate path: nothing classifiable. The proportional
      // split is undefined; collapse all three sub-buckets to 0 and
      // emit unclassifiable_input. The Reporter shows T_input as
      // unattributed; per design.md:602-603 this is a finding, not
      // an error.
      uncachedSystemPrompt = 0;
      history = 0;
      toolOutputs = 0;
      findings.push({
        kind: 'unclassifiable_input',
        detail:
          `session ${session.id}: no classifiable parts available ` +
          `(systemPrompt+history+toolOutput == 0); ${T_input} ` +
          `tokens_input left unattributed across the three ` +
          `proportional sub-buckets`,
      });
      unclassifiableFired = true;
    } else {
      uncachedSystemPrompt = Math.round((T_input * P_sys) / P_sum);
      history = Math.round((T_input * P_hist) / P_sum);
      // Last bucket absorbs all rounding error so the integer sum
      // is exact. This is what makes the INVARIANT below trivially
      // true on the happy path.
      toolOutputs = T_input - uncachedSystemPrompt - history;
    }

    // ── Schema_partial_data for unclassified part.type values ───
    // Tokenizer's ProvenanceCounts intentionally exposes only the
    // count (not the type names) to keep the surface narrow. We
    // surface the count here so 3.3's observable contract is met;
    // a follow-up could extend ProvenanceCounts with a type-name
    // set if operator-facing diagnostics need more.
    if (provenance.unclassifiedCount > 0) {
      findings.push({
        kind: 'schema_partial_data',
        detail:
          `session ${session.id}: tokenizer reported ` +
          `${provenance.unclassifiedCount} tokens under unrecognized ` +
          `part.type values (count only; type names not surfaced ` +
          `in v1 Tokenizer ProvenanceCounts shape). These tokens ` +
          `are NOT folded into any attribution bucket; surface as ` +
          `a partial-data finding so the operator can update the ` +
          `Tokenizer classification rules or pin opencode back to ` +
          `the supported version range.`,
      });
    }

    // ── INVARIANT enforcement ────────────────────────────────────
    // Sum-correctness guarantee (design.md:587-588). When the
    // proportional math ran, the last-bucket-absorbs-rounding
    // trick makes the sum exact by construction; if this ever
    // fails it's a math bug, not a data bug, and per the design's
    // Error Categories (exit code 5) the right move is to throw.
    // We skip the check when the unclassifiable_input branch fired
    // because 0+0+0 != T_input is the expected degenerate state.
    if (!unclassifiableFired) {
      const sum = uncachedSystemPrompt + history + toolOutputs;
      if (sum !== T_input) {
        throw new Error(
          `AttributionEngine INVARIANT violated for session ` +
            `${session.id}: uncachedSystemPrompt(${uncachedSystemPrompt}) + ` +
            `history(${history}) + toolOutputs(${toolOutputs}) = ${sum}, ` +
            `expected T_input=${T_input}. This is a programming error in ` +
            `the proportional split (Flow 2 math); exit code 5 per design ` +
            `Error Categories.`,
        );
      }
    }

    // ── per_bucket_cost_deferred (always emitted) ───────────────
    // R7.AC4 + design.md Decision 1: the kind code is preserved
    // verbatim in v2 so existing JSON readers continue to see the
    // same key, but the human-readable detail string is rewritten
    // when V2_COST_COMPUTE_ENABLED is on to reflect the new state
    // (per-bucket cost is now populated rather than deferred).
    //
    // The flag gating mirrors every other v2 observable change
    // (tasks 5.2 – 5.8): flag OFF preserves the v1 wording verbatim
    // so integration goldens stay byte-identical until task 8.1
    // refreshes them; flag ON emits the canonical v2 wording from
    // design.md:800 (Decision 1, frozen at design time).
    let perBucketCostDeferredDetail;
    if (V2_COST_COMPUTE_ENABLED) {
      // Canonical v2 wording — design.md Decision 1 (line 800).
      // This text is part of the spec; do not paraphrase.
      perBucketCostDeferredDetail =
        `session ${session.id}: per-bucket cost is now populated ` +
        `by v2 (was null in v1). This finding kind is retained for ` +
        `R7.AC4 forward-compatibility and now records the v1->v2 ` +
        `migration of the per-bucket cost fields rather than a ` +
        `deferred state.`;
    } else {
      // Legacy v1 wording — frozen by the integration goldens at
      // flakes/opencode/tests/opencode-cost-diagnosis/integration/golden/
      // fixture-365d-all.{md,json}. Task 8.1 refreshes the goldens
      // and a follow-on commit removes the flag; this branch goes
      // away with it.
      perBucketCostDeferredDetail =
        `session ${session.id}: cost.total = ${session.cost || 0} is ` +
        `populated from opencode's authoritative session.cost; ` +
        `per-bucket cost fields (cachedRead/cachedWrite/uncachedInput/` +
        `output/reasoning/subagentDispatch) require recomputing from ` +
        `token counts × model pricing and are deferred to a follow-on ` +
        `spec. Set to null in v1; shape preserved for forward-compat.`;
    }
    findings.push({
      kind: 'per_bucket_cost_deferred',
      detail: perBucketCostDeferredDetail,
    });

    // ── Cost shape selection (v1 null shape vs v2 populated) ────
    // Default flag OFF: emit the historical v1 cost shape (six
    // null per-bucket fields + total). Flag ON: walk messages
    // chronologically, look up rates, accumulate per-bucket
    // dollar contributions across the nine v2 flat fields, and
    // apportion the uncached-input cost across the three
    // sub-buckets using the same P_sys:P_hist:P_tool ratio v1
    // already computed for the token side above.
    let cost;
    if (V2_COST_COMPUTE_ENABLED) {
      cost = this._computeV2Cost(session, messages, rollup, {
        P_sys,
        P_hist,
        P_tool,
        P_sum,
        // Task 5.3: count-based apportionment input for the
        // cachedRead sub-bucket cost decomposition. The classifier
        // (TokenizerSplitter, task 3.1) always returns the 6 keys
        // even when markersDegraded; the apportionment below
        // handles all-zero-counts cleanly.
        cachedReadBreakdown: provenance.cachedReadBreakdown,
        // Task 5.4: per-tool weight input for the toolOutputsByTool
        // partition apportionment. Always a Map (possibly empty) per
        // TokenizerSplitter's contract; the apportionment block
        // below handles size===0 cleanly as well as the degenerate
        // sumCached===0 / sumUncached===0 weight cases.
        byTool: provenance.byTool,
        // Task 5.7: classifier-degraded signal. When true, the
        // cachedRead apportionment block in _computeV2Cost
        // REPLACES the count-based path with the
        // proportional-from-uncached split (design.md Decision 6,
        // lines 829-836). The attributeSession finding emit below
        // reads provenance.markersDegraded / failedMarkers
        // directly — passing them here keeps _computeV2Cost
        // self-contained on the cost-shape side.
        markersDegraded: provenance.markersDegraded === true,
        failedMarkers: Array.isArray(provenance.failedMarkers)
          ? provenance.failedMarkers
          : [],
      });
    } else {
      cost = {
        total: session.cost || 0,
        cachedRead: null,
        cachedWrite: null,
        uncachedInput: null,
        output: null,
        reasoning: null,
        subagentDispatch: null,
      };
    }

    // ── Reconciliation (task 5.5, requirements 2.3 + 2.4) ──────
    // Sum the 6 top-level per-bucket cost fields and compare to
    // session.cost. The 3 uncached sub-buckets
    // (uncachedSystemPrompt / history / toolOutputs) are NOT
    // summed because the 5.2 invariant guarantees they partition
    // uncachedInput exactly — including them would double-count.
    //
    // Tolerance per design.md:580 and tasks.md:Requirements 2.3:
    //   max(COST_INVARIANT_TOLERANCE_PCT × session.cost,
    //       COST_INVARIANT_TOLERANCE_FLOOR_USD)
    // = max(0.001 × session.cost, $0.01). The floor dominates for
    // tiny sessions (< $10); the percentage dominates for large
    // ones. Outside tolerance → emit cost_invariant_violation
    // naming session id, expected (session.cost), actual
    // (per-bucket sum). Within tolerance → no finding.
    //
    // R2.AC4: the finding NEVER blocks emission. Reconciliation is
    // a pure read of the just-computed cost shape; no throw, no
    // early return, no mutation of `cost` itself.
    //
    // Gated on V2_COST_COMPUTE_ENABLED: the v1 path emits null
    // per-bucket fields and there is nothing to reconcile.
    //
    // Gated on the non-enumerable `_v2PricingDrift` marker that
    // _computeV2Cost sets when a per-message lookup fails. A
    // partial sum would necessarily fail tolerance and task 5.6
    // owns the pricing_table_drift finding + cost-shape
    // nullification for that path — a cost_invariant_violation
    // here on drift would be redundant noise. The marker check is
    // forward-compatible with 5.6's null-shape replacement (which
    // would otherwise reduce to 0 and trigger false positives).
    if (V2_COST_COMPUTE_ENABLED && !cost._v2PricingDrift) {
      const actualSum =
        (cost.cachedRead || 0) +
        (cost.cachedWrite || 0) +
        (cost.uncachedInput || 0) +
        (cost.output || 0) +
        (cost.reasoning || 0) +
        (cost.subagentDispatch || 0);
      const expected = session.cost || 0;
      const delta = Math.abs(actualSum - expected);
      const tolerance = Math.max(
        COST_INVARIANT_TOLERANCE_PCT * expected,
        COST_INVARIANT_TOLERANCE_FLOOR_USD,
      );
      if (delta > tolerance) {
        findings.push({
          kind: 'cost_invariant_violation',
          detail:
            `session ${session.id}: per-bucket sum diverged from ` +
            `session.cost beyond tolerance. expected=${expected} ` +
            `actual=${actualSum} |delta|=${delta} tolerance=${tolerance} ` +
            `(= max(${COST_INVARIANT_TOLERANCE_PCT} × ${expected}, ` +
            `${COST_INVARIANT_TOLERANCE_FLOOR_USD})). Informational ` +
            `only; report continues to emit.`,
        });
      }
    }

    // ── Pricing-drift fallback (task 5.6, R3.4 + R7.5) ──────────
    // _computeV2Cost stamps a non-enumerable `_v2PricingDrift` flag
    // (and `_v2DriftKey`) on the cost object the moment any
    // assistant message in this session had an unmatched
    // (providerID, modelID) — either malformed/missing per-message
    // shape (design.md:770) or pricingTable.lookup returning null.
    // When that flag is set, the partial cost shape we computed
    // above is meaningless for downstream aggregation; design.md
    // line 581 mandates we replace it wholesale with the all-null
    // v2 fallback (`makeNullCostShape(session.cost)`) so the
    // ReportAssembler can blindly skip per-key accumulation when
    // `cost.X === null` (task 6.1) while still rolling
    // `cost.total` into the global total.
    //
    // Exactly ONE `pricing_table_drift` finding is emitted per
    // drift session, naming the session id and the first
    // unrecognized key encountered (the first-encounter capture
    // happens upstream in _computeV2Cost on line 1951-1953 /
    // 1967-1969). The detail string deliberately echoes the
    // "unrecognized providerID/modelID" wording from R3.4 + the
    // findings catalog entry at design.md:781 so an operator
    // reading the report can grep against either.
    //
    // Token-side BucketTotals fields are NOT touched here — the
    // task brief is explicit: "Continue populating token-side
    // fields (no change to TokenBuckets on drift)." That holds
    // by construction because the token-side computation
    // (uncachedSystemPrompt / history / toolOutputs above) runs
    // off the tokenizer's parts walk + session.tokens_input, not
    // off any pricing lookup.
    //
    // The fallback is gated on V2_COST_COMPUTE_ENABLED because
    // the v1 path emits the historical 6-key null cost shape with
    // no `_v2PricingDrift` marker at all, so the gate is
    // defensive rather than strictly required. Still, keeping the
    // gate consistent with 5.5's reconciliation gate above makes
    // the flag-removal cutover (after task 8.1) a single
    // simultaneous deletion.
    if (V2_COST_COMPUTE_ENABLED && cost._v2PricingDrift) {
      const driftKey = cost._v2DriftKey;
      findings.push({
        kind: 'pricing_table_drift',
        detail:
          `session ${session.id}: pricing table has no entry for ` +
          `unrecognized providerID/modelID "${driftKey}". ` +
          `All v2 per-bucket cost fields nullified for this ` +
          `session via makeNullCostShape(); cost.total ` +
          `preserved from session.cost. Other sessions in this ` +
          `run retain populated cost.`,
      });
      cost = makeNullCostShape(session.cost || 0);
    }

    // ── 5.7 cachedRead degraded-classifier / residual emit ──────
    // Two mutually-exclusive findings on the v2 cachedRead side:
    //
    //   - cached_read_classifier_degraded: fires when the
    //     TokenizerProvenance carried `markersDegraded: true`
    //     (Decision 6 trigger). _computeV2Cost already replaced
    //     the count-based apportionment with the
    //     proportional-from-uncached split; this emit announces
    //     the state and names the failed marker(s) for the
    //     operator's diagnostic.
    //
    //   - cached_read_classification_residual: fires when the
    //     count-based path ran cleanly but the
    //     `unclassifiedCached` residual swallowed more than 5%
    //     of the cachedRead total (design.md:584 / R4.AC5).
    //
    // The two are mutually exclusive — the degraded path replaces
    // (not augments) the residual emit, because on the degraded
    // path the residual concept does not apply (the apportionment
    // is derived from the uncached side, not from the classifier
    // counts that would otherwise carry the residual signal).
    //
    // Gates:
    //   - V2_COST_COMPUTE_ENABLED: 5.7 only runs on the v2 path.
    //   - !cost._v2PricingDrift: drift has already nullified the
    //     cost shape; the residual ratio is undefined and the
    //     degraded-classifier signal is dominated by the more
    //     severe drift state. The pricing_table_drift finding
    //     emitted above is the canonical signal for that session.
    if (V2_COST_COMPUTE_ENABLED && !cost._v2PricingDrift) {
      if (provenance.markersDegraded === true) {
        const failed = Array.isArray(provenance.failedMarkers)
          ? provenance.failedMarkers
          : [];
        findings.push({
          kind: 'cached_read_classifier_degraded',
          detail:
            `session ${session.id}: TokenizerSplitter content-shape ` +
            `markers fired unreliably for ${failed.length} of 5 ` +
            `cachedRead sub-bucket(s): [${failed.join(', ')}]. ` +
            `AttributionEngine fell back to the proportional-from-` +
            `uncached split (design.md Decision 6); ` +
            `agentsMdCached and mcpToolSchemasCached are 0; the ` +
            `other three named sub-buckets carry the ` +
            `systemPrompt:history:toolOutput ratio from the ` +
            `uncached side. R4.AC1 satisfied: all 5 named sub-` +
            `buckets present on cost.cachedReadBreakdown.`,
        });
      } else {
        // Count-based path — check the residual ratio against
        // the 5% threshold. T_cacheR===0 short-circuits the
        // ratio computation (division would yield NaN/Infinity;
        // NaN > 0.05 is false but the explicit guard documents
        // intent).
        const T_cacheR = session.tokens_cache_read || 0;
        if (
          T_cacheR > 0 &&
          cost.cachedReadBreakdown &&
          typeof cost.cachedReadBreakdown.unclassifiedCached === 'number' &&
          cost.cachedRead > 0
        ) {
          // The cost shape doesn't carry per-sub-bucket token
          // counts directly; reconstruct the residual token
          // count from its cost via the effective rate
          // (cost.cachedRead / T_cacheR), then ratio against
          // T_cacheR. This is the same formula task 5.3 uses
          // implicitly when computing the absorber.
          const effectiveRate = cost.cachedRead / T_cacheR;
          const unclassTokens =
            effectiveRate > 0
              ? cost.cachedReadBreakdown.unclassifiedCached / effectiveRate
              : 0;
          const residualRatio = unclassTokens / T_cacheR;
          if (residualRatio > 0.05) {
            findings.push({
              kind: 'cached_read_classification_residual',
              detail:
                `session ${session.id}: cachedRead classification ` +
                `residual is ${residualRatio.toFixed(4)} (` +
                `${(residualRatio * 100).toFixed(2)}% of ` +
                `session.tokens_cache_read=${T_cacheR}); ` +
                `exceeds the 5% threshold from design.md:584. ` +
                `unclassifiedCached sub-bucket absorbs the ` +
                `un-attributable portion; operator should review ` +
                `whether the TokenizerSplitter classifier needs ` +
                `updated markers for new opencode prompt-assembly ` +
                `content. Informational only; report continues to ` +
                `emit.`,
            });
          }
        }
      }
    }

    // ── 5.8 subagent_agent_attribution_drift emit ───────────────
    // For every descendant whose `session.agent IS NULL`,
    // AttributionEngine inspects the descendant's MESSAGE rows
    // looking for any message whose parsed `data.agent` is a
    // non-null string. If at least one drift message is found, emit
    // ONE `subagent_agent_attribution_drift` finding per descendant,
    // naming the descendant id and the MODAL (most-frequent)
    // observed `data.agent` value across that descendant's
    // messages. (design.md:587, tasks.md:187-194, R5.4.)
    //
    // Architectural placement: SubagentAggregator stays pure
    // session-row work; the cross-layer message inspection lives
    // here because AttributionEngine already reads message rows
    // for pricing lookup, and we widen those reads only by the
    // bounded number of null-agent descendants — typically 0 in
    // healthy sessions (an opencode session without missing
    // subagent attribution metadata produces an empty
    // nullAgentDescendantIds).
    //
    // Tie-break: ties on the modal value are broken by first
    // encountering insertion order. messagesOfSession orders by
    // `time_created ASC` and Map iteration preserves insertion
    // order, so the same input deterministically picks the
    // earliest-seen agent value among the tied counts.
    //
    // Gating:
    //   - V2_COST_COMPUTE_ENABLED: alongside every other v2 finding
    //     emit, the 5.8 finding is gated under the cost-compute
    //     flag so flag-OFF runs preserve v1's findings array
    //     contents byte-for-byte (R7.AC1, R7.AC4). The
    //     integration goldens stay stable until the cutover at
    //     task 8.1 refreshes them.
    //   - NOT gated on `_v2PricingDrift`: subagent attribution
    //     drift is independent of pricing-table outcomes (it's
    //     about who/what dispatched work, not what it cost), so
    //     the finding fires regardless of whether the cost shape
    //     was nullified upstream.
    //   - rollup.nullAgentDescendantIds may be undefined when
    //     callers wire a pre-5.2 mock aggregator that lacks the
    //     v2 rollup field; defensive Array.isArray check keeps
    //     the path harmless for those tests.
    if (
      V2_COST_COMPUTE_ENABLED &&
      Array.isArray(rollup.nullAgentDescendantIds)
    ) {
      for (const descendantId of rollup.nullAgentDescendantIds) {
        // Per-descendant agent histogram. Map insertion order
        // tracks first-seen position for the tie-break.
        const agentCounts = new Map();
        for (const dmsg of this._reader.messagesOfSession(descendantId)) {
          // Defensive JSON parsing — malformed data rows are
          // surfaced by other findings (schema_partial_data) and
          // simply skipped here so the drift check stays a
          // best-effort scan.
          let parsed = null;
          if (typeof dmsg.data === 'string') {
            try {
              parsed = JSON.parse(dmsg.data);
            } catch {
              parsed = null;
            }
          } else if (dmsg.data && typeof dmsg.data === 'object') {
            parsed = dmsg.data;
          }
          if (parsed == null) continue;
          const agentVal = parsed.agent;
          if (typeof agentVal !== 'string' || agentVal.length === 0) {
            // null / undefined / empty string / non-string —
            // not a drift signal; skip without contributing to
            // the histogram.
            continue;
          }
          agentCounts.set(agentVal, (agentCounts.get(agentVal) || 0) + 1);
        }
        if (agentCounts.size === 0) {
          // No message-level agent attribution observed for this
          // descendant — no drift to report; the null-agent
          // session.agent is the only known signal and
          // SubagentAggregator's `(unattributed-no-agent-column)`
          // residual bucket already accounts for the tokens.
          continue;
        }
        // Pick the modal (most-frequent) value. Map iteration
        // order preserves insertion order, so first-encountered
        // wins ties — deterministic given messagesOfSession's
        // `time_created ASC` ordering.
        let modalVal = null;
        let modalCount = -1;
        for (const [val, count] of agentCounts) {
          if (count > modalCount) {
            modalVal = val;
            modalCount = count;
          }
        }
        findings.push({
          kind: 'subagent_agent_attribution_drift',
          detail:
            `subagent rollup: descendant session ${descendantId} has ` +
            `session.agent IS NULL but at least one message carries a ` +
            `non-null message.data.agent. Modal observed value: ` +
            `"${modalVal}" (occurred ${modalCount}× across ` +
            `${agentCounts.size} distinct agent value(s)). ` +
            `Recoverable attribution gap — operator can fold this ` +
            `descendant's tokens under "${modalVal}" with the ` +
            `per-message data.agent as authoritative signal.`,
        });
      }
    }

    return {
      sessionId: session.id,
      directory: session.directory,
      agent: session.agent == null ? null : session.agent,
      model: session.model == null ? null : session.model,
      timeCreated: session.time_created,
      timeUpdated: session.time_updated,
      tokens: {
        cachedRead: session.tokens_cache_read || 0,
        cachedWrite: session.tokens_cache_write || 0,
        uncachedSystemPrompt,
        history,
        toolOutputs,
        output: session.tokens_output || 0,
        reasoning: session.tokens_reasoning || 0,
        subagentDispatch,
      },
      cost,
      findings,
    };
  }

  /**
   * Task 5.2 — per-message v2 cost compute.
   *
   * Walks the session's messages in chronological order (the
   * Reader's `messagesOfSession` already orders by `time_created
   * ASC`), filters to assistant messages, parses `message.data`
   * JSON, extracts `(providerID, modelID)` and per-message token
   * counts, and accumulates per-bucket dollar contributions for
   * the nine v2 flat cost fields:
   *
   *   cachedRead, cachedWrite, uncachedInput, output, reasoning
   *   subagentDispatch, uncachedSystemPrompt, history, toolOutputs
   *
   * The uncached sub-bucket trio is apportioned from the
   * accumulated `uncachedInput` total using the same Flow 2
   * (P_sys : P_hist : P_tool) ratio the token side already uses,
   * with `toolOutputs` absorbing rounding (so the sum invariant
   * `uncachedSystemPrompt + history + toolOutputs === uncachedInput`
   * holds exactly on the matched path). `subagentDispatch` is the
   * sum of `rollup.byAgent[*].cost` — which already incorporates
   * the descendants' authoritative `session.cost` (task 4.1) — so
   * AttributionEngine never recomputes per-agent costs from
   * per-descendant rates.
   *
   * Rate convention: every `PricingTable.Rates` field is dollars
   * per million tokens, so per-message cost is
   * `tokens × ratePerM / 1e6`.
   *
   * Drift handling (the actual cost-shape replacement lives in
   * task 5.6's boundary): if any assistant message is missing
   * `providerID`/`modelID`, or if `pricingTable.lookup` returns
   * `null` for any matched call, we mark the session via
   * `cost._v2PricingDrift = true` and stop accumulating further
   * contributions for the unmatched message but still return the
   * partial cost shape. Task 5.6 reads the flag, replaces the
   * cost shape with `makeNullCostShape(session.cost)`, and emits
   * the `pricing_table_drift` finding. The marker field is
   * non-enumerable so it cannot leak into JSON serialization at
   * the report layer; 5.6 strips it before returning anyway.
   *
    * The 5.8 container (`subagentDispatchByAgent`) is still
     * stubbed as `null` here — its populated value lands in the
     * named task. Including the key at this boundary keeps the v2
     * cost-shape contract stable so downstream consumers
     * (ReportAssembler 6.x, ReportSerializer 7.x) can write against
     * the final shape without conditioning on which apportionment
     * task has shipped. (`cachedReadBreakdown` is populated below
     * by task 5.3's count-based apportionment; `toolOutputsByTool`
     * is populated below by task 5.4's per-tool partition
     * apportionment; task 5.7 will add a `markersDegraded` branch
     * that selects an alternate proportional-from-uncached
     * apportionment formula for the cachedRead side.)
     *
     * @param {object} session session row from SqliteReader.
     * @param {Map<string, object>} messages role-keyed messages map
     *   already materialized by the caller (avoids a second
     *   iteration of the lazy reader iterable).
     * @param {object} rollup return value of
     *   `SubagentAggregator.rollup(session.id)` — used for the
     *   `byAgent` per-agent cost dollars and nothing else here.
     * @param {{P_sys: number, P_hist: number, P_tool: number,
     *          P_sum: number,
     *          cachedReadBreakdown: object,
     *          byTool: ReadonlyMap<string, {cached: number, uncached: number}>}} provenance
     *   the proportional-split components the caller used for the
     *   token-side uncached sub-buckets (so the cost-side sub-bucket
     *   split matches the token-side split exactly), plus the
     *   classifier-derived `cachedReadBreakdown` counts (one entry
     *   per CACHED_READ_SUB_BUCKET_KEYS key) used by task 5.3 to
     *   apportion `session.tokens_cache_read` across the six
     *   cachedRead sub-buckets, plus the per-tool `byTool` weight
     *   Map (Approach C: cached === uncached per tool part) used by
     *   task 5.4 to apportion `cost.toolOutputs` and
     *   `cost.cachedReadBreakdown.accumulatedToolOutputsCached`
     *   across per-tool entries independently.
     * @returns {object} CostBuckets-shaped object.
     */
  _computeV2Cost(session, messages, rollup, provenance) {
    const out = {
      total: session.cost || 0,
      cachedRead: 0,
      cachedWrite: 0,
      uncachedInput: 0,
      output: 0,
      reasoning: 0,
      subagentDispatch: 0,
      uncachedSystemPrompt: 0,
      history: 0,
      toolOutputs: 0,
      // Defensive defaults for the three v2 container fields.
      // `cachedReadBreakdown` (5.3), `subagentDispatchByAgent`
      // (5.11), and `toolOutputsByTool` (5.4) are all replaced by
      // the apportionment / mapping blocks at the bottom of this
      // method when the corresponding source data is present. The
      // `null` defaults survive only when:
      //   - the caller did not pass a `rollup` or it is missing
      //     `byAgent` (legacy / pre-v2 caller — defensive only;
      //     the v2 main path always passes a populated rollup), or
      //   - `provenance.cachedReadBreakdown` is missing (5.3's
      //     defensive guard), or
      //   - `provenance.byTool` is not a Map (5.4's defensive guard).
      // All three paths produce partial values on drift; task 5.6's
      // makeNullCostShape() override nullifies the entire shape
      // (each container field set back to null, distinct from `{}`)
      // when pricing-drift is detected — `{}` means "decomposed but
      // empty" whereas `null` means "not computable due to drift".
      cachedReadBreakdown: null,
      subagentDispatchByAgent: null,
      toolOutputsByTool: null,
    };

    let pricingDrift = false;
    let driftKey = null;

    // Walk messages in chronological order. Map iteration order
    // preserves insertion order, and the caller built the Map by
    // iterating `messagesOfSession` which is already
    // `ORDER BY time_created ASC`. We re-sort defensively in case
    // a future caller injects a Map built from a different source.
    const chronological = [...messages.values()].sort(
      (a, b) => (a.time_created || 0) - (b.time_created || 0),
    );

    for (const msg of chronological) {
      // Only assistant messages carry pricing-relevant token
      // counts; user/system/tool messages either have no tokens
      // attributed in opencode's per-message accounting or
      // intentionally roll into the next assistant turn's totals.
      // The Reader's wrapper already pre-parses `role`; fall back
      // to inspecting raw data for defensiveness.
      let role = msg.role;
      if (role == null && typeof msg.data === 'string') {
        try {
          const reparsed = JSON.parse(msg.data);
          if (reparsed && typeof reparsed.role === 'string') {
            role = reparsed.role;
          }
        } catch {
          // Malformed JSON → skip the message (not a drift trigger
          // because malformed message rows surface as
          // `schema_partial_data` from the parts walk elsewhere).
          continue;
        }
      }
      if (role !== 'assistant') continue;

      let parsed = null;
      if (typeof msg.data === 'string') {
        try {
          parsed = JSON.parse(msg.data);
        } catch {
          // Malformed assistant message data → fall through to
          // the missing-providerID branch, which marks drift.
          parsed = null;
        }
      } else if (msg.data && typeof msg.data === 'object') {
        // Defensive: some test harnesses may pass pre-parsed data.
        parsed = msg.data;
      }

      const providerID = parsed == null ? null : parsed.providerID;
      const modelID = parsed == null ? null : parsed.modelID;
      if (typeof providerID !== 'string' || typeof modelID !== 'string') {
        // design.md:770 — per-message data-shape failures are
        // treated as pricing drift (not a throw). Mark and move on
        // to the next message; we still want to drain the rest of
        // the iterator so the partial cost shape reflects what we
        // *could* compute (5.6 overwrites this with the null
        // shape regardless).
        pricingDrift = true;
        if (driftKey === null) {
          driftKey = providerID + '/' + modelID;
        }
        continue;
      }

      const rates =
        this._pricingTable == null
          ? null
          : this._pricingTable.lookup(providerID, modelID);
      if (rates == null) {
        // pricingTable.lookup returned null OR no pricing table
        // was wired at all — both are drift from this engine's
        // perspective; 5.6 emits a single `pricing_table_drift`
        // finding per session naming the first unmatched key.
        pricingDrift = true;
        if (driftKey === null) {
          driftKey = providerID + '/' + modelID;
        }
        continue;
      }

      // Per-message token counts. Missing fields substitute to 0
      // so a partial message.data shape contributes the parts it
      // does have without forcing drift; opencode's own
      // accounting also treats missing fields as zero.
      const tokens = (parsed && parsed.tokens) || {};
      const cache = tokens.cache || {};
      const tIn = typeof tokens.input === 'number' ? tokens.input : 0;
      const tOut = typeof tokens.output === 'number' ? tokens.output : 0;
      const tReason =
        typeof tokens.reasoning === 'number' ? tokens.reasoning : 0;
      const tCacheR = typeof cache.read === 'number' ? cache.read : 0;
      const tCacheW = typeof cache.write === 'number' ? cache.write : 0;

      // Rate convention: ratePerM is USD per million tokens.
      out.cachedRead += (tCacheR * rates.cacheReadPerM) / 1_000_000;
      out.cachedWrite += (tCacheW * rates.cacheWritePerM) / 1_000_000;
      out.uncachedInput += (tIn * rates.inputPerM) / 1_000_000;
      out.output += (tOut * rates.outputPerM) / 1_000_000;
      out.reasoning += (tReason * rates.reasoningPerM) / 1_000_000;
    }

    // ── Per-agent subagent dispatch cost (flat + decomposed) ────
    // design.md:586 — byAgent[*].cost already incorporates the
    // descendants' authoritative `session.cost`; no per-rate
    // recomputation here. The sum equals `rollup.totals.cost`
    // (SubagentAggregator's sum invariant), which we could read
    // directly — but iterating byAgent matches the boundary
    // documented in the 5.2 task brief and surfaces an empty
    // `byAgent` case (no descendants) cleanly as 0 / `{}`.
    //
    // Task 5.11 (corrective for 5.2's deferred 5.8-boundary stub):
    // the same iteration also populates `subagentDispatchByAgent`
    // as a `Readonly<Record<string, number>>` per design.md:620,
    // matching the consumer shape `mergeByAgentInto` expects at
    // ReportAssembler line ~3292 (per-agent dollar values, NOT the
    // full {tokensTotal, cost, childCount} record). Empty Map →
    // `{}` (decomposed-but-empty) — distinct from `null` which the
    // drift fallback (`makeNullCostShape`) uses to signal
    // "not computable due to pricing drift". When `rollup.byAgent`
    // is missing entirely (legacy callers), the `null` default
    // assigned in the `out` initializer survives — defensive only;
    // the v2 main path always passes a populated rollup.
    if (rollup && rollup.byAgent && typeof rollup.byAgent.entries === 'function') {
      const dispatchByAgent = {};
      for (const [agent, bucket] of rollup.byAgent.entries()) {
        const c = bucket && typeof bucket.cost === 'number' ? bucket.cost : 0;
        out.subagentDispatch += c;
        dispatchByAgent[agent] = c;
      }
      // Freeze to honor the `Readonly<Record<string, number>>`
      // contract at design.md:620. Per-key numeric values are
      // immutable already; freezing the outer object catches
      // accidental mutations from downstream callers in strict
      // mode (this module uses 'use strict').
      out.subagentDispatchByAgent = Object.freeze(dispatchByAgent);
    }

    // ── Uncached sub-bucket apportionment (Flow 2 mirror) ────────
    // Same proportional split the token side uses, applied to the
    // accumulated `uncachedInput` dollars. Last bucket absorbs
    // rounding so `uncachedSystemPrompt + history + toolOutputs`
    // is exactly equal to `uncachedInput` (no floating-point drift
    // even at sub-cent scales). When P_sum == 0 (unclassifiable
    // input degenerate branch) we collapse all three to 0, which
    // is the same behaviour the token side already takes; the
    // unclassifiable_input finding is emitted by the caller.
    if (provenance.P_sum > 0) {
      const usp =
        (out.uncachedInput * provenance.P_sys) / provenance.P_sum;
      const hist =
        (out.uncachedInput * provenance.P_hist) / provenance.P_sum;
      // toolOutputs absorbs the FP residual so the sum invariant
      // holds exactly. We compute it by subtraction rather than
      // by multiplication-then-rounding so any sub-ulp difference
      // ends up in toolOutputs and never propagates upward.
      out.uncachedSystemPrompt = usp;
      out.history = hist;
      out.toolOutputs = out.uncachedInput - usp - hist;
    } else {
      out.uncachedSystemPrompt = 0;
      out.history = 0;
      out.toolOutputs = 0;
    }

    // ── cachedRead sub-bucket apportionment (Flow 2 mirror) ──────
    // Task 5.3 / R4.AC1, R4.AC2 / design.md:584.
    //
    // Apportion `session.tokens_cache_read` across the 6
    // CACHED_READ_SUB_BUCKET_KEYS using
    // `provenance.cachedReadBreakdown` counts as weights, with the
    // last sub-bucket (`unclassifiedCached`) absorbing rounding so
    // BOTH invariants hold exactly:
    //
    //   sum(tokens per sub-bucket) === session.tokens_cache_read   (exact)
    //   sum(cost.cachedReadBreakdown.*) === cost.cachedRead       (ULP)
    //
    // Each non-absorber sub-bucket's cost is computed as
    // `subBucketTokens × effectiveRate`, where the effective per-
    // token rate is `out.cachedRead / T_cacheR` — a weighted
    // average across messages when model identity varies, identical
    // to `rates.cacheReadPerM / 1e6` on the single-model happy
    // path. Deriving the rate this way (rather than re-walking
    // messages) makes the cost-sum invariant trivially exact:
    // `sum(tokens × rate) = rate × sum(tokens) = rate × T_cacheR =
    // out.cachedRead` (within ULP). For tightest possible
    // adherence, `unclassifiedCached`'s cost is explicitly
    // computed by subtraction so any FP rounding the per-bucket
    // multiplications introduced lands in the residual rather than
    // propagating to the parent total.
    //
    // Two degenerate cases collapse every sub-bucket to 0:
    //   - T_cacheR === 0           → nothing to apportion
    //   - breakdownSum === 0       → ratio undefined; nothing to
    //                                weight against. (Task 5.7's
    //                                markersDegraded path will
    //                                re-distribute via the uncached
    //                                ratios when this state is
    //                                observed in production; 5.3
    //                                stays out of its way.)
    //
    // Defensive sanity-check: the absorber MUST be the last entry
    // of CACHED_READ_SUB_BUCKET_KEYS (currently `unclassifiedCached`).
    // The constant is `Object.freeze`'d above but a future edit
    // could reorder it; the check fires at the apportionment site
    // rather than letting the absorber silently shift.
    const T_cacheR = session.tokens_cache_read || 0;
    const crb = provenance.cachedReadBreakdown || {};
    const lastKey =
      CACHED_READ_SUB_BUCKET_KEYS[CACHED_READ_SUB_BUCKET_KEYS.length - 1];
    if (lastKey !== 'unclassifiedCached') {
      throw new Error(
        `AttributionEngine INVARIANT: expected CACHED_READ_SUB_BUCKET_KEYS ` +
          `to end with 'unclassifiedCached' (the absorber per design.md:584); ` +
          `got '${lastKey}'. Reordering this constant breaks the ` +
          `cachedReadBreakdown apportionment.`,
      );
    }
    const cachedReadBreakdownCost = {};
    if (provenance.markersDegraded === true) {
      // ── Degraded path (task 5.7, design.md Decision 6) ────────
      // The classifier's content-shape markers fired unreliably
      // (per task 1.1's gate result: systemPrompt / agentsMd /
      // mcpToolSchemas are constructed per-turn at request time
      // and never persist a recognizable marker into the parts
      // table). The count-based apportionment from 5.3 above is
      // structurally wrong for those three sub-buckets; replace
      // with the proportional-from-uncached split:
      //
      //   systemPromptCached            ∝ provenance.P_sys
      //   accumulatedHistoryCached      ∝ provenance.P_hist
      //   accumulatedToolOutputsCached  ∝ provenance.P_tool
      //   agentsMdCached                = 0   (design.md:584)
      //   mcpToolSchemasCached          = 0   (design.md:584)
      //   unclassifiedCached            absorbs token rounding
      //
      // Costs use the same effective rate the count-based path
      // uses (cost.cachedRead / T_cacheR), and the absorber is
      // computed by subtraction so the cost-sum invariant stays
      // ULP-tight regardless of the per-bucket multiplications.
      //
      // R4.AC1 is satisfied: all five named sub-buckets remain
      // present on the cost shape, with agentsMdCached /
      // mcpToolSchemasCached explicitly zero rather than absent.
      //
      // Degenerate intersections:
      //   - T_cacheR === 0      → every sub-bucket is 0 (vacuous).
      //   - P_sum === 0         → the proportional ratios are
      //                           undefined; collapse the five
      //                           named sub-buckets to 0 (the
      //                           absorber holds the full T_cacheR
      //                           on the token side, the full
      //                           cost.cachedRead on the cost
      //                           side via subtraction).
      const P_sum_local = provenance.P_sum || 0;
      if (T_cacheR === 0 || P_sum_local === 0) {
        for (const k of CACHED_READ_SUB_BUCKET_KEYS) {
          cachedReadBreakdownCost[k] = 0;
        }
        if (T_cacheR > 0 && out.cachedRead !== 0) {
          // P_sum===0 with real cachedRead: the absorber takes
          // the entire cost via subtraction. Tokens-side analog
          // is implicit (T_cacheR - 0 = T_cacheR on the absorber).
          cachedReadBreakdownCost[lastKey] = out.cachedRead;
        }
      } else {
        const effectiveRate = out.cachedRead / T_cacheR;
        // Map each named sub-bucket to its uncached-side weight.
        // agentsMdCached and mcpToolSchemasCached are NOT in this
        // table — they are explicitly zero per design.md Decision 6.
        const degradedWeights = {
          systemPromptCached: provenance.P_sys || 0,
          accumulatedHistoryCached: provenance.P_hist || 0,
          accumulatedToolOutputsCached: provenance.P_tool || 0,
        };
        let costApportioned = 0;
        // Iterate the canonical key order so the absorber lands on
        // the same entry (`unclassifiedCached`) regardless of the
        // weight-table iteration order.
        for (let i = 0; i < CACHED_READ_SUB_BUCKET_KEYS.length - 1; i++) {
          const k = CACHED_READ_SUB_BUCKET_KEYS[i];
          let subCost;
          if (k === 'agentsMdCached' || k === 'mcpToolSchemasCached') {
            subCost = 0;
          } else {
            const w = degradedWeights[k] || 0;
            const tokens = Math.round((T_cacheR * w) / P_sum_local);
            subCost = tokens * effectiveRate;
          }
          costApportioned += subCost;
          cachedReadBreakdownCost[k] = subCost;
        }
        cachedReadBreakdownCost[lastKey] = out.cachedRead - costApportioned;
      }
    } else {
      // ── Count-based path (task 5.3, unchanged) ────────────────
      const breakdownSum = CACHED_READ_SUB_BUCKET_KEYS.reduce(
        (acc, k) => acc + (typeof crb[k] === 'number' ? crb[k] : 0),
        0,
      );
      if (T_cacheR === 0 || breakdownSum === 0) {
        // Degenerate: nothing to apportion. Every sub-bucket is 0.
        for (const k of CACHED_READ_SUB_BUCKET_KEYS) {
          cachedReadBreakdownCost[k] = 0;
        }
      } else {
        const effectiveRate = out.cachedRead / T_cacheR;
        let tokensApportioned = 0;
        let costApportioned = 0;
        // Apportion the first N-1 sub-buckets via the round-multiply
        // formula. The absorber takes whatever's left.
        for (let i = 0; i < CACHED_READ_SUB_BUCKET_KEYS.length - 1; i++) {
          const k = CACHED_READ_SUB_BUCKET_KEYS[i];
          const count = typeof crb[k] === 'number' ? crb[k] : 0;
          const tokens = Math.round((T_cacheR * count) / breakdownSum);
          tokensApportioned += tokens;
          const subCost = tokens * effectiveRate;
          costApportioned += subCost;
          cachedReadBreakdownCost[k] = subCost;
        }
        // Absorber: tokens = T - sum(apportioned), cost = parent total
        // - sum(apportioned cost). The cost-side subtraction (rather
        // than a fresh tokens × rate multiplication) is what makes
        // the cost-sum invariant tight to ULP regardless of how the
        // per-bucket multiplications rounded.
        void tokensApportioned; // token-side absorption is implicit
        // (the token count is reconstructible as cost/rate in tests
        // and downstream; the cost shape doesn't carry it directly).
        cachedReadBreakdownCost[lastKey] = out.cachedRead - costApportioned;
      }
    }
    out.cachedReadBreakdown = cachedReadBreakdownCost;

    // ── Per-tool toolOutputs sub-bucket apportionment ────────────
    // Task 5.4 / R6.2, R6.3 / design.md:585.
    //
    // Apportion the two parent totals — `cost.toolOutputs` (the
    // uncached share, computed by the Flow-2 mirror block above)
    // and `cost.cachedReadBreakdown.accumulatedToolOutputsCached`
    // (the cached share, computed by task 5.3's cachedRead
    // sub-bucket apportionment immediately above) — across the
    // per-tool token weights in `provenance.byTool`. Each tool's
    // {cached, uncached} dollar partition is computed
    // independently using the respective parent total and the
    // matching weight side, with the LAST iterated entry
    // absorbing FP residuals so the sum invariants:
    //
    //   sum(toolOutputsByTool[*].uncached) === cost.toolOutputs                                 (ULP)
    //   sum(toolOutputsByTool[*].cached)   === cost.cachedReadBreakdown.accumulatedToolOutputsCached (ULP)
    //
    // hold exactly. The absorber computation by SUBTRACTION rather
    // than by a fresh weight×ratio multiplication is what makes
    // both sums ULP-tight regardless of how the per-entry
    // multiplications rounded — the same pattern task 5.3 uses
    // for the cachedRead sub-bucket cost-side residual.
    //
    // Map iteration order is the order TokenizerSplitter inserted
    // tool names, which mirrors the chronological order tool parts
    // appeared in `partsOfSession` (ORDER BY time_created ASC). The
    // same ordering selects the absorber on both partitions so the
    // cached and uncached invariants close on the same entry.
    //
    // Per design.md ReportAssembler Implementation Notes (line 695),
    // the Map → plain Object conversion happens at the
    // ReportAssembler boundary (task 6.2); we emit a Map here and
    // freeze each entry to match TokenizerSplitter's freeze pattern
    // (lines 1391-1393) so a downstream consumer that does
    // `cost.toolOutputsByTool.get(name).cached++` for accumulator
    // bookkeeping cannot corrupt the per-entry partitions.
    //
    // Degenerate cases:
    //   - empty byTool          → empty Map (no per-tool weights).
    //   - sumCached === 0       → every cached entry is 0
    //                             (the cached parent total may
    //                             still be > 0, in which case it
    //                             is unattributable — task 5.7's
    //                             markersDegraded path owns the
    //                             proportional-from-uncached
    //                             fallback when this state is
    //                             observed; 5.4 stays out of its
    //                             way).
    //   - sumUncached === 0     → every uncached entry is 0.
    //   - parentCached === 0    → every cached entry is 0 naturally
    //                             (multiplication × 0); the
    //                             absorber's subtraction also
    //                             yields 0.
    //   - parentUncached === 0  → ditto on the uncached side.
    const byToolIn =
      provenance && provenance.byTool instanceof Map
        ? provenance.byTool
        : new Map();
    const toolOutputsByTool = new Map();
    if (byToolIn.size > 0) {
      const parentUncached = out.toolOutputs;
      const parentCached =
        typeof cachedReadBreakdownCost.accumulatedToolOutputsCached === 'number'
          ? cachedReadBreakdownCost.accumulatedToolOutputsCached
          : 0;
      let sumCached = 0;
      let sumUncached = 0;
      for (const entry of byToolIn.values()) {
        sumCached +=
          entry && typeof entry.cached === 'number' ? entry.cached : 0;
        sumUncached +=
          entry && typeof entry.uncached === 'number' ? entry.uncached : 0;
      }
      const names = [...byToolIn.keys()];
      const lastIndex = names.length - 1;
      let cachedApportioned = 0;
      let uncachedApportioned = 0;
      for (let i = 0; i <= lastIndex; i++) {
        const name = names[i];
        const entry = byToolIn.get(name);
        const wCached =
          entry && typeof entry.cached === 'number' ? entry.cached : 0;
        const wUncached =
          entry && typeof entry.uncached === 'number' ? entry.uncached : 0;
        let cachedCost;
        let uncachedCost;
        if (i < lastIndex) {
          cachedCost =
            sumCached > 0 ? (parentCached * wCached) / sumCached : 0;
          uncachedCost =
            sumUncached > 0 ? (parentUncached * wUncached) / sumUncached : 0;
          cachedApportioned += cachedCost;
          uncachedApportioned += uncachedCost;
        } else {
          // Absorber: residual within each partition independently.
          // When the weight-sum on that side is 0, parent dollars
          // are unattributable — collapse the entry to 0 rather
          // than letting the residual swallow the entire parent
          // total (the latter would corrupt the per-tool
          // semantics; 5.7's degraded path owns the re-distribution).
          cachedCost = sumCached > 0 ? parentCached - cachedApportioned : 0;
          uncachedCost =
            sumUncached > 0 ? parentUncached - uncachedApportioned : 0;
        }
        toolOutputsByTool.set(
          name,
          Object.freeze({ cached: cachedCost, uncached: uncachedCost }),
        );
      }
    }
    out.toolOutputsByTool = toolOutputsByTool;

    if (pricingDrift) {
      // Non-enumerable internal marker for task 5.6 to read. The
      // non-enumerable flag prevents accidental JSON.stringify
      // exposure if 5.6 were to forget to strip it.
      Object.defineProperty(out, '_v2PricingDrift', {
        value: true,
        enumerable: false,
        writable: true,
        configurable: true,
      });
      Object.defineProperty(out, '_v2DriftKey', {
        value: driftKey,
        enumerable: false,
        writable: true,
        configurable: true,
      });
    }

    return out;
  }
}

/* ------------------------------------------------------------------ *
 * FileWriter
 *
 * Persists rendered Markdown + JSON report payloads to disk. Default
 * destination is
 * `${XDG_STATE_HOME ?? "$HOME/.local/state"}/opencode-cost-diagnosis/reports/<iso8601>.{md,json}`
 * with file mode 0600 (R4.AC4) and XDG-scoped placement (R4.AC5).
 * After each successful default-path write, the writer prunes the
 * reports/ directory back to the last 10 files per extension, sorted
 * by mtime descending. Mirrors `scripts/memory-sync.nix:437-449`'s
 * last-N retention contract (the task brief cites lines 467-489;
 * that range is the print_operator_summary helper that immediately
 * follows prune_logs in the same file — the prune_logs function
 * proper lives at 437-449. Behavioural parity holds either way).
 *
 * The `--output <path>` override (consumed by the CLI in task 5.1,
 * accepted here as `outputOverride`) flips the writer into
 * single-file mode: exactly one file is written at the operator's
 * named path, the format is inferred from the path's extension
 * (.md → markdown only, .json → JSON only, anything else throws),
 * and pruning is skipped entirely. The default reports/ dir is not
 * created.
 *
 * I/O error handling (R6.AC5): non-ENOENT errno on write surfaces
 * as a thrown Error carrying `.path`, `.operation`, and the
 * underlying `.code` so the CLI Entry (task 5.3) can map to exit
 * code 4 and assemble the stderr trailer from named fields rather
 * than parsing the message text. ENOENT-on-write is impossible by
 * construction here — we mkdir the parent recursively right before
 * opening — so it is not specially handled.
 *
 * Mode-0600 guarantee: process.umask(0o077) is set BEFORE any
 * fs.writeFileSync call and the prior umask is restored in a
 * finally block so a thrown write doesn't leak the diagnostic's
 * umask into the rest of the CLI's lifetime. fs.writeFileSync
 * defaults `mode` to 0o666, which the active umask masks down to
 * 0o600 — same trick memory-sync.nix and other ops-grade scripts
 * in this repo use.
 *
 * Implementation notes for the cycle-of-construction:
 *
 *   - The constructor accepts a `stateDir` override so unit tests
 *     never pollute the operator's real $XDG_STATE_HOME. When
 *     `stateDir` is absent, the writer consults `XDG_STATE_HOME`
 *     and falls back to `${HOME}/.local/state` per the XDG basedir
 *     spec — same default chain `scripts/memory-sync.nix` uses.
 *   - `retentionCount` is exposed for the same reason: the
 *     integration tests in 6.2 can pick a small cap to exercise
 *     pruning without seeding 10+ files. Default is 10 (R4.AC5 +
 *     memory-sync parity).
 *   - File names use a filename-safe ISO 8601 form (`:` → `-`) so
 *     macOS HFS+, FAT-derived filesystems, and Windows tooling
 *     don't choke. The replacement is global (`replace(/:/g, '-')`)
 *     because Date.toISOString() emits two colons per timestamp
 *     (`HH:MM:SS`).
 *
 * Currently unused by main(); wired in by task 5.3.
 * ------------------------------------------------------------------ */

class FileWriterError extends Error {
  constructor(message, { path: failedPath, operation, code, cause }) {
    super(message);
    this.name = 'FileWriterError';
    this.path = failedPath;
    this.operation = operation;
    // Preserve the underlying errno so the CLI can distinguish
    // EACCES from ENOSPC etc. in the stderr trailer (R6.AC5).
    this.code = code;
    if (cause !== undefined) this.cause = cause;
  }
}

class FileWriter {
  /**
   * @param {{
   *   stateDir?: string,           // overrides XDG_STATE_HOME for tests
   *   outputOverride?: string,     // single-file mode; skip pruning
   *   retentionCount?: number,     // default 10 per extension
   * }} [options]
   */
  constructor(options) {
    const opts = options || {};
    this._stateDirOverride = opts.stateDir || null;
    this._outputOverride = opts.outputOverride || null;
    // Guard against absurd or invalid retention values. Negative
    // or non-integer caps would either delete every report on the
    // first run (cap=0) or throw mid-prune; reject up front so the
    // error surfaces in the constructor, not in a later write.
    if (opts.retentionCount !== undefined) {
      if (
        !Number.isInteger(opts.retentionCount) ||
        opts.retentionCount < 1
      ) {
        throw new Error(
          `FileWriter: retentionCount must be a positive integer; got ${opts.retentionCount}`,
        );
      }
      this._retentionCount = opts.retentionCount;
    } else {
      this._retentionCount = 10;
    }
  }

  /**
   * Resolve the effective state dir. Order of precedence:
   *   1. Constructor `stateDir` option (tests use this).
   *   2. `XDG_STATE_HOME` env var.
   *   3. `${HOME}/.local/state` (XDG basedir default).
   */
  _resolveStateDir() {
    if (this._stateDirOverride) return this._stateDirOverride;
    if (process.env.XDG_STATE_HOME) return process.env.XDG_STATE_HOME;
    return path.join(os.homedir(), '.local', 'state');
  }

  /**
   * Filename-safe ISO 8601 for the given Date. Date.toISOString()
   * produces e.g. `2026-05-17T14:30:22.123Z`; we globally replace
   * `:` with `-` so the result is safe on every filesystem we
   * support.
   */
  _filenameStem(date) {
    return date.toISOString().replace(/:/g, '-');
  }

  /**
   * Write Markdown + JSON to disk. Returns the paths written.
   * Either field of the return may be `null` when the override
   * causes us to write only one of the two formats.
   *
   * @param {{ markdown: string, json: string, generatedAt: Date }} payload
   * @returns {{ mdPath: string|null, jsonPath: string|null }}
   */
  write(payload) {
    if (this._outputOverride) {
      return this._writeOverride(payload);
    }
    return this._writeDefault(payload);
  }

  // ── Default path ─────────────────────────────────────────────
  // XDG-scoped layout + last-N prune. Always writes BOTH formats.
  _writeDefault(payload) {
    const stateDir = this._resolveStateDir();
    const reportsDir = path.join(stateDir, 'opencode-cost-diagnosis', 'reports');
    // recursive: true is the simplest way to satisfy "create
    // parent dirs"; mkdirSync swallows EEXIST when recursive is
    // set, so re-runs against an existing reports/ dir are
    // idempotent.
    try {
      fs.mkdirSync(reportsDir, { recursive: true });
    } catch (e) {
      throw new FileWriterError(
        `FileWriter: failed to create reports directory at ${reportsDir}: ${e.message}`,
        { path: reportsDir, operation: 'mkdir', code: e.code, cause: e },
      );
    }

    const stem = this._filenameStem(payload.generatedAt);
    const mdPath = path.join(reportsDir, `${stem}.md`);
    const jsonPath = path.join(reportsDir, `${stem}.json`);

    this._withUmask(0o077, () => {
      this._safeWrite(mdPath, payload.markdown);
      this._safeWrite(jsonPath, payload.json);
    });

    this._prune(reportsDir);

    return { mdPath, jsonPath };
  }

  // ── Override path ────────────────────────────────────────────
  // Single named file, format inferred from extension, no
  // pruning. The override path's parent dir is created
  // recursively so an operator can hand us a fresh `/tmp/foo.json`
  // without pre-`mkdir -p`'ing the dir themselves.
  _writeOverride(payload) {
    const override = this._outputOverride;
    const ext = path.extname(override).toLowerCase();
    if (ext !== '.md' && ext !== '.json') {
      throw new Error(
        `FileWriter: unsupported --output extension "${ext || '<none>'}" ` +
          `for path ${override}; supported extensions are .md and .json`,
      );
    }

    const parent = path.dirname(override);
    try {
      fs.mkdirSync(parent, { recursive: true });
    } catch (e) {
      throw new FileWriterError(
        `FileWriter: failed to create override parent directory at ${parent}: ${e.message}`,
        { path: parent, operation: 'mkdir', code: e.code, cause: e },
      );
    }

    let mdPath = null;
    let jsonPath = null;
    this._withUmask(0o077, () => {
      if (ext === '.md') {
        this._safeWrite(override, payload.markdown);
        mdPath = override;
      } else {
        this._safeWrite(override, payload.json);
        jsonPath = override;
      }
    });
    // No prune under override per task brief / design lines 256-257.
    return { mdPath, jsonPath };
  }

  // ── umask scope guard ────────────────────────────────────────
  // process.umask is global to the process; we set it to 0o077
  // before opening any report file (so writeFileSync's default
  // 0o666 mode masks down to 0o600) and restore the prior value
  // in a finally block so a thrown write doesn't leave the
  // operator's umask altered for the rest of the CLI's lifetime.
  _withUmask(mask, fn) {
    const prior = process.umask(mask);
    try {
      fn();
    } finally {
      process.umask(prior);
    }
  }

  // ── Safe write ───────────────────────────────────────────────
  // Wraps fs.writeFileSync to convert any errno on write into a
  // FileWriterError carrying .path + .operation so the CLI can
  // map to exit code 4 (R6.AC5). ENOENT on write is impossible
  // by construction (mkdir-recursive ran first) so it is not
  // specially distinguished; the spec only requires non-ENOENT
  // to propagate, which is the default behaviour here.
  _safeWrite(p, content) {
    try {
      fs.writeFileSync(p, content);
    } catch (e) {
      throw new FileWriterError(
        `FileWriter: failed to write ${p}: ${e.message}`,
        { path: p, operation: 'write', code: e.code, cause: e },
      );
    }
  }

  // ── Pruner ───────────────────────────────────────────────────
  // Per-extension last-N retention. Reads the directory, splits
  // by extension, sorts by mtime descending, keeps the first
  // `retentionCount`, unlinks the tail. Per-extension so 12 .md
  // files don't trigger pruning of 5 .json files (or vice versa)
  // and so a future third extension could be added without
  // re-architecting.
  _prune(reportsDir) {
    let entries;
    try {
      entries = fs.readdirSync(reportsDir, { withFileTypes: true });
    } catch (e) {
      throw new FileWriterError(
        `FileWriter: failed to enumerate reports dir for prune at ${reportsDir}: ${e.message}`,
        { path: reportsDir, operation: 'readdir', code: e.code, cause: e },
      );
    }

    const byExt = { '.md': [], '.json': [] };
    for (const ent of entries) {
      // Only prune flat files (no recursion into subdirs) and
      // only files with the two managed extensions. Anything
      // else — operator notes, stray editor swap files, a
      // hypothetical future telemetry artefact — survives.
      if (!ent.isFile()) continue;
      const ext = path.extname(ent.name).toLowerCase();
      if (!(ext in byExt)) continue;
      const full = path.join(reportsDir, ent.name);
      let mtimeMs;
      try {
        mtimeMs = fs.statSync(full).mtimeMs;
      } catch (e) {
        // A file that vanished between readdir and stat (race)
        // is treated as already-pruned; ENOENT is the only
        // benign errno here and the spec explicitly allows
        // ignoring it. Anything else is a real I/O fault.
        if (e.code === 'ENOENT') continue;
        throw new FileWriterError(
          `FileWriter: failed to stat ${full} during prune: ${e.message}`,
          { path: full, operation: 'stat', code: e.code, cause: e },
        );
      }
      byExt[ext].push({ full, mtimeMs });
    }

    for (const ext of Object.keys(byExt)) {
      const list = byExt[ext];
      if (list.length <= this._retentionCount) continue;
      list.sort((a, b) => b.mtimeMs - a.mtimeMs); // newest first
      const toDelete = list.slice(this._retentionCount);
      for (const { full } of toDelete) {
        try {
          fs.unlinkSync(full);
        } catch (e) {
          // ENOENT during unlink mirrors the stat race above —
          // benign, skip. Everything else propagates as a typed
          // I/O fault.
          if (e.code === 'ENOENT') continue;
          throw new FileWriterError(
            `FileWriter: failed to unlink ${full} during prune: ${e.message}`,
            { path: full, operation: 'unlink', code: e.code, cause: e },
          );
        }
      }
    }
  }
}

/* ------------------------------------------------------------------ *
 * ReportAssembler
 *
 * Composes the post-AttributionEngine pipeline state into a single
 * DiagnosticReport (design.md:870-879, post-Iteration 2.5). Given
 * `SessionAttribution[]` from the 3.3 Attribution Engine, it:
 *
 *   1. Groups by `directory` to produce `byProject`
 *      (`Record<string, ProjectAggregate>`).
 *   2. Computes `globalTotals.tokens` as the per-bucket sum across
 *      every session.
 *   3. Computes `globalTotals.cost.total` as the per-session sum of
 *      `cost.total` (per-bucket cost fields stay `null` per the
 *      `per_bucket_cost_deferred` decision — both at the global
 *      level and the per-project level, so the v1 JSON shape is
 *      forward-compatible with the follow-on per-bucket cost
 *      recompute spec).
 *   4. Builds the structured `TokenizerDisclaimer` once per report
 *      run (design.md:912-921).
 *   5. Applies privacy filtering (R4.AC1, R4.AC2, R4.AC3). On the
 *      default path this is satisfied by-construction: the
 *      AttributionEngine's `SessionAttribution` shape (design.md:
 *      617-624) doesn't carry message bodies / tool-output content
 *      / prompt content, so there's nothing for the assembler to
 *      strip. When `includeContent: true` AND the caller supplies a
 *      `contentLoader: (sessionId) => ({ messages, parts })`
 *      callback (R4.AC3), the assembler invokes the loader once per
 *      session and attaches the returned content as `session.content`
 *      on a shallow copy of the SessionAttribution. The CLI Entry
 *      (task 5.3) wires the loader using the SqliteReader's
 *      messagesOfSession / partsOfSession methods. Calling with
 *      `includeContent: true` but no `contentLoader` is a programming
 *      error and throws (exit code 5 per design Error Categories).
 *   6. Emits global findings:
 *        - `caching_not_enabled` (R2.AC7) when at least one session
 *          is in scope and the sum of `tokens.cachedRead` across
 *          every in-scope session is 0;
 *        - every per-session finding flowed through, tagged with the
 *          source `sessionId` so the operator can trace it back from
 *          the global array.
 *
 * Empty-DB shape (R2.AC8): `assemble([])` produces a valid report
 * with `sessionCount: 0`, empty `sessions` / `byProject`, zero
 * `globalTotals`, the disclaimer object present, and NO
 * `caching_not_enabled` finding (vacuous emission would be noise —
 * R2.AC7 presupposes at least one session).
 *
 * State: the assembler holds no mutable state; `assemble()` is pure
 * w.r.t. its input (modulo the disclaimer's `humanReadable` string,
 * which interpolates `supportedOpencodeVersionRange` when supplied).
 *
 * Out of scope (task 4.3): Markdown / JSON serialization. This
 * class only assembles the structured object.
 * ------------------------------------------------------------------ */

const TOKENIZER_AFFECTED_BUCKETS = Object.freeze([
  'uncachedSystemPrompt',
  'history',
  'toolOutputs',
]);

// v2 extension of the tokenizer-affected bucket list (task 6.3).
// The v1 three uncached sub-buckets are tokenizer-derived (a
// proportional split of authoritative `session.tokens_input`); the
// v2 additions extend the same accuracy disclaimer to the new
// sub-bucket dimensions that v2 introduces:
//
//   - The 6 cachedRead sub-buckets — every entry in
//     CACHED_READ_SUB_BUCKET_KEYS is tokenizer-derived per R4.4
//     ("the cached-read sub-buckets whose values are
//     tokenizer-derived"). Names match the keys consumers see on
//     `cost.cachedReadBreakdown.*` so renderers can join the
//     disclaimer text to the data without a translation table.
//   - `toolOutputsByTool` — design.md:670 names `byTool.*` as a
//     v2 affected bucket; we use the canonical map key consumers
//     see on `cost.toolOutputsByTool` for the same reason.
//   - `subagentDispatchByAgent` — the task brief explicitly names
//     "the byTool/byAgent dimensions". The per-agent allocation
//     IS rooted in each child session's authoritative
//     `session.cost`, but the bucket-to-agent partition itself is
//     still an inference (it depends on the SubagentAggregator's
//     per-child-session mapping, which can drift if opencode
//     adopts per-message agent attribution before this spec's
//     follow-on); naming it here preserves the disclaimer's
//     conservative posture rather than implying authoritative
//     status. See `subagent_agent_attribution_drift` finding.
//
// Flag-OFF emission continues to read TOKENIZER_AFFECTED_BUCKETS
// (the v1 list) verbatim so the byte-identical integration goldens
// remain valid through the 5.x/6.x rollout window. Flag-ON
// emission picks this V2 list inside `assemble()`. The two lists
// are deliberately separate constants — extending the frozen v1
// list in place would silently shift the goldens.
const TOKENIZER_AFFECTED_BUCKETS_V2 = Object.freeze([
  // v1 entries (preserved verbatim, same order)
  'uncachedSystemPrompt',
  'history',
  'toolOutputs',
  // v2: cachedRead sub-buckets (R4.4 tokenizer-derived)
  'systemPromptCached',
  'agentsMdCached',
  'mcpToolSchemasCached',
  'accumulatedHistoryCached',
  'accumulatedToolOutputsCached',
  'unclassifiedCached',
  // v2: per-tool / per-agent dimension labels (R5.4 / R6.5,
  // design.md:670)
  'toolOutputsByTool',
  'subagentDispatchByAgent',
]);

const TOKENIZER_AUTHORITATIVE_BUCKETS = Object.freeze([
  'cachedRead',
  'cachedWrite',
  'output',
  'reasoning',
  'subagentDispatch',
]);

const BUCKET_TOTAL_KEYS = Object.freeze([
  'cachedRead',
  'cachedWrite',
  'uncachedSystemPrompt',
  'history',
  'toolOutputs',
  'output',
  'reasoning',
  'subagentDispatch',
]);

// v1's per-bucket cost keys — the original six fields, kept as a
// private constant so the v1 `makeZeroCostBuckets` helper below
// continues to produce the exact v1 cost shape (six null fields
// plus `total`). Touching this array changes every v1 caller's
// emitted JSON / Markdown, so the v1 byte-identical integration
// golden depends on this list staying frozen at six entries until
// task 5.x replaces the v1 cost-shape callers with the v2 path.
//
// New code should reference `PER_BUCKET_COST_KEYS` below, NOT this
// private list.
const V1_PER_BUCKET_COST_KEYS = Object.freeze([
  'cachedRead',
  'cachedWrite',
  'uncachedInput',
  'output',
  'reasoning',
  'subagentDispatch',
]);

// v2's extended per-bucket cost keys: the six v1 fields verbatim
// followed by the three new v2 uncached sub-bucket fields
// (design.md:599-611). The trailing three entries sit alongside
// the v1 `uncachedInput` total — `uncachedInput` itself remains
// in the shape and equals `uncachedSystemPrompt + history +
// toolOutputs` within rounding when pricing is matched.
//
// This is the canonical exported per-bucket cost key list and is
// what every v2 task downstream (3.1 / 4.x / 5.x) reads.
const PER_BUCKET_COST_KEYS = Object.freeze([
  ...V1_PER_BUCKET_COST_KEYS,
  // v2 additions
  'uncachedSystemPrompt',
  'history',
  'toolOutputs',
]);

// ── v2 cost-compute feature flag (task 5.2) ──────────────────────
//
// Default OFF. The v2 per-message cost-compute path replaces the
// v1 all-null cost shape with populated dollar values, which is a
// JSON-shape change that broke the byte-identical integration
// goldens; task 8.1 refreshed those goldens against the v2 shape
// and flipped this default from `false` to `true`. The flag and
// its setter are intentionally PRESERVED as dead-code-on-the-ON-
// path so a successor cleanup task (per tasks.md Implementation
// Note 5.2) can delete the flag, the setter, and the v1
// `makeZeroCostBuckets()` helper together in a single focused
// commit. Unit tests that exercise the legacy v1 emission path
// (e.g., the "flag OFF" coverage in serializer/report-assembler/
// attribution-v2-cost) flip the flag OFF in their setup and MUST
// reset to `true` in a `try/finally` so the new default never
// leaks across tests.
//
// A module-level mutable `let` (with a setter) is intentional: the
// alternative — a per-engine constructor argument — would force
// every caller (production main(), every existing v1 unit test,
// every integration harness) to plumb the flag through, defeating
// the "transparent default" property. The setter is a deliberate
// narrow surface to make stateful tests grep-able.
//
// Removal plan: 8.1 has landed the goldens; this default is now
// `true`. The setter and v1 `makeZeroCostBuckets()` helper remain
// for a successor cleanup task per Implementation Note 5.2 — they
// are dead code that the cleanup task can delete safely.
let V2_COST_COMPUTE_ENABLED = true;

function setV2CostComputeEnabled(value) {
  V2_COST_COMPUTE_ENABLED = Boolean(value);
}

// Task 7.1: v1→v2 migration disclaimer toggle. SEPARATE from
// `V2_COST_COMPUTE_ENABLED` on purpose:
//   - V2_COST_COMPUTE_ENABLED gates the v2 emission path; once
//     8.1 lands the integration goldens, the cost-compute flag is
//     removed entirely and v2 becomes the only path.
//   - V2_MIGRATION_DISCLAIMER_ENABLED gates a transient
//     operator-facing note inside the disclaimer block that
//     explains "per-bucket cost is now populated" so a returning
//     operator who knew v1 sees the explicit migration framing.
//     After cutover beds in (per design.md Migration Strategy
//     phase "Cleanup"), the operator flips this to `false` in a
//     follow-up commit; the constant outlives the cost-compute
//     flag so the disclaimer can be retired independently.
//
// The constant is module-scope (not gated behind any function-
// argument flag) so the operator's removal commit is a single-
// line edit. The renderer treats `false` as "do not emit" without
// any other shape change.
const V2_MIGRATION_DISCLAIMER_ENABLED = true;

// The six named cachedRead sub-buckets that decompose
// `session.tokens_cache_read` (design.md:612-619). All five named
// content-shape sub-buckets plus the `unclassifiedCached` residual
// that absorbs proportional-split rounding. Used both by the
// classifier (task 3.1) and the drift fallback shape below.
const CACHED_READ_SUB_BUCKET_KEYS = Object.freeze([
  'systemPromptCached',
  'agentsMdCached',
  'mcpToolSchemasCached',
  'accumulatedHistoryCached',
  'accumulatedToolOutputsCached',
  'unclassifiedCached',
]);

// Cost-reconciliation tolerance: a per-session sum invariant fires
// `cost_invariant_violation` when the bucket-sum diverges from
// `session.cost` by MORE than `max(COST_INVARIANT_TOLERANCE_PCT,
// COST_INVARIANT_TOLERANCE_FLOOR_USD)`. Tighter than the brief's
// 0.5% because models.dev is the same catalog opencode uses
// internally — see design.md:654.
const COST_INVARIANT_TOLERANCE_PCT = 0.001; // 0.1%
const COST_INVARIANT_TOLERANCE_FLOOR_USD = 0.01;

// Subagent residual labels and below-threshold fold thresholds
// (design.md:529, 564, requirements 5.4 / 6.5). Both labels are
// quoted with parens to make them unmistakable in the rendered
// reports — no real agent or tool name starts with `(`.
const SUBAGENT_NULL_AGENT_LABEL = '(unattributed-no-agent-column)';
const SUBAGENT_BELOW_THRESHOLD_LABEL = '(below-threshold-fold)';
const SUBAGENT_BELOW_THRESHOLD_PCT = 0.01; // 1% of descendant count
const SUBAGENT_BELOW_THRESHOLD_CHILD_FLOOR = 1; // never less than 1

// Tool residual label. Lives in a separate namespace from the
// subagent residual (per-tool maps, not per-agent maps), so the
// shared `(below-threshold-fold)` wording is appropriate — the
// surrounding context disambiguates.
const TOOL_BELOW_THRESHOLD_LABEL = '(below-threshold-fold)';
const TOOL_BELOW_THRESHOLD_PCT = 0.01; // 1% of total tool output tokens

// Classifier marker sentinels for the cachedRead sub-buckets.
//
// Task 1.1 (Decision 6 gate, see research.md:835-1086) found that
// all three "literal marker" sub-buckets — systemPrompt, AGENTS.md,
// MCP schemas — are constructed per-turn at request time and never
// persisted into the opencode `parts` table. They are marked
// `marker-unreliable` and the constants are set to a recognized
// sentinel value. TokenizerSplitter (task 3.1) treats any
// occurrence of `MARKER_UNRELIABLE_SENTINEL` as a degraded marker
// and unconditionally sets `markersDegraded: true` on its
// TokenizerProvenance output, which triggers the proportional-from
// uncached degraded path in AttributionEngine (design.md:583,
// Decision 6 fallback).
//
// The other two sub-buckets — accumulatedHistory and
// accumulatedToolOutputs — are `inferred-marker`: classified by
// `message.role` / `part.type` shape rather than by a literal
// substring. They use a distinct `MARKER_BY_STRUCTURE` sentinel so
// the classifier can branch on shape rather than on a string
// search. The sentinel is structurally distinguishable from the
// unreliable sentinel even though both are `null`-shaped values:
// the classifier code reads the constant by name, not by value, so
// a future change in the underlying sentinel representation is
// localised here.
const MARKER_UNRELIABLE_SENTINEL = null;
const MARKER_BY_STRUCTURE = Object.freeze({ kind: 'by-structure' });

const SYSTEM_PROMPT_MARKER = MARKER_UNRELIABLE_SENTINEL;
const AGENTS_MD_MARKER = MARKER_UNRELIABLE_SENTINEL;
const MCP_TOOL_SCHEMAS_MARKER = MARKER_UNRELIABLE_SENTINEL;
const ACCUMULATED_HISTORY_MARKER = MARKER_BY_STRUCTURE;
const ACCUMULATED_TOOL_OUTPUTS_MARKER = MARKER_BY_STRUCTURE;

// Bundled production marker map consumed by TokenizerSplitter
// (task 3.1). Keys are the cachedRead sub-bucket names minus the
// `Cached` suffix; values are one of the two sentinel constants
// above. Frozen so a caller that forgets to clone it before
// mutating can't poison the production default.
//
// Per task 1.1's finding, the first three markers ship as
// MARKER_UNRELIABLE_SENTINEL — opencode constructs the system
// prompt, AGENTS.md slot, and MCP tool schemas at request time and
// does not persist a recognizable marker into the `parts` table.
// TokenizerSplitter MUST treat that absence as a degraded signal
// and propagate `markersDegraded: true` to the AttributionEngine
// so the proportional-from-uncached fallback fires (design.md
// Decision 6, lines 829-836). The other two markers are
// MARKER_BY_STRUCTURE — accumulatedHistory dispatches on
// `message.role` and accumulatedToolOutputs on `part.type`, both
// of which are present and stable on every persisted row.
//
// Unit tests inject alternative maps via the optional `markers`
// constructor argument; production code always calls
// `new TokenizerSplitter()` with no args.
const DEFAULT_MARKERS = Object.freeze({
  systemPrompt: SYSTEM_PROMPT_MARKER,
  agentsMd: AGENTS_MD_MARKER,
  mcpToolSchemas: MCP_TOOL_SCHEMAS_MARKER,
  accumulatedHistory: ACCUMULATED_HISTORY_MARKER,
  accumulatedToolOutputs: ACCUMULATED_TOOL_OUTPUTS_MARKER,
});

function makeZeroBucketTotals() {
  const out = {};
  for (const k of BUCKET_TOTAL_KEYS) out[k] = 0;
  return out;
}

function makeZeroCostBuckets() {
  // `total` is the only field that ever holds a non-null value in
  // v1; every per-bucket field is `null` by Iteration 2.5 decision.
  //
  // PRESERVED FOR v1 CALLERS. Iterates over the private
  // `V1_PER_BUCKET_COST_KEYS` list so v1's emitted shape is
  // unaffected by the v2 extension on `PER_BUCKET_COST_KEYS`.
  // v2's drift fallback uses `makeNullCostShape()` below, which
  // produces the extended shape with the same null discipline.
  const out = { total: 0 };
  for (const k of V1_PER_BUCKET_COST_KEYS) out[k] = null;
  return out;
}

/**
 * v2 zero-initialised cost-bucket accumulator (task 6.1).
 *
 * Used by `ReportAssembler.assemble` when
 * `V2_COST_COMPUTE_ENABLED` is ON to seed `globalTotals.cost` and
 * every `byProject[dir].cost` running sum. Every cost field is
 * numeric `0`, including the 9 per-bucket fields and `total`. This
 * is distinct from `makeNullCostShape()` (which sets per-key fields
 * to `null` to mark per-session drift): an aggregator's accumulator
 * is always numeric because it's summing across sessions, and
 * `null` would be ambiguous between "no contributors yet" and "this
 * key was deliberately omitted from aggregation". Drift sessions
 * are handled per-iteration in the aggregation loop (skip per-key
 * accumulation when `a.cost[k] === null`) rather than by polluting
 * the accumulator with nulls.
 *
 * Removal plan: when `V2_COST_COMPUTE_ENABLED` is removed (after
 * task 8.1 refreshes the integration goldens), this helper becomes
 * the only cost-bucket factory and `makeZeroCostBuckets()` /
 * `V1_PER_BUCKET_COST_KEYS` can be deleted alongside the flag.
 *
 * @returns {object} `{ total: 0, ...all 9 PER_BUCKET_COST_KEYS: 0 }`
 */
function makeZeroCostBucketsV2() {
  const out = { total: 0 };
  for (const k of PER_BUCKET_COST_KEYS) out[k] = 0;
  return out;
}

/**
 * v2 zero-initialised cachedReadBreakdown accumulator (task 6.2).
 *
 * Returns a plain object with every key from
 * `CACHED_READ_SUB_BUCKET_KEYS` initialised to numeric `0`. Used by
 * ReportAssembler to seed `globalTotals.cost.cachedReadBreakdown`
 * and every per-project `byProject[dir].cost.cachedReadBreakdown`
 * when `V2_COST_COMPUTE_ENABLED` is ON.
 *
 * Symmetric with `makeZeroCostBucketsV2` for the same reasons (an
 * accumulator is always numeric because it's summing across
 * sessions; per-session drift is handled by `null`-skip in the
 * aggregation loops, not by polluting the accumulator with nulls).
 *
 * @returns {object} `{ systemPromptCached: 0, agentsMdCached: 0, ... }`
 */
function makeZeroCachedReadBreakdown() {
  const out = {};
  for (const k of CACHED_READ_SUB_BUCKET_KEYS) out[k] = 0;
  return out;
}

/**
 * Deep-merge a per-session `cachedReadBreakdown` contribution into
 * an accumulator object (task 6.2). Sums each sub-bucket key. Skips
 * `null` / non-object contributions (drift-session contract,
 * consistent with task 6.1's per-key drift-skip). Per-key values
 * that are not numbers are skipped individually so a partial
 * shape contributes the keys it does have.
 *
 * @param {object} accum the running accumulator (mutated in place).
 * @param {object|null|undefined} contribution the session's
 *   `cost.cachedReadBreakdown` (may be `null` on drift).
 */
function mergeCachedReadBreakdownInto(accum, contribution) {
  if (!contribution || typeof contribution !== 'object') return;
  for (const k of CACHED_READ_SUB_BUCKET_KEYS) {
    const v = contribution[k];
    if (typeof v === 'number') accum[k] += v;
  }
}

/**
 * Merge a per-session `subagentDispatchByAgent` contribution into a
 * plain-object accumulator (task 6.2). Sums per-agent dollar
 * dispatch values. Skips `null` contributions (drift). Defensively
 * handles `Map<string, number>` contributions per design.md
 * ReportAssembler Implementation Notes (line 695) — Map → plain
 * object conversion happens at the assembler boundary so the JSON
 * serializer's alphabetical-key replacer can sort the result.
 *
 * @param {object} accum the running plain-object accumulator
 *   (mutated in place).
 * @param {object|Map|null|undefined} contribution the session's
 *   `cost.subagentDispatchByAgent`.
 */
function mergeByAgentInto(accum, contribution) {
  if (contribution == null) return;
  // The Map and plain-object branches share a single accumulation
  // body; the iteration source is the only difference.
  const iter =
    contribution instanceof Map
      ? contribution.entries()
      : Object.entries(contribution);
  for (const [agent, v] of iter) {
    if (typeof v === 'number') {
      accum[agent] = (accum[agent] || 0) + v;
    }
  }
}

/**
 * Merge a per-session `toolOutputsByTool` contribution into a
 * plain-object accumulator (task 6.2). Sums each tool's `cached`
 * and `uncached` partition independently (per R6.AC2 — the
 * partition is preserved during merge). Skips `null` contributions
 * (drift). Defensively handles `Map<string, {cached, uncached}>`
 * contributions, matching the Map shape AttributionEngine emits at
 * line ~2553 — Map → plain object conversion happens at the
 * assembler boundary per design.md ReportAssembler Implementation
 * Notes (line 695).
 *
 * Per-tool accumulator entries are NEVER frozen (unlike the
 * per-session entries which TokenizerSplitter freezes at
 * AttributionEngine line ~2601) so subsequent sessions can keep
 * adding to the same key. The frozen per-session entries are read
 * field-by-field and never mutated in place.
 *
 * @param {object} accum the running plain-object accumulator
 *   (mutated in place).
 * @param {object|Map|null|undefined} contribution the session's
 *   `cost.toolOutputsByTool`.
 */
function mergeByToolInto(accum, contribution) {
  if (contribution == null) return;
  const iter =
    contribution instanceof Map
      ? contribution.entries()
      : Object.entries(contribution);
  for (const [tool, entry] of iter) {
    if (!entry || typeof entry !== 'object') continue;
    const cur = accum[tool] || { cached: 0, uncached: 0 };
    if (typeof entry.cached === 'number') cur.cached += entry.cached;
    if (typeof entry.uncached === 'number') cur.uncached += entry.uncached;
    accum[tool] = cur;
  }
}

/**
 * v2 drift-fallback cost shape factory (design.md:581-583, 648).
 *
 * Returns a fresh CostBuckets object where every cost-bearing
 * field is `null`:
 *   - the six v1 per-bucket fields (cachedRead, cachedWrite,
 *     uncachedInput, output, reasoning, subagentDispatch)
 *   - the three v2 uncached sub-bucket fields
 *     (uncachedSystemPrompt, history, toolOutputs)
 *   - every key in cachedReadBreakdown
 *   - the entire subagentDispatchByAgent map (null, not {})
 *   - the entire toolOutputsByTool map (null, not {})
 *
 * `total` is the sole non-null field; it carries `session.cost`
 * because that value's authoritative source is independent of
 * pricing drift. The caller passes it as the optional argument.
 *
 * Used by AttributionEngine on `pricing_table_drift` (task 5.6)
 * and by ReportAssembler tests that need a known-shape fixture.
 *
 * @param {number} [sessionCost=0] — value to assign to `.total`.
 * @returns {object} the v2 all-null CostBuckets shape.
 */
function makeNullCostShape(sessionCost = 0) {
  const out = { total: sessionCost };
  for (const k of PER_BUCKET_COST_KEYS) out[k] = null;
  out.cachedReadBreakdown = {};
  for (const k of CACHED_READ_SUB_BUCKET_KEYS) {
    out.cachedReadBreakdown[k] = null;
  }
  out.subagentDispatchByAgent = null;
  out.toolOutputsByTool = null;
  return out;
}

class ReportAssembler {
  /**
   * @param {PricingTable|null} pricingTable
   *   Used by `assemble()` to surface pin metadata on every
   *   v2 report (`report.pricing = { pinDate, pinSource,
   *   pinVersion? }`). The CLI Entry constructs a single
   *   PricingTable at startup (see main() ~line 4662) and
   *   passes it here so the pin metadata flows through
   *   `assemble()` without any I/O at assembly time.
   *
   *   Accepted for forward-compat: `null` or the no-arg call.
   *   Every unit test in flakes/opencode/tests/opencode-cost-diagnosis/unit
   *   constructs `new ReportAssembler()` without args, and that
   *   path MUST continue to work — the assembler simply omits
   *   the `pricing` block in that case (downstream renderers can
   *   treat absence as "pin metadata unavailable" rather than
   *   fabricating a misleading default).
   *
   *   Declared as a bare parameter (no `= null` default) so
   *   `ReportAssembler.length === 1`; default values would make
   *   `length === 0` per the Function.length spec. The null-arg
   *   handling lives in the body below.
   */
  constructor(pricingTable) {
    // Defensive null-coalesce: explicit `null`, `undefined`, or
    // a non-object argument all collapse to `null`. The assembler
    // never invokes any method on `_pricingTable` other than
    // reading `pinMetadata`, so an over-tight type-check here
    // would be over-engineering — a duck-typed access is fine.
    this._pricingTable =
      pricingTable && typeof pricingTable === 'object'
        ? pricingTable
        : null;
  }

  /**
   * Build a DiagnosticReport from the AttributionEngine's per-session
   * output.
   *
   * @param {Array<object>} sessionAttributions
   *   Each entry: a SessionAttribution per design.md:617-624.
   *   Specifically required fields read here: `sessionId`,
   *   `directory`, `tokens` (BucketTotals), `cost.total`,
   *   `findings`.
   * @param {{
   *   includeContent?: boolean,
   *   contentLoader?: (sessionId: string) => { messages: any[], parts: any[] },
   *   generatedAt?: Date,
   *   supportedOpencodeVersionRange?: string,
   * }} [options]
   *   When `includeContent: true`, the assembler invokes
   *   `contentLoader(sessionId)` once per session and attaches the
   *   returned `{ messages, parts }` as `session.content` on a
   *   shallow copy of each session attribution. If `includeContent`
   *   is true but `contentLoader` is absent or not a function, the
   *   assembler throws (programming error per design Error
   *   Categories; the CLI Entry should never reach this branch).
   *   `generatedAt` and `supportedOpencodeVersionRange` are accepted
   *   for forward-compat with the CLI Entry (task 5.3) — they are
   *   not consumed by the v1 assembler beyond being interpolated
   *   into the disclaimer's `humanReadable` string when supplied.
   *   The disclaimer is generated deterministically regardless;
   *   `generatedAt` does NOT appear in the JSON-serialised report
   *   (R6.AC3 byte-identical guarantee — the MD serializer
   *   surfaces it in the header but JSON does not).
   * @returns {object} DiagnosticReport per design.md:870-879
   */
  assemble(sessionAttributions, options) {
    const attrs = Array.isArray(sessionAttributions)
      ? sessionAttributions
      : [];
    const opts = options || {};

    const findings = [];

    // ── Sessions array and sessionCount ─────────────────────────
    // Privacy default-exclude (R4.AC1, R4.AC2) is satisfied
    // by-construction on the default path: SessionAttribution shape
    // doesn't carry body strings (only ids, directories, timestamps,
    // token counts, and findings). So we pass attrs through verbatim
    // unless `--include-content` is set.
    //
    // R4.AC3 (task 4.3): when `includeContent: true` AND the caller
    // supplies a `contentLoader: (sessionId) => ({ messages, parts })`
    // callback, attach the loaded content as `session.content` on a
    // SHALLOW COPY of each session attribution. The shallow copy is
    // load-bearing: the assembler must not mutate the caller's
    // SessionAttribution objects (those are owned by the
    // AttributionEngine output and may be re-used elsewhere). The
    // CLI Entry (task 5.3) is the only caller that supplies the
    // loader; it wires the loader against the SqliteReader.
    //
    // When `includeContent: true` but no loader is supplied, this
    // is a programming error — the CLI Entry forgot to wire the
    // loader. Per design.md Error Categories this should be exit
    // code 5 (programming/assertion); we throw a typed Error so
    // the CLI Entry's top-level try/catch can map it. The error
    // message names the missing argument so the operator/CLI
    // author can diagnose without a stack-trace dive.
    const includeContent = !!opts.includeContent;
    const contentLoader = opts.contentLoader || null;
    if (includeContent && typeof contentLoader !== 'function') {
      throw new Error(
        `ReportAssembler.assemble: --include-content was set but no ` +
          `contentLoader callback was provided. The CLI Entry (task 5.3) ` +
          `must pass options.contentLoader = (sessionId) => ({ messages, ` +
          `parts }) when --include-content is requested; the loader is ` +
          `wired against the SqliteReader's messagesOfSession / ` +
          `partsOfSession methods. Without it, the assembler cannot ` +
          `embed content into the DiagnosticReport.`,
      );
    }
    const sessions = attrs.map((a) => {
      if (!includeContent) return a;
      // Shallow copy so the caller's SessionAttribution stays
      // pristine. Content is the only field added; everything else
      // is preserved verbatim.
      const content = contentLoader(a.sessionId);
      return { ...a, content };
    });

    // ── globalTotals.tokens ─────────────────────────────────────
    const globalTokens = makeZeroBucketTotals();
    let cachedReadSum = 0;
    for (const a of attrs) {
      for (const k of BUCKET_TOTAL_KEYS) {
        // Defensive zero-coalesce: a malformed SessionAttribution
        // (e.g. one that came from a path that didn't write every
        // bucket) shouldn't propagate NaN into the global sum.
        // The AttributionEngine's v1 contract is to always emit
        // all 8 fields, so this is belt-and-suspenders.
        globalTokens[k] += a.tokens && a.tokens[k] ? a.tokens[k] : 0;
      }
      cachedReadSum += a.tokens && a.tokens.cachedRead ? a.tokens.cachedRead : 0;
    }

    // ── globalTotals.cost ───────────────────────────────────────
    // Two branches, gated on the task 5.2 feature flag:
    //
    //   - Flag OFF (default): v1 shape verbatim. Only `cost.total`
    //     accumulates; every per-bucket field stays `null` so the
    //     byte-identical integration goldens at 8.1 remain valid
    //     during the 5.x / 6.x rollout window.
    //   - Flag ON: task 6.1 extended aggregation. Initialise the
    //     accumulator with numeric zeros across all 9
    //     `PER_BUCKET_COST_KEYS` (via `makeZeroCostBucketsV2()`),
    //     then iterate every key on every attribution. Per-key
    //     contributions from drift sessions (`a.cost[k] === null`)
    //     are SKIPPED — the v1 invariant that drift's authoritative
    //     `cost.total` still flows through is preserved by the
    //     unconditional `globalCost.total +=` below. R2.AC2
    //     (aggregation parity with v1's token pattern) is satisfied
    //     by reusing the same flat-loop structure as
    //     `globalTokens` above; R7.AC3 (preserve v1's
    //     sum-correctness) is satisfied by the flag-OFF branch
    //     leaving v1's emission verbatim.
    const globalCost = V2_COST_COMPUTE_ENABLED
      ? makeZeroCostBucketsV2()
      : makeZeroCostBuckets();
    // Task 6.2: initialise the three v2 nested sub-bucket
    // accumulators on the V2 path. cachedReadBreakdown is a plain
    // object with every CACHED_READ_SUB_BUCKET_KEYS entry seeded to
    // 0 (deep-merge target). byAgent / byTool start empty: keys
    // appear only as contributing sessions add them. ALL THREE
    // structures are plain JS objects (never Maps) so the JSON
    // serializer's existing alphabetical-key replacer at
    // `flakes/opencode/scripts/opencode-cost-report.js:1785-1802` sorts them
    // without any new replacer wiring — per design.md
    // ReportAssembler Implementation Notes (line 695). The flag-OFF
    // branch deliberately leaves these keys absent so the
    // byte-identical integration goldens at 8.1 do not see a
    // shape shift during the 5.x/6.x rollout window.
    if (V2_COST_COMPUTE_ENABLED) {
      globalCost.cachedReadBreakdown = makeZeroCachedReadBreakdown();
      globalCost.subagentDispatchByAgent = {};
      globalCost.toolOutputsByTool = {};
    }
    for (const a of attrs) {
      // Per-session cost.total is opencode's authoritative
      // session.cost; sum directly regardless of flag state and
      // regardless of pricing-drift status (drift sessions still
      // carry `cost.total` per the AttributionEngine 5.6 contract).
      globalCost.total += (a.cost && typeof a.cost.total === 'number')
        ? a.cost.total
        : 0;
      if (V2_COST_COMPUTE_ENABLED && a.cost) {
        for (const k of PER_BUCKET_COST_KEYS) {
          const v = a.cost[k];
          // Drift fallback contract (design.md:581-583, 648; task
          // 5.6): per-key `null` is the in-band signal that this
          // session's pricing lookup failed and the per-key value
          // is intentionally unknown. Skipping the field keeps the
          // aggregate honest — a drift session must NOT silently
          // contribute 0 to a matched-sessions sum because that
          // would misreport the "matched coverage" the operator is
          // reading. `total` already absorbed the authoritative
          // session.cost above, so the project's overall spend is
          // not under-counted either.
          if (typeof v === 'number') globalCost[k] += v;
        }
        // Task 6.2: deep-merge the three v2 nested sub-bucket
        // structures. Helpers handle the null-skip drift contract
        // (parallel to the per-key drift-skip immediately above)
        // AND the defensive Map → plain object conversion for
        // byAgent / byTool. Contributions whose entire field is
        // `null` (drift) skip the merge; contributions with
        // partial shapes (some keys present, others absent)
        // contribute the keys they have. Per design.md
        // ReportSerializer Implementation Notes (line 695), the
        // conversion happens HERE in ReportAssembler, NOT in
        // ReportSerializer — so the serializer's replacer never
        // sees a Map to special-case.
        mergeCachedReadBreakdownInto(
          globalCost.cachedReadBreakdown,
          a.cost.cachedReadBreakdown,
        );
        mergeByAgentInto(
          globalCost.subagentDispatchByAgent,
          a.cost.subagentDispatchByAgent,
        );
        mergeByToolInto(
          globalCost.toolOutputsByTool,
          a.cost.toolOutputsByTool,
        );
      }
    }

    // ── byProject (group by directory) ──────────────────────────
    // Use a plain object so the JSON serialisation in 4.3 lands a
    // stable shape. Within each project: a fresh BucketTotals + a
    // fresh CostBuckets so cross-project aggregates never share a
    // reference (a follow-on spec that mutates the aggregate
    // in-place wouldn't accidentally write through to a sibling).
    const byProject = {};
    for (const a of attrs) {
      const dir = a.directory || '';
      let agg = byProject[dir];
      if (!agg) {
        agg = {
          directory: dir,
          sessionCount: 0,
          tokens: makeZeroBucketTotals(),
          // Same flag gate as globalCost above. Each project's
          // accumulator is independent so per-project drift
          // contributions are isolated — a single drift session in
          // one project does not pollute another project's
          // matched-only per-key sums.
          cost: V2_COST_COMPUTE_ENABLED
            ? makeZeroCostBucketsV2()
            : makeZeroCostBuckets(),
        };
        // Task 6.2: each project gets its OWN cachedReadBreakdown /
        // byAgent / byTool accumulators. Cross-project isolation is
        // load-bearing for the canonical observable in tasks.md
        // (per-project sub-bucket sums must not bleed across
        // directories). Fresh objects per project — never share a
        // reference between projects, or a follow-on consumer that
        // mutates the aggregate in place would silently corrupt a
        // sibling project's totals.
        if (V2_COST_COMPUTE_ENABLED) {
          agg.cost.cachedReadBreakdown = makeZeroCachedReadBreakdown();
          agg.cost.subagentDispatchByAgent = {};
          agg.cost.toolOutputsByTool = {};
        }
        byProject[dir] = agg;
      }
      agg.sessionCount += 1;
      for (const k of BUCKET_TOTAL_KEYS) {
        agg.tokens[k] += a.tokens && a.tokens[k] ? a.tokens[k] : 0;
      }
      agg.cost.total += (a.cost && typeof a.cost.total === 'number')
        ? a.cost.total
        : 0;
      if (V2_COST_COMPUTE_ENABLED && a.cost) {
        // Mirror of the global-loop drift-skip discipline above.
        // Keeping the two loops textually parallel makes a future
        // change to the contribution rule (e.g. weighted sums) a
        // single-site grep rather than a hunt across files.
        for (const k of PER_BUCKET_COST_KEYS) {
          const v = a.cost[k];
          if (typeof v === 'number') agg.cost[k] += v;
        }
        // Task 6.2: per-project nested sub-bucket merges. Same
        // helpers as the global loop — drift-skip and Map → object
        // conversion are centralised in the helpers.
        mergeCachedReadBreakdownInto(
          agg.cost.cachedReadBreakdown,
          a.cost.cachedReadBreakdown,
        );
        mergeByAgentInto(
          agg.cost.subagentDispatchByAgent,
          a.cost.subagentDispatchByAgent,
        );
        mergeByToolInto(
          agg.cost.toolOutputsByTool,
          a.cost.toolOutputsByTool,
        );
      }
    }

    // ── Per-session findings → global findings ─────────────────
    // Tag each forwarded finding with sessionId so the global
    // findings array remains traceable even when a per-session
    // finding's `detail` string doesn't already name the session.
    // (The AttributionEngine emits detail strings that DO include
    // the session id, but the assembler can't rely on that for
    // findings emitted by some hypothetical future producer; an
    // explicit field is cheaper than parsing.)
    for (const a of attrs) {
      const sesId = a.sessionId;
      if (!Array.isArray(a.findings)) continue;
      for (const f of a.findings) {
        findings.push({
          kind: f.kind,
          detail: f.detail,
          sessionId: sesId,
        });
      }
    }

    // ── Global caching_not_enabled (R2.AC7) ────────────────────
    // Emit when at least one session is in scope AND every
    // in-scope session has cachedRead == 0. The zero-session case
    // (empty DB / no matches) suppresses the finding because the
    // requirement presupposes at least one session was observed.
    if (attrs.length > 0 && cachedReadSum === 0) {
      findings.push({
        kind: 'caching_not_enabled',
        detail:
          `Anthropic prompt-caching is not being exercised by opencode: ` +
          `sum(tokens.cachedRead) across ${attrs.length} in-scope ` +
          `session(s) is 0. Enable caching for non-trivial workloads to ` +
          `reduce per-turn input-token costs. R2.AC7 surfaces this as a ` +
          `notable finding, not an error — the report itself is valid.`,
      });
    }

    // ── TokenizerDisclaimer ─────────────────────────────────────
    // Built unconditionally — present on every report, including
    // the empty-DB case. R2.AC9 demands the disclaimer whenever
    // the report's attribution includes the three uncached
    // sub-buckets; v1 always includes them structurally (even when
    // zero), and a future spec change that introduces conditional
    // sub-bucket reporting in the empty case would otherwise lose
    // the disclaimer. Defaulting to always-present is the safer
    // contract for downstream consumers.
    const versionRange =
      typeof opts.supportedOpencodeVersionRange === 'string'
        ? opts.supportedOpencodeVersionRange
        : null;
    // Pick the affectedBuckets list by feature-flag state. The two
    // constants are deliberately separate (see
    // TOKENIZER_AFFECTED_BUCKETS_V2 comment) so flag-OFF emits the
    // exact v1 list and flag-ON emits the extended v2 list — no
    // in-place mutation of the frozen v1 constant. `humanReadable`
    // joins whichever list is active so the prose stays in sync with
    // the structured field. (Task 6.3, R3.3 / R4.4 / R5.4 / R6.5.)
    const affectedBuckets = V2_COST_COMPUTE_ENABLED
      ? TOKENIZER_AFFECTED_BUCKETS_V2.slice()
      : TOKENIZER_AFFECTED_BUCKETS.slice();
    const tokenizer_disclaimer = {
      library: 'tiktoken',
      encoding: 'cl100k_base',
      accuracyClass: 'relative-only',
      affectedBuckets,
      authoritativeBuckets: TOKENIZER_AUTHORITATIVE_BUCKETS.slice(),
      sumCorrectnessGuarantee:
        'Uncached sub-buckets sum exactly to opencode.session.tokens_input',
      humanReadable:
        `Bucket totals for ${affectedBuckets.join(', ')} are ` +
        `tiktoken (cl100k_base) estimates derived from a proportional ` +
        `split of opencode's authoritative session.tokens_input; they ` +
        `are relative-only and suitable for ranking cost drivers, but ` +
        `are NOT billing-grade absolute counts. The three buckets ` +
        `nevertheless sum exactly to opencode's stored tokens_input ` +
        `value (last bucket absorbs rounding). Authoritative buckets ` +
        `(${TOKENIZER_AUTHORITATIVE_BUCKETS.join(', ')}) are read ` +
        `directly from opencode and require no estimation` +
        (versionRange
          ? `. Supported opencode version range: ${versionRange}.`
          : `.`),
    };

    // Task 6.3: threshold metadata. Surfaces the configured
    // below-threshold fold thresholds (R5.4 subagent, R6.5 tool) on
    // every v2 report so renderer (7.1) can render them next to the
    // `(below-threshold-fold)` residual entries; without this block
    // the operator could not interpret what threshold was applied.
    // Flag-OFF deliberately omits this so the byte-identical v1
    // goldens do not shift during the 5.x/6.x rollout window.
    if (V2_COST_COMPUTE_ENABLED) {
      tokenizer_disclaimer.thresholds = {
        subagentBelowThresholdPct: SUBAGENT_BELOW_THRESHOLD_PCT,
        subagentBelowThresholdChildFloor: SUBAGENT_BELOW_THRESHOLD_CHILD_FLOOR,
        toolBelowThresholdPct: TOOL_BELOW_THRESHOLD_PCT,
      };
    }

    // Task 6.3: top-level `pricing` block. Sourced from PricingTable
    // pin metadata at assembly time (no I/O — the table was loaded
    // once at CLI startup). Shallow-cloned so a downstream consumer
    // can extend the object without hitting the frozen reference
    // from PricingTable (which is `Object.freeze`d at line 656); the
    // clone preserves `pinDate`, `pinSource`, and the optional
    // `pinVersion` exactly (PricingTable only sets pinVersion when
    // the source JSON has it, so the optional contract flows
    // through unchanged).
    //
    // Three gates must align for the block to appear:
    //   1. V2_COST_COMPUTE_ENABLED — the v2 emission path is active.
    //   2. _pricingTable was supplied — production main() always
    //      passes one; unit tests that pass `null` (or no-arg)
    //      intentionally omit the block.
    //   3. _pricingTable.pinMetadata is a real object — duck-typed
    //      guard against a stub that lacks the accessor.
    let pricing;
    if (
      V2_COST_COMPUTE_ENABLED &&
      this._pricingTable &&
      typeof this._pricingTable.pinMetadata === 'object' &&
      this._pricingTable.pinMetadata !== null
    ) {
      pricing = { ...this._pricingTable.pinMetadata };
    }

    const report = {
      schemaVersion: 1,
      reportType: 'opencode-cost-diagnosis',
      tokenizer_disclaimer,
      globalTotals: { tokens: globalTokens, cost: globalCost },
      sessionCount: attrs.length,
      byProject,
      sessions,
      findings,
    };
    // Only attach `pricing` when the gates above produced a value.
    // Conditional attachment (vs. `pricing: pricing || undefined`)
    // keeps the v1 report-key set exactly equal to v1's when the
    // flag is OFF — `'pricing' in report` is false and the
    // alphabetical-sort replacer in ReportSerializer never visits
    // the key. (R7.AC1 forward-compat: v2 may add new fields but
    // must not rename, remove, or reshape existing v1 fields; the
    // flag-OFF branch keeps the key set v1-equivalent.)
    if (pricing) report.pricing = pricing;
    return report;
  }
}

/* ------------------------------------------------------------------ *
 * ReportSerializer
 *
 * Renders a DiagnosticReport (the output of ReportAssembler.assemble)
 * into the two human + machine surface formats: Markdown and JSON.
 *
 *   - formatJson(report) → string. Stable key order at every object
 *     level (custom replacer sorts keys alphabetically). No
 *     wall-clock fields anywhere in the output (R6.AC3 byte-identical
 *     guarantee — two successive calls on the same report produce
 *     the same string).
 *   - formatMarkdown(report, { generatedAt }) → string. Headline
 *     disclaimer block FIRST, then global totals, then per-project
 *     breakdown, then per-session detail tables, then findings.
 *     `generatedAt` is rendered inside the header (optional;
 *     omitted entirely when not supplied so the default Markdown is
 *     deterministic across runs the same way the JSON is).
 *
 * Stable-key-order implementation note: the replacer returns a new
 * object whose `Object.keys()` order is alphabetical. JSON.stringify
 * iterates the returned object's enumeration order (insertion
 * order), so the output respects the sort. The replacer recurses
 * into nested objects automatically because JSON.stringify calls
 * the replacer for every key it visits in the returned object;
 * arrays are left alone so element order is preserved (the
 * disclaimer's `affectedBuckets` / `authoritativeBuckets` sequence
 * is meaningful and must not be re-sorted).
 *
 * IEEE 754 cost note: the assembler's `globalTotals.cost.total`
 * for the fixture comes out as `0.15000000000000002` from
 * `0 + 0.05 + 0.05 + 0.05` — a fully deterministic IEEE 754 quirk.
 * `JSON.stringify(0.15000000000000002)` emits exactly that string
 * on every Node release we care about, so the byte-identical
 * guarantee holds without canonicalization. Canonicalization
 * would mechanically defeat the guarantee by introducing
 * arbitrary precision choices (e.g. rounding to 2 dp); we
 * deliberately do NOT canonicalize and let JSON.stringify's
 * deterministic float-to-string path do the work.
 * ------------------------------------------------------------------ */

// Top-level Markdown headings. Centralised so the section-ordering
// contract from the task brief (disclaimer → global → per-project →
// per-session → findings) is one-line-auditable.
const MD_SECTION_GLOBAL = '## Global Totals';
const MD_SECTION_PROJECT = '## Per-Project Breakdown';
const MD_SECTION_SESSION = '## Per-Session Detail';
const MD_SECTION_FINDINGS = '## Findings';

class ReportSerializer {
  /**
   * Serialize the given DiagnosticReport as JSON with stable key
   * order at every object level. Returns a multi-line string with
   * 2-space indent for readability; arrays preserve their input
   * order (only object keys are sorted). No wall-clock fields are
   * injected — the output is byte-identical across successive
   * calls on the same report.
   *
   * @param {object} report DiagnosticReport from
   *   ReportAssembler.assemble
   * @returns {string} JSON text, terminated with a single trailing
   *   newline so downstream `cat` / `diff` operations match operator
   *   expectations.
   */
  formatJson(report) {
    const body = JSON.stringify(
      report,
      (_key, val) => {
        // Sort keys of plain objects; leave arrays and primitives
        // untouched. Sorting array elements would corrupt the
        // disclaimer's affectedBuckets sequence and the sessions
        // / findings arrays' caller-defined ordering.
        if (val !== null && typeof val === 'object' && !Array.isArray(val)) {
          const sorted = {};
          for (const k of Object.keys(val).sort()) {
            sorted[k] = val[k];
          }
          return sorted;
        }
        return val;
      },
      2,
    );
    // Trailing newline — POSIX text-file convention; makes the
    // output diff cleanly against itself and against
    // operator-edited fixtures.
    return `${body}\n`;
  }

  /**
   * Render the given DiagnosticReport as Markdown. The output
   * begins with the headline tokenizer disclaimer block (first
   * line references "tiktoken"), then the optional
   * report-generation timestamp (only when `options.generatedAt`
   * is a Date), then global totals, then per-project breakdown,
   * then per-session detail, then findings.
   *
   * @param {object} report DiagnosticReport from
   *   ReportAssembler.assemble
   * @param {{ generatedAt?: Date }} [options]
   * @returns {string} Markdown text, terminated with a single
   *   trailing newline.
   */
  formatMarkdown(report, options) {
    const opts = options || {};
    const lines = [];

    // ── Headline disclaimer block ────────────────────────────────
    // First line MUST reference "tiktoken" — operator-facing
    // recognisability + a binding observable in the task brief.
    // The bolded label is the first line; the rest of the
    // disclaimer follows immediately.
    const d = report.tokenizer_disclaimer || {};
    lines.push(
      `**TOKENIZER ACCURACY DISCLAIMER (${d.library || 'tiktoken'} / ${d.encoding || 'cl100k_base'})**`,
    );
    lines.push('');
    if (typeof d.humanReadable === 'string' && d.humanReadable.length > 0) {
      lines.push(d.humanReadable);
      lines.push('');
    }
    // Surface the structured fields by name so the operator can
    // identify affected buckets without dropping into the JSON.
    if (Array.isArray(d.affectedBuckets)) {
      lines.push(
        `- Affected buckets (tokenizer-derived, relative-only): ${d.affectedBuckets.join(', ')}`,
      );
    }
    if (Array.isArray(d.authoritativeBuckets)) {
      lines.push(
        `- Authoritative buckets (read directly from opencode): ${d.authoritativeBuckets.join(', ')}`,
      );
    }
    if (typeof d.accuracyClass === 'string') {
      lines.push(`- Accuracy class: ${d.accuracyClass}`);
    }
    if (typeof d.sumCorrectnessGuarantee === 'string') {
      lines.push(`- Sum-correctness guarantee: ${d.sumCorrectnessGuarantee}`);
    }
    lines.push('');

    // ── Task 7.1: pricing pin + thresholds + migration disclaimer ─
    //
    // Three blocks land here, between the v1 tokenizer disclaimer
    // and the `---` separator. Order is deliberate:
    //
    //   1. Pricing pin (R3.3) — operator's primary staleness
    //      signal. Renders first so a quick glance at the report
    //      header surfaces the pin date.
    //   2. Threshold rendering (R5.4 / R6.5) — explains the
    //      `(below-threshold-fold)` residuals the operator will
    //      encounter in the per-session byAgent / byTool tables.
    //   3. v1→v2 migration disclaimer — transient note for the
    //      cutover window; gated on V2_MIGRATION_DISCLAIMER_ENABLED
    //      so an operator can flip it off in a follow-up commit.
    //
    // ALL THREE are gated on V2_COST_COMPUTE_ENABLED so the
    // flag-OFF emission stays byte-identical to v1 through the
    // 5.x/6.x rollout window (per the integration-golden contract
    // task 8.1 will refresh). The pricing pin block needs
    // `report.pricing` (ReportAssembler 6.3 attaches it only on
    // flag ON when a pricing table was supplied); the threshold
    // block needs `d.thresholds` (also flag-ON-only per
    // assembler.js:3847-3853).
    if (V2_COST_COMPUTE_ENABLED && report.pricing) {
      const p = report.pricing;
      // Bolded **PRICING PIN**: substring is the binding observable
      // for the renderer test. Wording matches design.md:682 +
      // tasks.md verbatim.
      lines.push(
        `**PRICING PIN**: rates from ${p.pinSource} pinned ${p.pinDate}. ` +
          `Per-bucket dollar values reflect list-price rates only; ` +
          `contract rates, discounts, prepaid credits, and Max-plan ` +
          `variants are not modeled.`,
      );
      lines.push('');
    }

    if (V2_COST_COMPUTE_ENABLED && d.thresholds && typeof d.thresholds === 'object') {
      // Threshold rendering — surface BOTH the per-agent and
      // per-tool fold thresholds so the operator can interpret
      // `(below-threshold-fold)` residual rows. The percent is
      // rendered as a human-friendly `1%` while the raw decimal is
      // also exposed for an automated reader (e.g. `1% (0.01 of
      // total descendants)`). The child floor disclosure is part
      // of R5.4 ("the volume threshold used") — both the percent
      // and the floor must be surfaced so the operator can
      // reproduce the fold decision.
      const t = d.thresholds;
      const subPct =
        typeof t.subagentBelowThresholdPct === 'number'
          ? `${t.subagentBelowThresholdPct * 100}%`
          : '(unset)';
      const subFloor =
        typeof t.subagentBelowThresholdChildFloor === 'number'
          ? t.subagentBelowThresholdChildFloor
          : '(unset)';
      const toolPct =
        typeof t.toolBelowThresholdPct === 'number'
          ? `${t.toolBelowThresholdPct * 100}%`
          : '(unset)';
      lines.push(
        `- per-agent fold threshold: ${subPct} of total descendants ` +
          `(floor ${subFloor} child)`,
      );
      lines.push(`- per-tool fold threshold: ${toolPct} of bucket`);
      lines.push('');
    }

    if (V2_COST_COMPUTE_ENABLED && V2_MIGRATION_DISCLAIMER_ENABLED) {
      // Migration disclaimer — design.md:686 wording. The
      // forward-compat anchor (R7.AC4) is named explicitly so an
      // operator reading the report knows the
      // `per_bucket_cost_deferred` finding is preserved
      // intentionally rather than left over from v1.
      lines.push(
        `**v1→v2 migration**: per-bucket cost fields now carry ` +
          `populated values; the v1 \`per_bucket_cost_deferred\` ` +
          `finding is preserved (R7.AC4) with its detail string ` +
          `rewritten to reflect the populated state.`,
      );
      lines.push('');
    }

    // ── Optional generation timestamp (MD only — R6.AC3) ────────
    if (opts.generatedAt instanceof Date) {
      // Italic + "Report generated:" label. Deliberately NOT
      // "Generated:" at start of line — the absence-mode test
      // asserts no line begins with that literal so we keep the
      // label format distinct.
      lines.push(`_Report generated: ${opts.generatedAt.toISOString()}_`);
      lines.push('');
    }

    lines.push('---');
    lines.push('');

    // ── Global totals ────────────────────────────────────────────
    lines.push(MD_SECTION_GLOBAL);
    lines.push('');
    lines.push(`- Sessions: ${report.sessionCount}`);
    const gtCost = (report.globalTotals && report.globalTotals.cost) || {};
    if (typeof gtCost.total === 'number') {
      // Raw float — see IEEE 754 note in the class header. No
      // canonicalization; we trust JSON.stringify's
      // float-to-string path, and toString matches it for the
      // values we'll ever see here.
      lines.push(`- Cost total: ${gtCost.total}`);
    }
    lines.push('');
    lines.push(...renderBucketTable((report.globalTotals && report.globalTotals.tokens) || {}));
    lines.push('');

    // ── Per-project breakdown ────────────────────────────────────
    lines.push(MD_SECTION_PROJECT);
    lines.push('');
    const projectDirs = Object.keys(report.byProject || {}).sort();
    if (projectDirs.length === 0) {
      lines.push('_No projects in scope._');
      lines.push('');
    } else {
      for (const dir of projectDirs) {
        const agg = report.byProject[dir];
        lines.push(`### ${dir}`);
        lines.push('');
        lines.push(`- Sessions: ${agg.sessionCount}`);
        if (agg.cost && typeof agg.cost.total === 'number') {
          lines.push(`- Cost: ${agg.cost.total}`);
        }
        lines.push('');
        lines.push(...renderBucketTable(agg.tokens || {}));
        lines.push('');
      }
    }

    // ── Per-session detail ───────────────────────────────────────
    lines.push(MD_SECTION_SESSION);
    lines.push('');
    const sessions = Array.isArray(report.sessions) ? report.sessions : [];
    if (sessions.length === 0) {
      lines.push('_No sessions in scope._');
      lines.push('');
    } else {
      for (const s of sessions) {
        lines.push(`### ${s.sessionId}`);
        lines.push('');
        if (s.directory) lines.push(`- Directory: ${s.directory}`);
        if (s.agent) lines.push(`- Agent: ${s.agent}`);
        if (s.model) lines.push(`- Model: ${s.model}`);
        if (typeof s.timeCreated === 'number') {
          lines.push(`- Time created: ${s.timeCreated}`);
        }
        if (typeof s.timeUpdated === 'number') {
          lines.push(`- Time updated: ${s.timeUpdated}`);
        }
        if (s.cost && typeof s.cost.total === 'number') {
          lines.push(`- Cost: ${s.cost.total}`);
        }
        lines.push('');
        lines.push(...renderBucketTable(s.tokens || {}));
        lines.push('');

        // ── Task 7.1: v2 per-session cost sub-bucket sections ──
        //
        // Four surfaces, all gated on V2_COST_COMPUTE_ENABLED so
        // flag-OFF emission stays byte-identical to v1:
        //
        //   - Three uncached cost sub-bucket lines (R7.1):
        //     uncachedSystemPrompt / history / toolOutputs. Drift
        //     sessions emit `null` for these (per
        //     `makeNullCostShape`); we skip the line emit on null
        //     rather than print "null" which would be ambiguous
        //     against zero spend.
        //   - cachedRead breakdown table (R4.4) — one row per
        //     key in CACHED_READ_SUB_BUCKET_KEYS, with the cost
        //     in dollars. Null breakdown renders a placeholder.
        //   - Per-agent table (R5.4) — alphabetical-by-key for
        //     determinism. Null or empty map renders a placeholder.
        //   - Per-tool table (R6.5) — alphabetical-by-key, with
        //     cached/uncached partition columns. Null or empty
        //     map renders a placeholder.
        //
        // The helpers render their own trailing blank line so the
        // call site stays a flat sequence — easier to reason about
        // ordering at the section level.
        if (V2_COST_COMPUTE_ENABLED && s.cost) {
          const c = s.cost;
          if (typeof c.uncachedSystemPrompt === 'number') {
            lines.push(`- Uncached system prompt: ${c.uncachedSystemPrompt}`);
          }
          if (typeof c.history === 'number') {
            lines.push(`- History: ${c.history}`);
          }
          if (typeof c.toolOutputs === 'number') {
            lines.push(`- Tool outputs: ${c.toolOutputs}`);
          }
          lines.push('');
          lines.push(...renderCachedReadBreakdownTable(c.cachedReadBreakdown));
          lines.push('');
          lines.push(...renderByAgentTable(c.subagentDispatchByAgent));
          lines.push('');
          lines.push(...renderByToolTable(c.toolOutputsByTool));
          lines.push('');
        }

        // When --include-content was set, the assembler attached
        // a `content` field. Surface its bare shape (counts) so the
        // operator knows content was included without dumping
        // every message body inline — full inspection is via the
        // JSON output.
        if (s.content) {
          const mc = Array.isArray(s.content.messages)
            ? s.content.messages.length
            : 0;
          const pc = Array.isArray(s.content.parts) ? s.content.parts.length : 0;
          lines.push(`- Content: ${mc} message(s), ${pc} part(s) (full bodies in JSON)`);
          lines.push('');
        }
      }
    }

    // ── Findings ─────────────────────────────────────────────────
    lines.push(MD_SECTION_FINDINGS);
    lines.push('');
    const findings = Array.isArray(report.findings) ? report.findings : [];
    if (findings.length === 0) {
      lines.push('_No findings._');
      lines.push('');
    } else {
      for (const f of findings) {
        const sesTag = f.sessionId ? ` (session ${f.sessionId})` : '';
        lines.push(`- **${f.kind}**${sesTag}: ${f.detail}`);
      }
      lines.push('');
    }

    // Join with newlines, single trailing newline.
    return `${lines.join('\n').replace(/\n+$/, '')}\n`;
  }
}

// Bucket order matches BUCKET_TOTAL_KEYS so the table reads
// consistently with the rest of the diagnostic. Module-scope so
// every per-project / per-session table renders identically.
function renderBucketTable(tokens) {
  const rows = ['| Bucket | Tokens |', '| --- | ---: |'];
  for (const k of BUCKET_TOTAL_KEYS) {
    const v = typeof tokens[k] === 'number' ? tokens[k] : 0;
    rows.push(`| ${k} | ${v} |`);
  }
  return rows;
}

// Task 7.1 helpers. Each renders a Markdown table for one of the
// new per-session sub-bucket dimensions. Null contributions
// (`pricing_table_drift` sessions emit `null` for these per
// `makeNullCostShape`) render a placeholder line rather than a
// malformed empty table — the operator must still recognise the
// section, just with no rows.
//
// Determinism: byAgent / byTool keys are sorted alphabetically
// (the assembler stores them as plain objects per the Map→object
// conversion at design.md:695, but `Object.keys` order is insertion
// order — explicit sort guarantees stable output regardless of how
// the producer enumerated agent / tool keys).

function renderCachedReadBreakdownTable(breakdown) {
  if (breakdown == null || typeof breakdown !== 'object') {
    return ['_No cachedRead breakdown for this session (drift)._'];
  }
  const rows = ['| CachedRead sub-bucket | Cost |', '| --- | ---: |'];
  for (const k of CACHED_READ_SUB_BUCKET_KEYS) {
    // null per-key (drift) renders as `null` so the operator can
    // see the per-key drift posture without a guessable zero
    // confusing the read.
    const v = breakdown[k];
    const rendered = typeof v === 'number' ? v : 'null';
    rows.push(`| ${k} | ${rendered} |`);
  }
  return rows;
}

function renderByAgentTable(byAgent) {
  if (byAgent == null) {
    return ['_No per-agent data._'];
  }
  if (typeof byAgent !== 'object') {
    return ['_No per-agent data._'];
  }
  const keys = Object.keys(byAgent).sort();
  if (keys.length === 0) {
    return ['_No per-agent data._'];
  }
  const rows = ['| Agent | Cost |', '| --- | ---: |'];
  for (const k of keys) {
    const v = byAgent[k];
    const rendered = typeof v === 'number' ? v : 'null';
    rows.push(`| ${k} | ${rendered} |`);
  }
  return rows;
}

function renderByToolTable(byTool) {
  if (byTool == null) {
    return ['_No per-tool data._'];
  }
  if (typeof byTool !== 'object') {
    return ['_No per-tool data._'];
  }
  const keys = Object.keys(byTool).sort();
  if (keys.length === 0) {
    return ['_No per-tool data._'];
  }
  const rows = [
    '| Tool | Cached cost | Uncached cost |',
    '| --- | ---: | ---: |',
  ];
  for (const k of keys) {
    const entry = byTool[k] || {};
    const cached =
      typeof entry.cached === 'number' ? entry.cached : 'null';
    const uncached =
      typeof entry.uncached === 'number' ? entry.uncached : 'null';
    rows.push(`| ${k} | ${cached} | ${uncached} |`);
  }
  return rows;
}

function setsEqual(a, b) {
  if (a.length !== b.length) return false;
  const sortedA = [...a].sort();
  const sortedB = [...b].sort();
  for (let i = 0; i < sortedA.length; i++) {
    if (sortedA[i] !== sortedB[i]) return false;
  }
  return true;
}

/* ------------------------------------------------------------------ *
 * Argument Parser (task 5.1)
 *
 * Hand-rolled flag parser — no commander/yargs (project convention
 * forbids; design.md Tech Stack table line 190 calls this out
 * explicitly: "Small flag surface (`--last`, `--session`, `--cwd`,
 * `--include-content`, `--format`, `--output`, `--help`); avoids
 * `commander`/`yargs` bloat"). The parser is pure: it returns a
 * structured action descriptor, throws `ArgumentError` on bad input,
 * and never touches process.{stdout,stderr,exit}. The CLI Entry
 * (task 5.3) is responsible for printing usage on error and mapping
 * the throw to exit 1.
 *
 * Result shape:
 *   {
 *     action: 'report' | 'help' | 'supported-opencode-version',
 *     selectors: { timeRangeStart?, timeRangeEnd?, sessionId?, cwdPattern? },
 *     includeContent: boolean,
 *     format: 'md' | 'json' | 'both',     // default 'both'
 *     outputOverride: string | null,
 *   }
 *
 * `--last <duration>` parsing mirrors `parse_since` from
 * scripts/memory-sync.nix: single-unit only (`<N><unit>`, unit ∈
 * {h, d, w}). Multi-unit forms like `7d6h` are rejected loudly
 * rather than silently parsing the prefix — operators would
 * otherwise believe a longer/shorter window was applied. N must
 * be a positive integer; `0d`, `-1d`, `1.5d`, `30` (no unit), `d`
 * (no count), and unsupported units (`1y`, `1m`) all throw.
 *
 * Requirements covered: R3.AC1 (--last), R3.AC2 (--session),
 * R3.AC3 (--cwd), R3.AC5 (bad-arg actionable error), R4.AC3
 * (--include-content), R5.AC1 (--supported-opencode-version
 * surfaces the pinned range + migration set).
 * ------------------------------------------------------------------ */

class ArgumentError extends Error {
  constructor(message) {
    super(message);
    this.name = 'ArgumentError';
  }
}

// Single-unit `<N><unit>` regex. N is a positive integer (no
// leading sign, no decimal, no leading zero beyond the canonical
// `0` — which we reject below as zero-window). The whole-string
// anchors are deliberate so `7d6h` does not partial-match `7d`.
const TIME_RANGE_RE = /^(\d+)([hdw])$/;

const TIME_RANGE_UNIT_MS = {
  h: 60 * 60 * 1000,
  d: 24 * 60 * 60 * 1000,
  w: 7 * 24 * 60 * 60 * 1000,
};

const VALID_FORMATS = ['md', 'json', 'both'];

function parseTimeRangeDuration(value) {
  // Reject empty/undefined up front with a clear shape error
  // (R3.AC5: name the offending value — empty string gets quoted
  // so the operator sees the truthy fact that it was empty).
  if (value == null || value === '') {
    throw new ArgumentError(
      "--last: missing or empty duration value. Expected '<N><unit>' where unit ∈ {h, d, w} (e.g. '1h', '7d', '2w').",
    );
  }
  const m = TIME_RANGE_RE.exec(value);
  if (!m) {
    throw new ArgumentError(
      `--last: cannot parse duration '${value}'. Expected single-unit '<N><unit>' where N is a positive integer and unit ∈ {h, d, w} (e.g. '1h', '24h', '7d', '30d', '2w'). Multi-unit forms like '7d6h' are not supported.`,
    );
  }
  const n = Number.parseInt(m[1], 10);
  // Zero-window is an operator error: either they meant some
  // positive amount or they didn't mean to pass --last at all.
  // Surfacing it loudly is friendlier than returning an empty
  // report.
  if (n <= 0) {
    throw new ArgumentError(
      `--last: duration '${value}' has non-positive count. Expected N ≥ 1.`,
    );
  }
  return n * TIME_RANGE_UNIT_MS[m[2]];
}

// Flags that consume the next argv token as their value. Centralised
// so the missing-value check below has a single source of truth.
const VALUE_FLAGS = new Set(['--last', '--session', '--cwd', '--format', '--output']);

// Flags that are bare booleans (no value). Includes the short-circuit
// action flags (--help, -h, --supported-opencode-version) — those
// don't fit the "value" axis but they're parsed positionally before
// we ever consult VALUE_FLAGS for them.
const BOOLEAN_FLAGS = new Set([
  '--help',
  '-h',
  '--include-content',
  '--supported-opencode-version',
]);

class ArgumentParser {
  /**
   * Parse argv into a structured action descriptor.
   *
   * @param {string[]} argv  Raw argv after node + script-name have been
   *   sliced off (i.e. what the CLI Entry passes through from
   *   process.argv.slice(2)).
   * @param {{ now?: number }} [options]
   *   `now` is the wall-clock epoch ms used for --last math. Defaults
   *   to Date.now(). Injected primarily for deterministic unit tests;
   *   the CLI Entry does not pass it.
   * @returns {{
   *   action: 'report' | 'help' | 'supported-opencode-version',
   *   selectors: {
   *     timeRangeStart?: number,
   *     timeRangeEnd?: number,
   *     sessionId?: string,
   *     cwdPattern?: string,
   *   },
   *   includeContent: boolean,
   *   format: 'md' | 'json' | 'both',
   *   outputOverride: string | null,
   * }}
   * @throws {ArgumentError} on unknown flag, missing required value,
   *   unparseable --last duration, or unsupported --format value.
   *   Message always names the offending arg or value so the CLI
   *   Entry can echo it verbatim into the stderr usage trailer
   *   (R3.AC5).
   */
  parse(argv, options) {
    const opts = options || {};
    const now = typeof opts.now === 'number' ? opts.now : Date.now();

    // Short-circuit on --help / -h. Operators reach for help most
    // often when the rest of the line is wrong — burying the help
    // action behind validation of the broken remainder would be
    // hostile. Check before any other parsing.
    for (const a of argv) {
      if (a === '--help' || a === '-h') {
        return {
          action: 'help',
          selectors: {},
          includeContent: false,
          format: 'both',
          outputOverride: null,
        };
      }
    }

    // Same short-circuit logic for --supported-opencode-version: it
    // is a pure introspection command, no other flags should be
    // required to make it work.
    for (const a of argv) {
      if (a === '--supported-opencode-version') {
        return {
          action: 'supported-opencode-version',
          selectors: {},
          includeContent: false,
          format: 'both',
          outputOverride: null,
        };
      }
    }

    const result = {
      action: 'report',
      selectors: {},
      includeContent: false,
      format: 'both',
      outputOverride: null,
    };

    for (let i = 0; i < argv.length; i++) {
      const arg = argv[i];

      // Consume value-taking flags first. The "missing value" check
      // covers both `--flag` at end-of-argv AND `--flag --next` (we
      // treat any value beginning with `--` as missing, since
      // accepting `--last --cwd` would silently set `timeRangeStart`
      // from the literal string `--cwd` and the operator would never
      // notice).
      if (VALUE_FLAGS.has(arg)) {
        const value = argv[i + 1];
        if (value === undefined || (typeof value === 'string' && value.startsWith('--'))) {
          throw new ArgumentError(
            `${arg}: missing required value. Expected ${arg} <value>; got ${value === undefined ? 'end of arguments' : `next flag '${value}'`}.`,
          );
        }
        i++; // consume the value
        switch (arg) {
          case '--last':
            result.selectors.timeRangeStart = now - parseTimeRangeDuration(value);
            break;
          case '--session':
            result.selectors.sessionId = value;
            break;
          case '--cwd':
            result.selectors.cwdPattern = value;
            break;
          case '--format':
            if (!VALID_FORMATS.includes(value)) {
              throw new ArgumentError(
                `--format: unsupported value '${value}'. Expected one of: ${VALID_FORMATS.join(', ')}.`,
              );
            }
            result.format = value;
            break;
          case '--output':
            result.outputOverride = value;
            break;
          default:
            // Unreachable: VALUE_FLAGS membership was checked above.
            throw new ArgumentError(`internal: unhandled value flag '${arg}'`);
        }
        continue;
      }

      // Bare boolean flags. --help / -h / --supported-opencode-version
      // already short-circuited above, so the only one that can land
      // here is --include-content.
      if (BOOLEAN_FLAGS.has(arg)) {
        if (arg === '--include-content') {
          result.includeContent = true;
        }
        // --help, -h, --supported-opencode-version: already handled
        // by the short-circuits above; we'd only reach here if those
        // were duplicated, in which case it's a no-op (caller's
        // intent was already captured by the first occurrence).
        continue;
      }

      // Anything else is either an unknown flag (`--bogus`, `-x`) or
      // a stray positional (`stray-arg`). The CLI takes no
      // positional arguments, so both shapes are R3.AC5 errors.
      // Both branches name the offending token verbatim so the
      // operator sees exactly what was rejected.
      throw new ArgumentError(
        `unknown argument '${arg}'. Run --help for the supported flag list.`,
      );
    }

    return result;
  }
}

/* ------------------------------------------------------------------ *
 * SessionSelector (task 5.2)
 *
 * Pure translator between the structured action descriptor that
 * ArgumentParser.parse() returns (task 5.1) and the SessionFilter
 * shape the SqliteReader.rootSessionsMatching(filter) method
 * consumes (task 2.2). The reader is the layer that turns the
 * filter into parameterised SQL — its WHERE-clause builder emits
 * one `<column> <op> ?` fragment per non-null filter field, joins
 * them with ` AND `, and passes the values through
 * better-sqlite3's parameter binding (`.iterate(...params)`). All
 * the R3.AC4 SQL-injection-safety + AND-combination work
 * therefore lives in 2.2; this Selector only has to map the
 * parser's nested `parsedArgs.selectors` object onto the reader's
 * flat filter object.
 *
 * Design rationale (design.md:396): the Selector is the "Build
 * SQL WHERE clauses from validated selectors" surface. We
 * implement it as a SHAPE-MAPPING layer rather than a SQL-EMITTING
 * layer because the reader already owns the WHERE-clause shape
 * (and parameter binding, and column-name knowledge). Splitting
 * the responsibility — Selector emits "filter shape", Reader emits
 * SQL — keeps the parser ignorant of the DB schema (so a column
 * rename in 2.2 doesn't cascade into 5.1) and keeps the reader
 * ignorant of the CLI's argv vocabulary (so adding a new flag in
 * 5.1 doesn't cascade into 2.2).
 *
 * Tightness invariant: the returned filter object MUST NOT carry
 * own-keys for selectors that aren't present on parsedArgs. The
 * reader's WHERE builder uses `f.X != null` to decide whether to
 * emit a clause, which is safe against undefined values (`undefined
 * != null` is false under loose-equality) — but emitting
 * present-but-undefined would leak a "this selector was set"
 * signal that callers might `'X' in filter`-test against. Tightness
 * keeps the interface honest.
 *
 * Purity: this is a static method with no instance state and no
 * mutation of the input parsedArgs. The CLI Entry (5.3) can call
 * it repeatedly against the same parsed object without observing
 * state leak.
 * ------------------------------------------------------------------ */

class SessionSelector {
  /**
   * Translate a parsed action descriptor into a SessionFilter
   * object suitable for SqliteReader.rootSessionsMatching(filter).
   *
   * @param {{
   *   selectors: {
   *     timeRangeStart?: number,
   *     timeRangeEnd?: number,
   *     sessionId?: string,
   *     cwdPattern?: string,
   *   },
   * }} parsedArgs The result of ArgumentParser.parse().
   * @returns {{
   *   timeRangeStart?: number,
   *   timeRangeEnd?: number,
   *   sessionId?: string,
   *   cwdPattern?: string,
   * }} Filter object; selectors absent from parsedArgs are absent
   *   from the returned object (NOT present-with-undefined). All
   *   values are forwarded verbatim — parameterisation +
   *   AND-combination happen inside the reader.
   */
  static fromParsedArgs(parsedArgs) {
    const filter = {};
    const sel = (parsedArgs && parsedArgs.selectors) || {};
    // Guard each field with hasOwnProperty so the tightness invariant
    // holds even if a caller hand-constructs a parsedArgs whose
    // selectors object explicitly sets a field to undefined. (The
    // ArgumentParser itself never does this; it only sets fields
    // when the flag was present. The hasOwnProperty check is the
    // belt to that suspenders so a future parser quirk can't leak
    // an undefined into the filter.)
    if (Object.prototype.hasOwnProperty.call(sel, 'timeRangeStart') &&
        sel.timeRangeStart !== undefined) {
      filter.timeRangeStart = sel.timeRangeStart;
    }
    if (Object.prototype.hasOwnProperty.call(sel, 'timeRangeEnd') &&
        sel.timeRangeEnd !== undefined) {
      filter.timeRangeEnd = sel.timeRangeEnd;
    }
    if (Object.prototype.hasOwnProperty.call(sel, 'sessionId') &&
        sel.sessionId !== undefined) {
      filter.sessionId = sel.sessionId;
    }
    if (Object.prototype.hasOwnProperty.call(sel, 'cwdPattern') &&
        sel.cwdPattern !== undefined) {
      filter.cwdPattern = sel.cwdPattern;
    }
    return filter;
  }
}

/* ------------------------------------------------------------------ *
 * CLI Entry (task 5.3)
 *
 * Process-entry orchestrator. Wires every component above into a
 * single end-to-end pipeline:
 *
 *   ArgumentParser → SqliteReader.open → SessionSelector →
 *   SubagentAggregator → TokenizerSplitter → AttributionEngine →
 *   ReportAssembler → ReportSerializer → FileWriter → operator
 *   summary on stdout
 *
 * Wrapped in a single top-level try/catch that maps caught errors
 * to exit codes per design.md:1025-1041 Error Categories table:
 *
 *   1 = bad CLI arg            (ArgumentError)
 *   2 = missing source DB      (ENOENT-shaped open failure)
 *   3 = schema drift           (SchemaDriftError)
 *   4 = I/O error              (FileWriterError, non-ENOENT)
 *   5 = programming/assertion  (anything else — INVARIANT throw,
 *                               TypeError, etc.)
 *
 * Recoverable conditions (per design.md:1035-1040) do NOT exit
 * non-zero: zero sessions in scope, caching not enabled, subagent
 * cycle detected, unknown part.type — all surface as findings in
 * the report and the run exits 0.
 *
 * Contract: main(argv) RETURNS a numeric exit code. It does NOT
 * call process.exit itself. The `require.main === module` block at
 * the bottom of this file is the only place that translates the
 * return value into a process exit. This is what makes the CLI
 * unit-testable: tests can call main(argv) and read the exit code
 * without forking, while still observing the side effects (stdout
 * summary, files on disk).
 *
 * Testability hooks:
 *
 *   - `OPENCODE_DB_PATH`  overrides default DB resolution. The
 *     unit tests in flakes/opencode/tests/opencode-cost-diagnosis/unit/cli-entry.test.js
 *     point this at the pinned fixture under
 *     flakes/opencode/tests/opencode-cost-diagnosis/fixtures/opencode-stable.db.
 *   - `XDG_STATE_HOME`    redirects FileWriter's default output
 *     dir. Tests use a mkdtemp'd state dir so they never write
 *     into the operator's real $HOME/.local/state.
 *
 * The smoke-test derivation (task 6.3) consumes the
 * `--supported-opencode-version` short-circuit action; it must
 * remain a pure introspection command that does NOT open the
 * source DB (so the smoke test can verify the diagnostic is on
 * PATH without requiring the DB to exist).
 * ------------------------------------------------------------------ */

const USAGE = [
  'opencode-cost-report — per-component cost-attribution report for opencode sessions',
  '',
  'USAGE:',
  '  opencode-cost-report [options]',
  '',
  'OPTIONS:',
  '  --last <duration>             Restrict to sessions whose time_created falls within the',
  '                                last <duration>. Single-unit form only: <N><unit> where',
  '                                unit ∈ {h, d, w} (e.g. 1h, 24h, 7d, 30d, 2w). Multi-unit',
  '                                forms like 7d6h are rejected. (R3.AC1)',
  '  --session <id>                Restrict to a single root session by exact id. (R3.AC2)',
  '  --cwd <pattern>               Restrict to sessions whose directory matches <pattern>.',
  '                                v1: exact match. (R3.AC3)',
  '  --include-content             Embed message bodies + tool output in the report. Default',
  '                                is OFF (privacy-by-default per R4.AC1/AC2).',
  '  --format <md|json|both>       Pick which report format to write. Default: both.',
  '  --output <path>               Single-file mode: write exactly one report at <path>.',
  '                                Format inferred from extension (.md or .json). Skips the',
  '                                default XDG reports/ dir and the last-N prune.',
  '  --supported-opencode-version  Print this build\'s supported opencode version range and',
  '                                pinned migration set, then exit 0. (R5.AC1)',
  '  --help, -h                    Print this usage block and exit 0.',
  '',
  'ENVIRONMENT:',
  '  OPENCODE_DB_PATH              Override the default DB path resolution. When unset,',
  '                                defaults to ${XDG_DATA_HOME:-$HOME/.local/share}/',
  '                                opencode/opencode-stable.db.',
  '  XDG_STATE_HOME                Controls where default-path reports are written. When',
  '                                unset, defaults to $HOME/.local/state.',
  '',
  'EXIT CODES:',
  '  0  Success (including empty-but-valid reports when no sessions are in scope).',
  '  1  Bad CLI argument.',
  '  2  Source opencode DB not found at the expected path.',
  '  3  Schema drift — opencode\'s data_migration set does not match this build\'s pin.',
  '  4  I/O error reading or writing report files.',
  '  5  Programming error or assertion failure (file a bug).',
  '',
].join('\n');

function resolveOpencodeDbPath() {
  // OPENCODE_DB_PATH wins so unit tests (and any operator who has
  // moved the DB) can override without re-deriving XDG.
  if (process.env.OPENCODE_DB_PATH) return process.env.OPENCODE_DB_PATH;
  const xdgDataHome = process.env.XDG_DATA_HOME || path.join(os.homedir(), '.local', 'share');
  return path.join(xdgDataHome, 'opencode', 'opencode-stable.db');
}

/**
 * Resolve the path to the bundled pricing JSON (task 5.1).
 *
 * Order:
 *   1. $OPENCODE_COST_PRICING_PATH — production: the Nix wrapper
 *      (flakes/opencode/scripts/opencode-cost-report.nix, task 1.3) sets this to
 *      the store path of opencode-cost-report-pricing.json so the
 *      pricing data is immutable and version-pinned alongside the
 *      script. Satisfies R3.1 ("bundled at install time").
 *   2. <script-dir>/opencode-cost-report-pricing.json — dev/test:
 *      the checked-in sibling file. Lets direct invocations
 *      (`node flakes/opencode/scripts/opencode-cost-report.js …`, integration
 *      tests that load main() in-process without exporting the
 *      env var) work without the Nix wrapper.
 *   3. If neither exists, throw an Error naming both probes so
 *      operators know which knob to set.
 */
function resolvePricingPath() {
  const envPath = process.env.OPENCODE_COST_PRICING_PATH;
  if (envPath && envPath.length > 0) {
    if (fs.existsSync(envPath)) return envPath;
    throw new Error(
      'opencode-cost-report: $OPENCODE_COST_PRICING_PATH is set to "' +
        envPath + '" but no file exists at that path. ' +
        'Either unset the env var to fall back to the bundled ' +
        'pricing JSON, or point it at a readable pricing file.',
    );
  }
  const fallback = path.resolve(__dirname, 'opencode-cost-report-pricing.json');
  if (fs.existsSync(fallback)) return fallback;
  throw new Error(
    'opencode-cost-report: pricing JSON not found. Tried ' +
      '$OPENCODE_COST_PRICING_PATH (unset) and the fallback "' +
      fallback + '" (missing). The Nix wrapper normally sets the ' +
      'env var; for direct invocations the file should sit next to ' +
      'the script.',
  );
}

function printHelp() {
  process.stdout.write(USAGE);
}

function printSupportedVersion() {
  // Plain-text "key: value" block so an operator can read it
  // without a JSON parser and so the 6.3 smoke test can grep
  // either line. Multi-line so the migration set has room to
  // grow without overflowing a terminal.
  const lines = [
    `Supported opencode version range: ${SUPPORTED_VERSION_RANGE}`,
    `Pinned data_migration set: ${[...SUPPORTED_MIGRATION_SET].join(', ')}`,
    '',
  ];
  process.stdout.write(lines.join('\n'));
}

function printOperatorSummary({ sessionCount, mdPath, jsonPath }) {
  // Mirrors memory-sync's print_operator_summary shape: header
  // line + key/value detail lines. Both file paths surface
  // verbatim so the operator can `cat` or `open` directly from
  // the terminal without re-deriving the XDG path. When a path
  // is null (override mode wrote only one format) we surface
  // "(not written)" so the operator knows the slot is intentional,
  // not a bug.
  const lines = [
    'opencode-cost-report: report written',
    `  sessions in scope: ${sessionCount}`,
    `  markdown: ${mdPath !== null && mdPath !== undefined ? mdPath : '(not written)'}`,
    `  json:     ${jsonPath !== null && jsonPath !== undefined ? jsonPath : '(not written)'}`,
    '',
  ];
  process.stdout.write(lines.join('\n'));
}

function mapErrorToExitCode(err) {
  // Order matters: ArgumentError and SchemaDriftError are the two
  // typed errors we recognise unambiguously. FileWriterError is
  // also typed but ENOENT shape on a *read* (Reader.open) takes
  // precedence over the FileWriterError check (which only fires on
  // write paths anyway). The default branch — exit 5 — is for
  // programming errors (INVARIANT throws, TypeErrors, etc.) which
  // are not the operator's fault and should be filed as bugs.
  if (err instanceof ArgumentError) return 1;
  if (err instanceof SchemaDriftError) return 3;
  if (err instanceof FileWriterError) return 4;
  // Missing-DB shape: SqliteReader.open wraps better-sqlite3's
  // SqliteError ENOENT (or any open failure) into an Error
  // carrying `.dbPath` and the original cause. We use the
  // presence of `.dbPath` as the signal — it's an own-property
  // set explicitly in open()'s catch — rather than checking err.code
  // directly, because better-sqlite3 emits 'SQLITE_CANTOPEN' rather
  // than 'ENOENT' for missing files even though the design's
  // Error Categories table says "ENOENT on Reader.open".
  if (err && typeof err === 'object' && typeof err.dbPath === 'string') {
    return 2;
  }
  return 5;
}

function writeStderrTrailer(err, exitCode) {
  // One-line `[<code>] <action>: <message>` trailer. The action
  // label is operator-facing and stable across runs so wrapping
  // scripts can grep on it. The message is whatever the error
  // surfaced — the inner classes have already shaped it to be
  // actionable, so we don't trim or re-format here.
  let action;
  switch (exitCode) {
    case 1:
      action = 'bad argument';
      break;
    case 2:
      action = 'missing opencode database';
      break;
    case 3:
      action = 'schema drift';
      break;
    case 4:
      action = 'I/O error';
      break;
    case 5:
    default:
      action = 'internal error';
      break;
  }
  const msg = err && err.message ? err.message : String(err);
  // First line: short, greppable trailer. Subsequent lines: full
  // error message so the operator gets the recovery hint that the
  // typed errors above already carry without us re-stitching it
  // into a single very-long line.
  process.stderr.write(`[${exitCode}] ${action}: ${msg.split('\n', 1)[0]}\n`);
  if (msg.includes('\n')) {
    // Surface the rest of the message verbatim so SchemaDriftError's
    // multi-line recovery hint (and FileWriterError's path/operation
    // detail when richer) reaches the operator.
    const tail = msg.slice(msg.indexOf('\n') + 1);
    if (tail.length > 0) {
      process.stderr.write(`${tail}\n`);
    }
  }
}

function main(argv) {
  let exitCode = 0;
  let reader = null;
  try {
    const parsed = new ArgumentParser().parse(argv);

    if (parsed.action === 'help') {
      printHelp();
      return 0;
    }
    if (parsed.action === 'supported-opencode-version') {
      printSupportedVersion();
      return 0;
    }
    // parsed.action === 'report'

    // ── Open the source DB ──────────────────────────────────────
    // resolveOpencodeDbPath consults OPENCODE_DB_PATH first, then
    // falls back to ${XDG_DATA_HOME:-$HOME/.local/share}/opencode/
    // opencode-stable.db per design.md path conventions.
    const dbPath = resolveOpencodeDbPath();
    reader = new SqliteReader();
    reader.open(dbPath);

    // ── Build the selector + iterate root sessions ──────────────
    const filter = SessionSelector.fromParsedArgs(parsed);

    // ── Wire the per-run components ─────────────────────────────
    // Each component holds no cross-session state so a single
    // instance per run is correct; the AttributionEngine
    // consumes the reader + aggregator + tokenizer in its
    // attributeSession() per-call path.
    //
    // Task 5.1: PricingTable is built once at startup and passed
    // into AttributionEngine as the fourth constructor argument
    // (design.md §PricingTable Implementation Notes). Path
    // resolution order:
    //   1. $OPENCODE_COST_PRICING_PATH — set by the Nix wrapper
    //      (task 1.3) in production; satisfies R3.1 "bundled at
    //      install time".
    //   2. <script-dir>/opencode-cost-report-pricing.json — the
    //      checked-in dev/test fallback so direct invocations
    //      (integration tests, ad-hoc `node scripts/...`) work
    //      without the wrapper.
    //   3. Otherwise: throw a clear error naming both probes so
    //      operators know exactly which knob to set.
    const pricingPath = resolvePricingPath();
    const pricingTable = new PricingTable(pricingPath);
    const aggregator = new SubagentAggregator(reader);
    const tokenizer = new TokenizerSplitter();
    const engine = new AttributionEngine(
      reader,
      aggregator,
      tokenizer,
      pricingTable,
    );

    const attributions = [];
    for (const session of reader.rootSessionsMatching(filter)) {
      attributions.push(engine.attributeSession(session));
    }

    // ── Assemble + serialize the report ─────────────────────────
    // generatedAt is captured once and reused for both the
    // assembler's disclaimer interpolation AND the FileWriter's
    // filename stem so the operator sees one consistent timestamp.
    // The JSON serializer ignores it (R6.AC3 byte-identical
    // guarantee); the MD serializer surfaces it in the header.
    const generatedAt = new Date();
    // Task 6.3: ReportAssembler now accepts a PricingTable so the
    // v2 emission path can surface pin metadata in every report
    // (`report.pricing = { pinDate, pinSource, pinVersion? }`).
    // pricingTable is already in scope from the per-run wiring
    // above (line ~4662) and is the same instance that flows into
    // AttributionEngine — a single source of truth for the pin.
    const assembler = new ReportAssembler(pricingTable);
    const contentLoader = parsed.includeContent
      ? (sessionId) => ({
          messages: [...reader.messagesOfSession(sessionId)],
          parts: [...reader.partsOfSession(sessionId)],
        })
      : null;
    const report = assembler.assemble(attributions, {
      includeContent: parsed.includeContent,
      contentLoader,
      generatedAt,
      supportedOpencodeVersionRange: SUPPORTED_VERSION_RANGE,
    });
    const serializer = new ReportSerializer();
    const markdown = serializer.formatMarkdown(report, { generatedAt });
    const json = serializer.formatJson(report);

    // ── Write to disk ───────────────────────────────────────────
    // outputOverride flips the writer into single-file mode and
    // skips the last-N prune; default-path mode writes both
    // formats under $XDG_STATE_HOME/opencode-cost-diagnosis/reports.
    const writer = new FileWriter({
      outputOverride: parsed.outputOverride,
    });
    const { mdPath, jsonPath } = writer.write({
      markdown,
      json,
      generatedAt,
    });

    // ── Operator summary ────────────────────────────────────────
    printOperatorSummary({
      sessionCount: report.sessionCount,
      mdPath,
      jsonPath,
    });

    return 0;
  } catch (err) {
    exitCode = mapErrorToExitCode(err);
    writeStderrTrailer(err, exitCode);
    return exitCode;
  } finally {
    // close() is safe before open() and idempotent across multiple
    // calls (see SqliteReader.close), so we don't need to track
    // whether open() succeeded. The only way reader stays null is
    // if we exited via the help / supported-opencode-version
    // short-circuits, in which case there's nothing to close.
    if (reader !== null) {
      try {
        reader.close();
      } catch {
        // Best-effort: a close() failure during error cleanup
        // shouldn't mask the original error in the trailer above.
      }
    }
  }
}

if (require.main === module) {
  process.exit(main(process.argv.slice(2)));
}

module.exports = {
  SqliteReader,
  SchemaDriftError,
  PricingTable,
  SubagentAggregator,
  TokenizerSplitter,
  AttributionEngine,
  FileWriter,
  FileWriterError,
  ReportAssembler,
  ReportSerializer,
  ArgumentParser,
  ArgumentError,
  SessionSelector,
  SUPPORTED_VERSION_RANGE,
  SUPPORTED_MIGRATION_SET,
  main,
  // v2 additions (task 1.5): constants + drift fallback helper.
  // Exposed for unit-test reach; production wiring lands in
  // tasks 2.x / 3.x / 4.x / 5.x.
  PER_BUCKET_COST_KEYS,
  CACHED_READ_SUB_BUCKET_KEYS,
  COST_INVARIANT_TOLERANCE_PCT,
  COST_INVARIANT_TOLERANCE_FLOOR_USD,
  SUBAGENT_NULL_AGENT_LABEL,
  SUBAGENT_BELOW_THRESHOLD_LABEL,
  SUBAGENT_BELOW_THRESHOLD_PCT,
  SUBAGENT_BELOW_THRESHOLD_CHILD_FLOOR,
  TOOL_BELOW_THRESHOLD_LABEL,
  TOOL_BELOW_THRESHOLD_PCT,
  MARKER_UNRELIABLE_SENTINEL,
  MARKER_BY_STRUCTURE,
  SYSTEM_PROMPT_MARKER,
  AGENTS_MD_MARKER,
  MCP_TOOL_SCHEMAS_MARKER,
  ACCUMULATED_HISTORY_MARKER,
  ACCUMULATED_TOOL_OUTPUTS_MARKER,
  makeNullCostShape,
  // v2 cost-compute feature flag (task 5.2). Default OFF; flip ON
  // in unit tests via `setV2CostComputeEnabled(true)` and reset
  // to false in a `finally`. See the flag declaration for the
  // rationale and removal plan.
  setV2CostComputeEnabled,
  // v2 additions (task 6.3): the extended tokenizer-affected
  // bucket list used by the assembler when the v2 flag is ON.
  // Exported so unit tests can spot-check membership without
  // re-importing the underlying CACHED_READ_SUB_BUCKET_KEYS
  // constant.
  TOKENIZER_AFFECTED_BUCKETS_V2,
};
