// Helpers for Node tests: start the mock, write agent configs that point at it.
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));

/** -> { port, baseUrl, stop(), requests() } and with tls: true also { tlsPort, tlsUrl, caFile } */
export async function startMock({ tls = false } = {}) {
  const child = spawn(
    process.execPath,
    [join(HERE, "server.mjs"), "--exit-with-stdin", ...(tls ? ["--tls"] : [])],
    { stdio: ["pipe", "pipe", "inherit"] },
  );
  child.unref();
  const line = await new Promise((res, rej) => {
    child.stdout.once("data", (d) => res(String(d)));
    child.once("exit", (c) => rej(new Error(`mock exited ${c}`)));
  });
  const info = JSON.parse(line.split("\n")[0]);
  return {
    ...info,
    stop: () => child.kill("SIGTERM"),
    requests: async () => (await fetch(`http://127.0.0.1:${info.port}/requests`)).json(),
  };
}

/**
 * Writes <home>/.codex/config.toml. No credentials: the provider does not require OpenAI auth.
 * `model` decides which tools Codex offers. It does not know `mock-model`: that one gets the plain tools and a warning.
 * `top` = extra top level TOML lines, `tables` = extra TOML tables. `requiresAuth: true` makes codex demand a login
 * (api key, or the fake device code issuer in server.mjs) although the requests still go to the mock.
 */
export function writeCodexConfig(
  home,
  baseUrl,
  {
    model = "mock-model",
    top = "",
    tables = "",
    requiresAuth = false,
    chatgptBaseUrl = `${baseUrl.replace(/\/v1$/, "")}/backend-api`,
  } = {},
) {
  const dir = join(home, ".codex");
  mkdirSync(dir, { recursive: true });
  writeFileSync(
    join(dir, "config.toml"),
    `# generated for the mock model provider, contains no credentials
model = "${model}"
model_provider = "mock"
chatgpt_base_url = "${chatgptBaseUrl}"
check_for_update_on_startup = false
${top}
[model_providers.mock]
name = "Mock"
base_url = "${baseUrl}"
wire_api = "responses"
requires_openai_auth = ${requiresAuth}
request_max_retries = 0
stream_max_retries = 0
stream_idle_timeout_ms = 60000

[analytics]
enabled = false
${tables}`,
  );
  return dir;
}

/** Writes <home>/.config/opencode/opencode.json with a provider "mock" (model id "mock/mock-model"). */
export function writeOpencodeConfig(home, baseUrl, extra = {}) {
  const dir = join(home, ".config", "opencode");
  mkdirSync(dir, { recursive: true });
  const model = (name) => ({
    name,
    tool_call: true,
    reasoning: true,
    attachment: true,
    limit: { context: 200000, output: 8000 },
    modalities: { input: ["text", "image"], output: ["text"] },
  });
  writeFileSync(
    join(dir, "opencode.json"),
    JSON.stringify(
      {
        $schema: "https://opencode.ai/config.json",
        autoupdate: false,
        model: "mock/mock-model",
        small_model: "mock/mock-model",
        provider: {
          mock: {
            npm: "@ai-sdk/openai-compatible",
            name: "Mock",
            options: { baseURL: baseUrl, apiKey: "not-a-key" },
            models: { "mock-model": model("Mock Model"), "mock-model-2": model("Mock Model 2") },
          },
        },
        ...extra,
      },
      null,
      2,
    ),
  );
  return dir;
}
