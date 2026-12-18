import assert from "node:assert/strict";
import path from "node:path";
import test from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

const testsDir = path.dirname(fileURLToPath(import.meta.url));
const extensionPath = path.join(testsDir, "../../.pi/extensions/prek-post-tool.ts");
const { default: prekPostTool } = await import(pathToFileURL(extensionPath).href);

function makePi({ status = "", prekCode = 0 } = {}) {
  const handlers = {};
  const calls = [];
  const pi = {
    on(name, handler) {
      handlers[name] = handler;
    },
    async exec(command, args) {
      calls.push([command, ...args]);
      if (command === "git" && args[0] === "rev-parse") {
        return { code: 0, stdout: "/repo\n", stderr: "" };
      }
      if (command === "git" && args[0] === "status") {
        return { code: 0, stdout: status, stderr: "" };
      }
      return { code: prekCode, stdout: prekCode ? "bad hook\n" : "", stderr: "" };
    },
  };
  prekPostTool(pi);
  return { handlers, calls };
}

test("runs prek on dirty files after a mutating tool", async () => {
  const { handlers, calls } = makePi({ status: " M flakes/a.nix\0?? new.nix\0" });
  const result = await handlers.tool_result(
    { toolName: "edit", isError: false, content: [] },
    { cwd: "/repo/sub" },
  );
  assert.equal(result, undefined);
  assert.deepEqual(calls.at(-1), [
    "prek",
    "run",
    "--files",
    "flakes/a.nix",
    "new.nix",
  ]);
});

test("skips non-mutating, errored, and clean results", async () => {
  for (const event of [
    { toolName: "read", isError: false, content: [] },
    { toolName: "edit", isError: true, content: [] },
  ]) {
    const { handlers, calls } = makePi({ status: " M a.nix\0" });
    const result = await handlers.tool_result(event, { cwd: "/repo" });
    assert.equal(result, undefined);
    assert.deepEqual(calls, []);
  }

  const { handlers, calls } = makePi({ status: "" });
  const result = await handlers.tool_result(
    { toolName: "write", isError: false, content: [] },
    { cwd: "/repo" },
  );
  assert.equal(result, undefined);
  assert.equal(
    calls.some(([command]) => command === "prek"),
    false,
  );
});

test("reports prek failures in the tool result", async () => {
  const { handlers } = makePi({ status: " M a.nix\0", prekCode: 1 });
  const result = await handlers.tool_result(
    { toolName: "bash", isError: false, content: [{ type: "text", text: "ok" }] },
    { cwd: "/repo" },
  );
  assert.equal(result.isError, true);
  assert.match(result.content.at(-1).text, /prek failed \(exit 1\).*bad hook/s);
});
