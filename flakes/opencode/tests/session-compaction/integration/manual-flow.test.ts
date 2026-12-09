import { it } from "node:test"
import { strict as assert } from "node:assert"
import { SessionCompactionPlugin } from "../../../modules/opencode-plugins/session-compaction.ts"

// Keep the automatic threshold out of the manual scenario.
process.env.SESSION_COMPACTION_THRESHOLD_TOKENS = "100000"

async function harness(accepted = true) {
  const summaries: string[] = []
  const toasts: Array<{ message: string; variant: string }> = []
  const logs: Array<{ message: string; extra?: Record<string, unknown> }> = []
  const client = {
    session: {
      get: async () => ({ data: { time: {} } }),
      summarize: async ({ path }: { path: { id: string } }) => {
        summaries.push(path.id)
        return { data: accepted }
      },
    },
    app: {
      log: async ({ body }: { body: { message: string; extra?: Record<string, unknown> } }) => {
        logs.push(body)
        return true
      },
    },
    tui: {
      showToast: async ({ body }: { body: { message: string; variant: string } }) => {
        toasts.push(body)
        return true
      },
    },
  }
  const { event } = await SessionCompactionPlugin({ client } as unknown as Parameters<typeof SessionCompactionPlugin>[0])
  assert.ok(event)
  const emit = (type: string, properties: unknown) =>
    event({ event: { type, properties } } as Parameters<typeof event>[0])
  return { emit, summaries, toasts, logs }
}

function messageUpdate(sessionID: string) {
  return {
    info: {
      id: "msg_manual_native",
      sessionID,
      role: "assistant",
      providerID: "fixture-provider",
      modelID: "fixture-model",
      tokens: {
        input: 10,
        output: 5,
        reasoning: 0,
        cache: { read: 10, write: 0 },
      },
    },
  }
}

it("the compact command event calls the native summarizer independently of the automatic threshold", async () => {
  const sessionID = "ses_manual_native"
  const { emit, summaries, toasts, logs } = await harness()

  await emit("session.created", { info: { id: sessionID } })
  await emit("message.updated", messageUpdate(sessionID))
  assert.deepEqual(summaries, [], "below-threshold update must not compact")

  await emit("command.executed", { name: "unrelated", sessionID, arguments: "", messageID: "msg_manual_native" })
  assert.deepEqual(summaries, [], "unrelated commands must not compact")
  await emit("command.executed", { name: "compact", sessionID, arguments: "", messageID: "msg_manual_native" })
  assert.deepEqual(summaries, [sessionID])
  assert.deepEqual(toasts, [])

  await emit("session.compacted", { sessionID })
  assert.ok(logs.some(({ message, extra }) =>
    message === "session compacted" && extra?.sessionID === sessionID && extra?.trigger === "manual",
  ))
})

it("the compact command event refuses a zero-turn session with an informational toast", async () => {
  const sessionID = "ses_manual_zero_turn"
  const { emit, summaries, toasts, logs } = await harness()

  await emit("session.created", { info: { id: sessionID } })
  await emit("command.executed", { name: "compact", sessionID, arguments: "", messageID: "msg_manual_zero_turn" })

  assert.deepEqual(summaries, [])
  assert.deepEqual(toasts, [{ message: "Nothing to compact.", variant: "info" }])
  assert.ok(logs.some(({ message, extra }) =>
    message === "compaction suppressed" && extra?.reason === "zero_turns_manual",
  ))
})

it("a rejected native request reports failure and leaves no manual attribution", async () => {
  const sessionID = "ses_manual_rejected"
  const { emit, summaries, toasts, logs } = await harness(false)

  await emit("session.created", { info: { id: sessionID } })
  await emit("message.updated", messageUpdate(sessionID))
  await emit("command.executed", { name: "compact", sessionID, arguments: "", messageID: "msg_manual_native" })

  assert.deepEqual(summaries, [sessionID])
  assert.deepEqual(toasts, [{ message: "OpenCode did not accept compaction.", variant: "error" }])
  assert.equal(logs.some(({ message }) => message === "compaction triggered"), false)

  await emit("session.compacted", { sessionID })
  assert.ok(logs.some(({ message, extra }) =>
    message === "session compacted" && extra?.trigger === "external",
  ))
})
