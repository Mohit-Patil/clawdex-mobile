#!/usr/bin/env node
// Deterministic stand-in for a model provider. No dependencies, no network, no credentials.
//
//   POST /v1/responses          OpenAI Responses API, SSE   (codex, wire_api = "responses")
//   POST /v1/chat/completions   OpenAI Chat Completions, SSE (opencode through @ai-sdk/openai-compatible)
//   GET  /v1/models             two fake models
//   GET  /health                {"ok":true}
//   POST /api/accounts/deviceauth/{usercode,token}, /oauth/token    fake ChatGPT device-code issuer (codex:
//                               CODEX_APP_SERVER_LOGIN_ISSUER=http://127.0.0.1:<port>); approves after MOCK_DEVICE_POLLS polls (default 2)
//   GET  */wham/usage           fake ChatGPT account limits (codex: chatgpt_base_url)
//   GET  /requests              every model request received so far (JSON array), for assertions
//   POST /reset                 forget recorded requests
//
// Usage: node server.mjs [--port 0] [--exit-with-stdin] [--tls]
//        prints one line of JSON on stdout when ready: {"port":12345,"baseUrl":"http://127.0.0.1:12345/v1"}
//        --tls also serves the same routes on https://localhost:<tlsPort> with a throwaway CA made by openssl(1) and adds
//        {"tlsPort","tlsUrl","caFile"}. Codex accepts only an https chatgpt_base_url after a ChatGPT login; pass caFile
//        to the agent as SSL_CERT_FILE.
//
// How a reply is chosen (stateless, computed from the request alone):
//   * the newest user message that contains `mock:<script>` picks the script; the text after the name is `$ARG`
//   * the step is the number of tool results after that user message, so each tool round trip advances one step
//   * a user message may also carry an inline script:  mock:inline [[{"text":"hi"}],[...]]
//   * no directive -> the server answers "pong" (or echoes a title for title-generation requests)
// A step is an array of parts, see README.md for the vocabulary.
import { createServer } from "node:http";
import { createServer as createTlsServer } from "node:https";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import * as zlib from "node:zlib"; // zstd exists since Node 22.15; only needed when an agent compresses its requests
import { scripts } from "./scripts.mjs";

const argv = process.argv.slice(2);
const opt = (name, dflt) => {
  const i = argv.indexOf(`--${name}`);
  return i >= 0 ? argv[i + 1] : dflt;
};
const requests = [];
let seq = 0;
const uid = (p) => `${p}_mock_${(++seq).toString(36).padStart(4, "0")}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// reading the request
const textOf = (content) =>
  typeof content === "string"
    ? content
    : Array.isArray(content)
      ? content.map((c) => c.text ?? c.encrypted_content ?? "").join("\n")
      : "";

/** -> [{ role, text, isToolResult }] in order, for both dialects */
function history(body) {
  if (Array.isArray(body.messages)) {
    return body.messages.map((m) => ({
      role: m.role,
      text: textOf(m.content),
      isToolResult: m.role === "tool",
    }));
  }
  const input =
    typeof body.input === "string"
      ? [{ type: "message", role: "user", content: body.input }]
      : (body.input ?? []);
  return input.map((i) => ({
    // codex delivers a subagent's task as an `agent_message` item: for the child that is its user prompt
    role:
      i.type === "agent_message" && /Message Type: NEW_TASK/.test(textOf(i.content))
        ? "user"
        : (i.role ?? i.type),
    text:
      i.type === "message" || i.type === "agent_message" || i.role
        ? textOf(i.content)
        : textOf(i.output),
    isToolResult: /_output$/.test(i.type ?? ""),
  }));
}

/** Tool definitions, flattened. Newer codex models get them as an `additional_tools` input item instead of `tools`. */
function toolDefs(body) {
  const lists = [
    body.tools ?? [],
    ...(Array.isArray(body.input)
      ? body.input.filter((i) => i.type === "additional_tools").map((i) => i.tools ?? [])
      : []),
  ];
  const out = [];
  for (const t of lists.flat()) {
    if (t.type === "namespace")
      for (const s of t.tools ?? []) out.push({ ...s, namespace: t.name });
    else out.push(t.function ? { ...t.function, type: t.type } : t);
  }
  return out;
}
function toolNames(body) {
  const names = [];
  for (const t of toolDefs(body)) {
    names.push(t.name ?? t.type);
    if (t.name === "exec" && t.type === "custom")
      for (const m of (t.description ?? "").matchAll(/^### `([^`]+)`/gm))
        names.push(`exec:${m[1]}`);
  }
  return names;
}
/** codex "code mode": the only direct shell tool is a custom tool `exec` that runs JavaScript calling tools.* */
const codeMode = (body) => toolDefs(body).some((t) => t.name === "exec" && t.type === "custom");

/** Side requests that agents make on their own: titles, suggestions, compaction, auto review. */
function sideRequest(body, h) {
  const schema = body.text?.format?.schema ?? body.response_format?.json_schema?.schema;
  const props = schema?.properties;
  const last = h.filter((x) => x.role === "user").at(-1)?.text ?? "";
  if (props && "title" in props)
    return { name: "side:title", text: JSON.stringify({ title: "Mock title" }) };
  if (
    (props && "suggestion" in props) ||
    /app-generated request for a suggested next user message/.test(last)
  )
    return {
      name: "side:suggestion",
      text: JSON.stringify({ suggestion: process.env.MOCK_SUGGESTION ?? null }),
    };
  // opencode 2: compaction must follow its template, a goal is judged by a reviewer request, titles come from a separate request
  if (
    /into a structured summary that will be given to another agent|did not fill in the required summary template/.test(
      last,
    )
  )
    return {
      name: "side:compaction",
      text: "## Objective\n- Mock objective\n\n## Requirements\n- (none)\n\n## Decisions\n- (none)\n\n## Work State\n### Completed\n- Mock work\n\n### Active\n- (none)\n\n### Blocked\n- (none)\n\n## Next Move\n1. (none)\n\n## Relevant Files\n(none)\n\n## Important Context\n- (none)\n",
    };
  if (/You are now the reviewer for the session's goal/.test(last)) {
    const verdict =
      process.env.MOCK_GOAL ??
      (h.filter((x) => x.role === "assistant").length >= 2 ? "done" : "continue");
    return {
      name: "side:goal-review",
      text: JSON.stringify({
        verdict,
        reason: `mock verdict ${verdict}`,
        ...(verdict === "continue" ? { next_step: "mock next step" } : {}),
      }),
    };
  }
  if (/^You name conversations so the user can find them/.test(h[0]?.text ?? ""))
    return { name: "side:title", text: "Mock title" };
  if (/CONTEXT CHECKPOINT COMPACTION/.test(last))
    return { name: "side:compaction", text: "Mock summary of the conversation so far." };
  if (props && ("risk_level" in props || "outcome" in props)) {
    // codex auto review ("guardian"): MOCK_GUARDIAN=deny makes it reject
    const deny =
      process.env.MOCK_GUARDIAN === "deny" || /mock-deny/.test(h.map((x) => x.text).join("\n"));
    const all = {
      risk_level: deny ? "high" : "low",
      user_authorization: deny ? "low" : "high",
      outcome: deny ? "deny" : "allow",
      rationale: deny ? "Mock reviewer denied this." : "Mock reviewer allowed this.",
      risk_score: deny ? 95 : 5,
      evidence: [],
    };
    return {
      name: "side:guardian",
      text: JSON.stringify(Object.fromEntries(Object.entries(all).filter(([k]) => k in props))),
    };
  }
  if (props)
    return {
      name: "side:unknown-schema",
      text: JSON.stringify(Object.fromEntries(Object.keys(props).map((k) => [k, null]))),
    };
  if (
    /generate a (short |brief )?title|title generator/i.test(
      h
        .map((x) => x.text)
        .join("\n")
        .slice(0, 4000),
    ) &&
    !toolDefs(body).length
  )
    return { name: "side:title", text: "Mock title" };
  return null;
}

function choose(body) {
  const h = history(body);
  const side = sideRequest(body, h);
  if (side) return { name: side.name, step: 0, parts: [{ text: side.text, chunk: 4096 }] };
  let at = -1;
  let name = null;
  let arg = "";
  for (let i = h.length - 1; i >= 0; i--) {
    if (h[i].role !== "user") continue;
    const m = /mock:([a-z0-9-]+)[ \t]*([^\n]*)/i.exec(h[i].text);
    if (m) {
      at = i;
      name = m[1].toLowerCase();
      arg = m[2].trim();
      break;
    }
    if (at < 0) at = i; // newest user message without directive: remember, keep looking only if it is not a real prompt
    if (!/^\s*</.test(h[i].text)) break; // a real prompt without a directive -> default answer
  }
  const results = h.slice(at + 1).filter((x) => x.isToolResult);
  const step = results.length;
  let script;
  if (name === "inline") {
    try {
      script = JSON.parse(arg);
    } catch (e) {
      script = [[{ text: `bad inline script: ${e.message}` }]];
    }
  } else script = name ? (scripts[name] ?? [[{ text: `unknown mock script: ${name}` }]]) : null;
  if (!script) return { name: null, step, parts: [{ text: "pong" }] };
  if (typeof script === "function") script = script({ arg, tools: toolNames(body), step });
  // More tool results than steps (parallel calls): repeat a final text-only step, never a tool call.
  const last = script.at(-1) ?? [];
  const parts =
    script[step] ??
    (last.every((p) => p.text !== undefined || p.reasoning !== undefined || p.delayMs)
      ? last
      : [{ text: "done" }]);
  return { name, step, arg, parts, lastResult: results.at(-1)?.text };
}

// abstract tools -> the tool the agent really offers
function resolveCall(part, body) {
  const names = toolNames(body);
  const has = (n) => names.includes(n);
  if (part.js !== undefined) return { name: "exec", custom: true, input: part.js };
  if (codeMode(body)) {
    const js = codeModeSource(part);
    if (js) return { name: "exec", custom: true, input: js };
  }
  if (part.call)
    return { name: part.call, args: part.args ?? {}, custom: false, namespace: part.namespace };
  if (part.custom) return { name: part.custom, input: part.input ?? "", custom: true };
  if (part.shell !== undefined) {
    const { shell: cmd, escalate, justification, yieldMs, prefixRule } = part;
    const extra = escalate
      ? {
          sandbox_permissions: "require_escalated",
          justification: justification ?? "Mock needs to run this outside the sandbox",
          ...(prefixRule ? { prefix_rule: prefixRule } : {}),
        }
      : {};
    if (has("exec_command"))
      return {
        name: "exec_command",
        args: { cmd, ...(yieldMs ? { yield_time_ms: yieldMs } : {}), ...extra },
      };
    if (has("shell_command")) return { name: "shell_command", args: { command: cmd, ...extra } };
    if (has("shell")) {
      const codexShell = (body.tools ?? []).some(
        (t) => t.name === "shell" && t.parameters?.properties?.command?.type === "array",
      );
      return codexShell
        ? { name: "shell", args: { command: ["bash", "-lc", cmd], ...extra } }
        : { name: "shell", args: { command: cmd, description: "Run a mock command" } };
    }
    if (has("bash"))
      return { name: "bash", args: { command: cmd, description: "Run a mock command" } };
    return { name: "shell", args: { command: cmd } };
  }
  if (part.patch) {
    // a raw `*** Begin Patch` text: several files and hunks in one call
    const tool = (body.tools ?? []).find((t) =>
      ["apply_patch", "patch"].includes(t.name ?? t.function?.name),
    );
    const name = tool?.name ?? tool?.function?.name ?? "apply_patch";
    if (!tool || tool.type === "custom") return { name, custom: true, input: part.patch };
    const props = Object.keys((tool.function?.parameters ?? tool.parameters)?.properties ?? {});
    return {
      name,
      args: { [props.find((k) => /patch|input/i.test(k)) ?? "patchText"]: part.patch },
    };
  }
  if (part.edit) {
    const { path, old, new: neu } = part.edit;
    const applyPatch = (body.tools ?? []).find(
      (t) => (t.name ?? t.function?.name) === "apply_patch",
    );
    if (applyPatch) {
      const patch = editToPatch(part.edit);
      return applyPatch.type === "custom"
        ? { name: "apply_patch", custom: true, input: patch }
        : {
            name: "apply_patch",
            args: has("edit") || applyPatch.function ? { patchText: patch } : { input: patch },
          };
    }
    // opencode: `write` creates a file; it has no delete tool, so that becomes a shell command
    if (part.edit.add !== undefined && has("write")) {
      const fn = (body.tools ?? []).find((t) => (t.function?.name ?? t.name) === "write");
      const props = (fn?.function?.parameters ?? fn?.parameters)?.properties ?? {};
      return {
        name: "write",
        args: {
          [Object.keys(props).find((k) => /path/i.test(k)) ?? "path"]: path,
          content: part.edit.add,
        },
      };
    }
    if (neu === null && has("edit")) return resolveCall({ shell: `rm ${path}` }, body);
    if (has("edit")) {
      const fn = (body.tools ?? []).find((t) => (t.function?.name ?? t.name) === "edit");
      const props = (fn?.function?.parameters ?? fn?.parameters)?.properties ?? {};
      const key = "filePath" in props ? "filePath" : "path" in props ? "path" : "file_path";
      return { name: "edit", args: { [key]: path, oldString: old, newString: neu } };
    }
    return { name: "apply_patch", custom: true, input: editToPatch(part.edit) };
  }
  if (part.plan) {
    if (has("update_plan"))
      return {
        name: "update_plan",
        args: { ...(part.explanation ? { explanation: part.explanation } : {}), plan: part.plan },
      };
    const n = has("todowrite") ? "todowrite" : "todo_write";
    return {
      name: n,
      args: {
        todos: part.plan.map((p, i) => ({
          id: String(i + 1),
          content: p.step,
          status: p.status,
          priority: "medium",
        })),
      },
    };
  }
  return null;
}
/** The same abstract parts as a code mode script. */
function codeModeSource(part) {
  if (part.shell !== undefined) {
    const { shell: cmd, escalate, justification, yieldMs, prefixRule } = part;
    const args = {
      cmd,
      ...(yieldMs ? { yield_time_ms: yieldMs } : {}),
      ...(escalate
        ? {
            sandbox_permissions: "require_escalated",
            justification: justification ?? "Mock needs to run this outside the sandbox",
            ...(prefixRule ? { prefix_rule: prefixRule } : {}),
          }
        : {}),
    };
    return `const r = await tools.exec_command(${JSON.stringify(args)});\ntext(r.output);`;
  }
  if (part.patch)
    return `const r = await tools.apply_patch(${JSON.stringify(part.patch)});\ntext(r);`;
  if (part.edit)
    return `const r = await tools.apply_patch(${JSON.stringify(editToPatch(part.edit))});\ntext(r);`;
  if (part.plan)
    return `const r = await tools.update_plan(${JSON.stringify({ ...(part.explanation ? { explanation: part.explanation } : {}), plan: part.plan })});\ntext(r);`;
  return null;
}
function editToPatch({ path, old, new: neu, add }) {
  if (add !== undefined)
    return `*** Begin Patch\n*** Add File: ${path}\n${add
      .replace(/\n$/, "")
      .split("\n")
      .map((l) => `+${l}`)
      .join("\n")}\n*** End Patch`;
  if (neu === null) return `*** Begin Patch\n*** Delete File: ${path}\n*** End Patch`;
  return `*** Begin Patch\n*** Update File: ${path}\n@@\n${old
    .split("\n")
    .map((l) => `-${l}`)
    .join("\n")}\n${neu
    .split("\n")
    .map((l) => `+${l}`)
    .join("\n")}\n*** End Patch`;
}

const chunk = (s, n = 12) => s.match(new RegExp(`[\\s\\S]{1,${n}}`, "g")) ?? [];
const USAGE = {
  input_tokens: 1200,
  input_tokens_details: { cached_tokens: 1000 },
  output_tokens: 34,
  output_tokens_details: { reasoning_tokens: 8 },
  total_tokens: 1234,
};

// Responses API
async function respond(res, body, pick) {
  const id = uid("resp");
  const fail = pick.parts.find((p) => p.httpError);
  if (fail) {
    const { status, body: b, headers } = fail.httpError;
    res.writeHead(status, { "content-type": "application/json", ...headers });
    return res.end(
      JSON.stringify(
        b ?? { error: { message: `mock error ${status}`, type: "mock_error", code: "mock_error" } },
      ),
    );
  }
  const extraHeaders = Object.assign({}, ...pick.parts.map((p) => p.headers ?? {}));
  res.writeHead(200, {
    "content-type": "text/event-stream",
    "cache-control": "no-cache",
    ...extraHeaders,
  });
  let open = true;
  res.on("close", () => {
    open = false;
  });
  const ev = (type, data) => {
    if (open) res.write(`event: ${type}\ndata: ${JSON.stringify({ type, ...data })}\n\n`);
  };
  ev("response.created", {
    response: { id, object: "response", status: "in_progress", model: body.model, output: [] },
  });
  let index = 0;
  let usage = USAGE;
  for (const p of pick.parts) {
    if (!open) return;
    if (p.delayMs) await sleep(p.delayMs);
    if (p.headers) continue;
    if (p.usage) {
      usage = p.usage;
      continue;
    }
    if (p.drop) {
      res.destroy();
      return;
    }
    if (p.failed) {
      ev("response.failed", { response: { id, status: "failed", error: p.failed } });
      return res.end();
    }
    if (p.text !== undefined) {
      const item = {
        type: "message",
        role: "assistant",
        id: uid("msg"),
        status: "in_progress",
        content: [],
        ...(p.phase ? { phase: p.phase } : {}),
      };
      ev("response.output_item.added", { output_index: index, item });
      ev("response.content_part.added", {
        item_id: item.id,
        output_index: index,
        content_index: 0,
        part: { type: "output_text", text: "", annotations: [] },
      });
      const text = p.text
        .replaceAll("$ARG", pick.arg ?? "")
        .replaceAll("$RESULT", pick.lastResult ?? "");
      for (const d of chunk(text, p.chunk ?? 12)) {
        ev("response.output_text.delta", {
          item_id: item.id,
          output_index: index,
          content_index: 0,
          delta: d,
        });
        await sleep(p.everyMs ?? 5);
        if (!open) return;
      }
      ev("response.output_text.done", {
        item_id: item.id,
        output_index: index,
        content_index: 0,
        text,
      });
      ev("response.output_item.done", {
        output_index: index,
        item: {
          ...item,
          status: "completed",
          content: [{ type: "output_text", text, annotations: [] }],
        },
      });
      index++;
    } else if (p.reasoning !== undefined) {
      const item = { type: "reasoning", id: uid("rs"), summary: [], encrypted_content: null };
      ev("response.output_item.added", { output_index: index, item });
      ev("response.reasoning_summary_part.added", {
        item_id: item.id,
        output_index: index,
        summary_index: 0,
        part: { type: "summary_text", text: "" },
      });
      for (const d of chunk(p.reasoning, 16)) {
        ev("response.reasoning_summary_text.delta", {
          item_id: item.id,
          output_index: index,
          summary_index: 0,
          delta: d,
        });
        await sleep(p.everyMs ?? 5);
      }
      ev("response.reasoning_summary_text.done", {
        item_id: item.id,
        output_index: index,
        summary_index: 0,
        text: p.reasoning,
      });
      ev("response.output_item.done", {
        output_index: index,
        item: { ...item, summary: [{ type: "summary_text", text: p.reasoning }] },
      });
      index++;
    } else {
      const call = resolveCall(p, body);
      if (!call) continue;
      const call_id = uid("call");
      if (call.custom) {
        const item = {
          type: "custom_tool_call",
          id: uid("ctc"),
          call_id,
          name: call.name,
          input: call.input,
          status: "completed",
        };
        ev("response.output_item.added", {
          output_index: index,
          item: { ...item, input: "", status: "in_progress" },
        });
        for (const d of chunk(call.input, 24))
          ev("response.custom_tool_call_input.delta", {
            item_id: item.id,
            output_index: index,
            delta: d,
          });
        ev("response.custom_tool_call_input.done", {
          item_id: item.id,
          output_index: index,
          input: call.input,
        });
        ev("response.output_item.done", { output_index: index, item });
      } else {
        const args = JSON.stringify(call.args);
        const item = {
          type: "function_call",
          id: uid("fc"),
          call_id,
          name: call.name,
          ...(call.namespace ? { namespace: call.namespace } : {}),
          arguments: args,
          status: "completed",
        };
        ev("response.output_item.added", {
          output_index: index,
          item: { ...item, arguments: "", status: "in_progress" },
        });
        for (const d of chunk(args, 24))
          ev("response.function_call_arguments.delta", {
            item_id: item.id,
            output_index: index,
            delta: d,
          });
        ev("response.function_call_arguments.done", {
          item_id: item.id,
          output_index: index,
          arguments: args,
        });
        ev("response.output_item.done", { output_index: index, item });
      }
      index++;
    }
  }
  ev("response.completed", {
    response: { id, object: "response", status: "completed", model: body.model, output: [], usage },
  });
  res.end();
}

// Chat Completions API
async function complete(res, body, pick) {
  const id = uid("chatcmpl");
  const fail = pick.parts.find((p) => p.httpError);
  if (fail) {
    const { status, body: b, headers } = fail.httpError;
    res.writeHead(status, { "content-type": "application/json", ...headers });
    return res.end(
      JSON.stringify(
        b ?? { error: { message: `mock error ${status}`, type: "mock_error", code: "mock_error" } },
      ),
    );
  }
  const base = {
    id,
    object: "chat.completion.chunk",
    created: Math.floor(Date.now() / 1000),
    model: body.model,
  };
  if (body.stream === false || body.stream === undefined) {
    const text = pick.parts.map((p) => p.text ?? "").join("");
    res.writeHead(200, { "content-type": "application/json" });
    return res.end(
      JSON.stringify({
        ...base,
        object: "chat.completion",
        choices: [
          { index: 0, message: { role: "assistant", content: text }, finish_reason: "stop" },
        ],
        usage: { prompt_tokens: 1200, completion_tokens: 34, total_tokens: 1234 },
      }),
    );
  }
  res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache" });
  let open = true;
  res.on("close", () => {
    open = false;
  });
  const ev = (delta, finish_reason = null, extra = {}) => {
    if (open)
      res.write(
        `data: ${JSON.stringify({ ...base, choices: [{ index: 0, delta, finish_reason }], ...extra })}\n\n`,
      );
  };
  ev({ role: "assistant", content: "" });
  let calls = 0;
  for (const p of pick.parts) {
    if (!open) return;
    if (p.delayMs) await sleep(p.delayMs);
    if (p.usage || p.headers) continue;
    if (p.drop) {
      res.destroy();
      return;
    }
    if (p.failed) {
      res.write(`data: ${JSON.stringify({ error: p.failed })}\n\n`);
      return res.end();
    }
    if (p.text !== undefined) {
      const text = p.text
        .replaceAll("$ARG", pick.arg ?? "")
        .replaceAll("$RESULT", pick.lastResult ?? "");
      for (const d of chunk(text, p.chunk ?? 12)) {
        ev({ content: d });
        await sleep(p.everyMs ?? 5);
        if (!open) return;
      }
    } else if (p.reasoning !== undefined) {
      for (const d of chunk(p.reasoning, 16)) {
        ev({ reasoning_content: d });
        await sleep(p.everyMs ?? 5);
      }
    } else {
      const call = resolveCall(p, body);
      if (!call) continue;
      const args = call.custom
        ? JSON.stringify({ patchText: call.input })
        : JSON.stringify(call.args);
      const i = calls++;
      ev({
        tool_calls: [
          {
            index: i,
            id: uid("call"),
            type: "function",
            function: { name: call.name, arguments: "" },
          },
        ],
      });
      for (const d of chunk(args, 24))
        ev({ tool_calls: [{ index: i, function: { arguments: d } }] });
    }
  }
  ev({}, calls ? "tool_calls" : "stop");
  if (open)
    res.write(
      `data: ${JSON.stringify({ ...base, choices: [], usage: { prompt_tokens: 1200, prompt_tokens_details: { cached_tokens: 1000 }, completion_tokens: 34, completion_tokens_details: { reasoning_tokens: 8 }, total_tokens: 1234 } })}\n\n`,
    );
  res.end("data: [DONE]\n\n");
}

// fake ChatGPT login (device code) and account limits
let devicePolls = 0;
const b64 = (v) => Buffer.from(JSON.stringify(v)).toString("base64url");
function fakeJwt() {
  // unsigned, only parsed locally by codex
  const now = Math.floor(Date.now() / 1000);
  return `${b64({ alg: "none", typ: "JWT" })}.${b64({ iat: now, exp: now + 86400 * 30, sub: "mock-user", email: "mock@example.invalid", "https://api.openai.com/auth": { chatgpt_plan_type: "plus", chatgpt_user_id: "mock-user", chatgpt_account_id: "mock-account", organizations: [{ id: "org-mock", title: "Mock Workspace", is_default: true, role: "owner" }] } })}.${Buffer.from("sig").toString("base64url")}`;
}
function issuer(req, url, body, raw, json) {
  requests.push({
    at: Date.now(),
    path: url.pathname,
    script: "auth",
    step: 0,
    headers: req.headers,
    body: Object.keys(body).length ? body : String(raw).slice(0, 2000),
  });
  if (url.pathname.endsWith("/deviceauth/usercode")) {
    devicePolls = 0;
    return json(200, { device_auth_id: "mock-device", user_code: "MOCK-12345", interval: "1" });
  }
  if (url.pathname.endsWith("/deviceauth/token"))
    return ++devicePolls > Number(process.env.MOCK_DEVICE_POLLS ?? 2)
      ? json(200, {
          authorization_code: "mock-code",
          code_challenge: "mock-challenge",
          code_verifier: "mock-verifier",
        })
      : json(403, { error: "authorization_pending" });
  if (url.pathname.endsWith("/oauth/token"))
    return json(200, {
      id_token: fakeJwt(),
      access_token: fakeJwt(),
      refresh_token: "mock-refresh",
    });
  if (url.pathname.endsWith("/wham/usage")) {
    const w = (used, secs, at) => ({
      used_percent: used,
      limit_window_seconds: secs,
      reset_after_seconds: 3600,
      reset_at: at,
    });
    return json(200, {
      plan_type: "plus",
      rate_limit: {
        allowed: true,
        limit_reached: false,
        primary_window: w(42, 18000, 1893456000),
        secondary_window: w(7, 604800, 1893888000),
      },
      credits: { has_credits: true, unlimited: false, balance: "12.5" },
    });
  }
  if (url.pathname.endsWith("/wham/accounts/check"))
    return json(200, {
      accounts: [
        {
          id: "mock-account",
          can_access_with_session: true,
          plan_type: "plus",
          name: "Mock Workspace",
          structure: "personal",
          workspace_backend_origin: "NO_CONSTRAINT",
          account_routing_override: "NO_CONSTRAINT",
        },
      ],
      account_ordering: ["mock-account"],
      default_account_id: "mock-account",
    });
  return json(404, { error: { message: `no mock route ${req.method} ${url.pathname}` } });
}

// HTTP
const handler = async (req, res) => {
  const url = new URL(req.url, "http://x");
  const json = (code, v) => {
    res.writeHead(code, { "content-type": "application/json" });
    res.end(JSON.stringify(v));
  };
  if (req.method === "GET" && url.pathname === "/health") return json(200, { ok: true });
  if (req.method === "GET" && url.pathname === "/requests") return json(200, requests);
  if (req.method === "POST" && url.pathname === "/reset") {
    requests.length = 0;
    return json(200, { ok: true });
  }
  if (req.method === "GET" && /\/(wham|backend-api)\//.test(url.pathname))
    return issuer(req, url, {}, "", json);
  if (req.method === "GET" && url.pathname.endsWith("/models")) {
    return json(200, {
      object: "list",
      data: ["mock-model", "mock-model-2"].map((id) => ({
        id,
        object: "model",
        created: 0,
        owned_by: "mock",
      })),
    });
  }
  const bufs = [];
  for await (const c of req) bufs.push(c);
  let raw = Buffer.concat(bufs);
  const enc = req.headers["content-encoding"];
  if (enc === "zstd") raw = zlib.zstdDecompressSync(raw);
  else if (enc === "gzip") raw = zlib.gunzipSync(raw);
  else if (enc === "br") raw = zlib.brotliDecompressSync(raw);
  let body;
  try {
    body = JSON.parse(raw.toString("utf8") || "{}");
  } catch {
    if (!/\/oauth\//.test(url.pathname)) return json(400, { error: { message: "bad json" } });
    body = {};
  }
  if (/\/(deviceauth|oauth|wham|backend-api)\b/.test(url.pathname))
    return issuer(req, url, body, raw, json);
  const responses = url.pathname.endsWith("/responses");
  const chat = url.pathname.endsWith("/chat/completions");
  if (!responses && !chat)
    return json(404, { error: { message: `no route ${req.method} ${url.pathname}` } });
  const pick = choose(body);
  const entry = {
    at: Date.now(),
    path: url.pathname,
    script: pick.name,
    step: pick.step,
    headers: req.headers,
    body,
  };
  requests.push(entry);
  try {
    await (responses ? respond : complete)(res, body, pick);
  } catch (e) {
    console.error(e);
    res.destroy();
  }
};
let tls = {};
if (argv.includes("--tls")) {
  const dir = mkdtempSync(join(tmpdir(), "mock-tls-"));
  const ssl = (...a) => execFileSync("openssl", a, { cwd: dir, stdio: "ignore" });
  ssl(
    "req",
    "-x509",
    "-newkey",
    "rsa:2048",
    "-nodes",
    "-days",
    "2",
    "-subj",
    "/CN=Mock CA",
    "-keyout",
    "ca.key",
    "-out",
    "ca.pem",
    "-addext",
    "basicConstraints=critical,CA:TRUE",
  );
  ssl(
    "req",
    "-newkey",
    "rsa:2048",
    "-nodes",
    "-subj",
    "/CN=localhost",
    "-keyout",
    "srv.key",
    "-out",
    "srv.csr",
  );
  writeFileSync(
    join(dir, "ext"),
    "subjectAltName=DNS:localhost,IP:127.0.0.1\nbasicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\n",
  );
  ssl(
    "x509",
    "-req",
    "-in",
    "srv.csr",
    "-CA",
    "ca.pem",
    "-CAkey",
    "ca.key",
    "-CAcreateserial",
    "-days",
    "2",
    "-extfile",
    "ext",
    "-out",
    "srv.pem",
  );
  const s = createTlsServer(
    { key: readFileSync(join(dir, "srv.key")), cert: readFileSync(join(dir, "srv.pem")) },
    handler,
  );
  await new Promise((r) => s.listen(0, "127.0.0.1", r));
  tls = {
    tlsPort: s.address().port,
    tlsUrl: `https://localhost:${s.address().port}`,
    caFile: join(dir, "ca.pem"),
  };
  process.on("exit", () => rmSync(dir, { recursive: true, force: true }));
}
const server = createServer(handler);
server.listen(Number(opt("port", 0)), "127.0.0.1", () => {
  const { port } = server.address();
  const ready = { port, baseUrl: `http://127.0.0.1:${port}/v1`, ...tls };
  console.log(JSON.stringify(ready));
});
for (const s of ["SIGTERM", "SIGINT"]) process.on(s, () => process.exit(0));
// --exit-with-stdin: end when the parent closes our stdin (or dies), so a crashed test never leaks the server
if (argv.includes("--exit-with-stdin")) {
  process.stdin.resume();
  process.stdin.on("end", () => process.exit(0));
  process.stdin.on("close", () => process.exit(0));
}
