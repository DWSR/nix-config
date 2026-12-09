import { it } from "node:test"
import { strict as assert } from "node:assert"
import { SessionCompactionPlugin } from "../../../modules/opencode-plugins/session-compaction.ts"

process.env.SESSION_COMPACTION_THRESHOLD_TOKENS = "100"
process.env.SESSION_COMPACTION_COOLDOWN_MINUTES = "30"

it("compacts with OpenCode's native summarizer after the token threshold", async () => {
  const sessionID = "ses_automatic_native"
  const summaries: unknown[] = []
  const logs: Array<{ message: string; extra?: Record<string, unknown> }> = []
  let onSummarize: () => Promise<void>
  const client = {
    session: {
      get: async () => ({ data: { time: {} } }),
      summarize: async (params: unknown) => {
        summaries.push(params)
        if (summaries.length === 1) await onSummarize()
        return { data: true }
      },
    },
    app: {
      log: async ({ body }: { body: { message: string; extra?: Record<string, unknown> } }) => {
        logs.push(body)
        return true
      },
    },
    tui: { showToast: async () => true },
  }
  const hooks = await SessionCompactionPlugin({ client } as unknown as Parameters<typeof SessionCompactionPlugin>[0])
  const eventHook = hooks.event
  assert.ok(eventHook)
  const emit = (type: string, properties: unknown) =>
    eventHook({ event: { type, properties } } as Parameters<typeof eventHook>[0])
  const update = (id: string) => emit("message.updated", {
    info: {
      id, sessionID, role: "assistant", providerID: "fixture-provider", modelID: "fixture-model",
      tokens: { input: 100, output: 20, reasoning: 0, cache: { read: 200, write: 0 } },
    },
  })

  // The native request can publish more messages and its completion before returning.
  onSummarize = async () => {
    await update("msg_during_compaction")
    await emit("session.compacted", { sessionID })
  }

  assert.equal("experimental.session.compacting" in hooks, false)
  await emit("session.created", { info: { id: sessionID } })
  assert.deepEqual(summaries, [])
  await update("msg_automatic_native")
  await update("msg_after_compaction")
  await emit("session.idle", { sessionID })

  assert.deepEqual(summaries, [{
    path: { id: sessionID },
    body: { providerID: "fixture-provider", modelID: "fixture-model" },
    throwOnError: true,
  }])
  assert.ok(logs.some(({ message, extra }) =>
    message === "compaction triggered" &&
    extra?.trigger === "automatic" &&
    extra?.reason === "tokens_exceeded:300",
  ))

  assert.ok(logs.some(({ message, extra }) =>
    message === "session compacted" && extra?.trigger === "automatic",
  ))
  assert.ok(logs.some(({ message, extra }) =>
    message === "compaction suppressed" && String(extra?.reason).startsWith("in_cooldown:"),
  ))
  assert.ok(logs.some(({ message }) => message === "session idle"))
})
