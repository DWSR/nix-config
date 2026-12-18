// Project-local Pi extension: run the repository's prek hooks after any tool
// that may have changed files. Passes the dirty file set so nixfmt and friends
// act on the actual edits; failures are appended to the tool result so the
// agent sees and fixes them before a commit or PR.
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

const MUTATING_TOOLS = new Set(["edit", "write", "bash"]);

function parsePorcelain(output: string): string[] {
  const entries = output.split("\0").filter(Boolean);
  const files: string[] = [];
  for (let i = 0; i < entries.length; i++) {
    const entry = entries[i];
    const status = entry.slice(0, 2);
    files.push(entry.slice(3));
    // Renames/copies carry their original path as the next NUL record.
    if (status.includes("R") || status.includes("C")) i++;
  }
  return files;
}

export default function prekPostTool(pi: ExtensionAPI): void {
  pi.on("tool_result", async (event, ctx) => {
    if (event.isError || !MUTATING_TOOLS.has(event.toolName)) return;

    const root = await pi.exec("git", ["rev-parse", "--show-toplevel"], {
      cwd: ctx.cwd,
      signal: ctx.signal,
    });
    if (root.code !== 0) return;
    const repoRoot = root.stdout.trim();

    const status = await pi.exec("git", ["status", "--porcelain=v1", "-z"], {
      cwd: repoRoot,
      signal: ctx.signal,
    });
    if (status.code !== 0) return;
    const files = parsePorcelain(status.stdout);
    if (files.length === 0) return;

    const result = await pi.exec("prek", ["run", "--files", ...files], {
      cwd: repoRoot,
      signal: ctx.signal,
      timeout: 120_000,
    });
    if (result.code === 0 || ctx.signal?.aborted) return;

    const output = [result.stdout, result.stderr].filter((line) => line.trim()).join("\n");
    const text = `prek failed (exit ${result.code}):\n${output}`;
    return {
      isError: true,
      content: [...event.content, { type: "text", text }],
    };
  });
}
