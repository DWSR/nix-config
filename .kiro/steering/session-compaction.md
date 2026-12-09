# Session compaction operator guide

`updated_at`: 2026-12-09.

`programs.session-compaction` installs an OpenCode plugin that triggers native
summarization after a session crosses a token or wall-clock threshold. The
personal macOS profile enables it. AgentMemory captures session activity
independently; the plugin does not add external context to OpenCode's summary.
After applying a new Home Manager generation, quit and restart OpenCode to
load the new plugin and wrapper settings.

## Automatic and manual triggers

The plugin checks each `message.updated` event. It sums the distinct assistant
messages' `input + cache.read` tokens; updates to the same message replace the
previous snapshot. A session with zero LLM turns never compacts automatically.
The default thresholds are 500,000 tokens or 24 hours since session start (or
the last compaction). A 30-minute cooldown prevents repeated automatic
compactions. Disable either threshold by setting its option to `null`.

Use the TUI's built-in `/compact` before a large phase or when the automatic
cooldown or a high threshold delays compaction. It calls OpenCode's native
summarizer directly and is logged by the plugin as `external`.

The managed `compact` command also supports clients that emit a
`command.executed` event. On that path the plugin bypasses the automatic
cooldown, refuses zero observed turns with “Nothing to compact,” and otherwise
logs the trigger as `manual`. Plugin-initiated requests use the provider and
model from the last observed assistant message. The `session.compacted` event
resets the wall-clock anchor and records the completion.

## Inspect a compaction

OpenCode writes plugin `client.app.log` entries under
`$XDG_DATA_HOME/opencode/log/`, or `~/.local/share/opencode/log/` by default.
Search for the messages below and the matching `sessionID`. OpenCode 1.19.0
renders the `extra` fields alongside the message in its text logs.

| Message | Relevant fields | Meaning |
| --- | --- | --- |
| `self-check passed` / `self-check failed` | `extra.missing` on failure | Startup check of the required SDK methods; failure disables the plugin for this process. |
| `session started` | Thresholds, cooldown, subagent policy | Configuration in effect at session creation. |
| `compaction triggered` | `trigger`, `reason`, `timestamp` | The native summarizer accepted the plugin's request. |
| `session compacted` | `trigger` | A completed compaction, attributed to `automatic`, `manual`, or `external`. |
| `compaction suppressed` | `reason` | Threshold/cooldown/zero-turn guard prevented an attempt. |
| `session idle` | `turnCount`, `totalInputTokens`, `wallTimeMillis` | Current session totals. |
| `session-compaction error` | `errorMessage`, `context` | A compaction or handler failed. |

`external` means OpenCode compacted without a plugin-initiated attempt, such as
through its TUI command or keybind. Suppression reasons include `in_cooldown:<N>s_remaining`,
`zero_turns`, `zero_turns_manual`, `tokens_disabled`, `wall_time_disabled`,
and `no_threshold_met`. The latter is emitted on each below-threshold update;
exclude it when looking for actionable suppressions.

## Home Manager options

All options are under `programs.session-compaction`:

| Option | Default | Purpose |
| --- | --- | --- |
| `enable` | `false` | Install the plugin and managed `compact` command. The personal profile enables it through the common module. |
| `thresholdTokens` | `500000` | Cumulative `input + cache.read` token threshold. |
| `thresholdWallTimeHours` | `24` | Hours since session start or most recent compaction. |
| `cooldownMinutes` | `30` | Minimum gap between automatic compactions. |
| `watchSubagents` | `false` | Apply automatic threshold logic to subagent sessions. |
| `subagentAllowlist` | `null` | With `watchSubagents=true`, `null` matches any, `[]` matches none, and a list matches named agents. |

For threshold tuning, compare `accumulatedToolOutputsCached`,
`accumulatedHistoryCached`, `cachedWrite`, and `cost.total` in
`opencode-cost-report` before and after representative sessions. Frequent
operator-triggered compactions suggest lowering automatic thresholds; high
`cachedWrite` after frequent compactions suggests increasing the token
threshold or cooldown. Record each retune iteration and refer to
`.kiro/specs/session-compaction/design.md` §Testing Strategy for the original
replay and outlier-cap procedures.

## Cooldown persistence

The automatic cooldown uses the newest of `Session.time.compacting`, the
plugin's most recent compaction observation, and its latest request failure.
The local timestamps are lost on restart; an SDK timestamp still applies when
OpenCode provides one. While a native request is active, the plugin suppresses
overlapping requests. Completion resets elapsed wall time; cumulative token
totals remain intact. See the [compaction implementation][implementation].

[implementation]: ../../flakes/opencode/modules/session-compaction-internal/session-compaction-impl.ts
