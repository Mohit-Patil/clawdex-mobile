/**
 * Clawdex approval gate for the pi coding agent.
 *
 * Pi's RPC protocol has no native tool-permission request. This extension adds one:
 * before any mutating tool runs, it asks for confirmation via `ctx.ui.confirm(...)`.
 * In pi RPC mode that confirm surfaces on stdout as
 *   {"type":"extension_ui_request","id":"<uuid>","method":"confirm","title":...,"message":...}
 * and blocks until the client writes back
 *   {"type":"extension_ui_response","id":"<uuid>","confirmed":true|false}
 *
 * The Clawdex bridge intercepts that request, emits `bridge/approval.requested` to the
 * mobile app (driving the Approve/Deny push notification), and feeds the user's decision
 * back as the `extension_ui_response`. A `false`/timeout result blocks the tool.
 *
 * Load it when spawning pi:  pi --mode rpc --extension <path>/clawdex-approval.ts
 *
 * The types below are a minimal structural subset of pi's ExtensionAPI
 * (@mariozechner/pi-coding-agent `core/extensions/types`). They are intentionally local
 * so the extension is self-contained and needs no build dependency; pi passes the real,
 * structurally-compatible objects at runtime.
 */

interface ToolCallEvent {
  type: "tool_call";
  toolCallId: string;
  toolName: string;
  /** Mutable tool arguments. Shape varies per tool. */
  input: Record<string, unknown>;
}

interface ToolCallEventResult {
  /** Block tool execution. */
  block?: boolean;
  reason?: string;
}

interface ExtensionUIContext {
  /** Resolves true if confirmed, false on decline or timeout. */
  confirm(title: string, message: string, opts?: { timeout?: number }): Promise<boolean>;
  notify(message: string, type?: "info" | "warning" | "error"): void;
}

interface ExtensionContext {
  ui: ExtensionUIContext;
  hasUI: boolean;
  cwd: string;
}

type ToolCallHandler = (
  event: ToolCallEvent,
  ctx: ExtensionContext,
) => Promise<ToolCallEventResult | void> | ToolCallEventResult | void;

interface ExtensionAPI {
  on(event: "tool_call", handler: ToolCallHandler): void;
}

/**
 * Read-only tools never need approval. Everything else (bash, edit, write, and any
 * unknown/custom tool) is gated — safe by default: a tool we don't recognize prompts.
 */
const READ_ONLY_TOOLS = new Set<string>(["read", "grep", "find", "ls", "glob"]);

/** Optional comma-separated allowlist of tool names to never gate (e.g. PI_APPROVAL_ALLOW="bash"). */
function autoAllowedTools(): Set<string> {
  const raw = (globalThis as { process?: { env?: Record<string, string | undefined> } }).process?.env
    ?.PI_APPROVAL_ALLOW;
  if (!raw) {
    return new Set();
  }
  return new Set(
    raw
      .split(",")
      .map((entry) => entry.trim().toLowerCase())
      .filter((entry) => entry.length > 0),
  );
}

function asString(value: unknown): string | undefined {
  return typeof value === "string" && value.length > 0 ? value : undefined;
}

function clamp(text: string, max = 500): string {
  const collapsed = text.replace(/\s+/g, " ").trim();
  return collapsed.length > max ? `${collapsed.slice(0, max - 1)}…` : collapsed;
}

/** Build a human-readable summary of what the tool is about to do. */
function describe(toolName: string, input: Record<string, unknown>): string {
  switch (toolName.toLowerCase()) {
    case "bash": {
      const command = asString(input.command) ?? asString(input.cmd);
      return command ? `Run: ${clamp(command)}` : "Run a shell command.";
    }
    case "edit":
    case "write":
    case "multiedit":
    case "multi_edit": {
      const path = asString(input.path) ?? asString(input.file_path) ?? asString(input.filePath);
      return path ? `Modify file: ${path}` : "Modify a file.";
    }
    default: {
      try {
        const json = JSON.stringify(input);
        return json && json !== "{}" ? `Arguments: ${clamp(json)}` : "No arguments.";
      } catch {
        return "Run this tool.";
      }
    }
  }
}

export default function (pi: ExtensionAPI): void {
  const allowlist = autoAllowedTools();

  pi.on("tool_call", async (event, ctx): Promise<ToolCallEventResult | void> => {
    const name = event.toolName.toLowerCase();

    // Read-only and explicitly-allowed tools run without prompting.
    if (READ_ONLY_TOOLS.has(name) || allowlist.has(name)) {
      return;
    }

    // No UI to ask through — fail safe by blocking rather than silently executing.
    if (!ctx.hasUI) {
      return { block: true, reason: "No approver connected (Clawdex)" };
    }

    const title = `Approve ${event.toolName}?`;
    const message = describe(event.toolName, event.input);

    let approved = false;
    try {
      approved = await ctx.ui.confirm(title, message);
    } catch {
      approved = false;
    }

    if (!approved) {
      return { block: true, reason: "Denied from Clawdex Mobile" };
    }
    return;
  });
}
