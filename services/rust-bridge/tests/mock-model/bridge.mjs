// A computer with a bridge, Codex and OpenCode that talk to the mock model, and an app that uses it.
//
// The agents get a home folder of their own, no key of this computer, and a proxy that nothing
// answers, so that they reach nothing but the mock model.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { mkdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { startMock, writeCodexConfig, writeOpencodeConfig } from "./setup.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const devBridge = createRequire(import.meta.url)("../../../../scripts/dev-bridge.js");
const ADAPTER = join(HERE, "..", "..", "vendor", "acp", "codex-acp.mjs");
const PATIENCE_MS = 60_000;

/** The programs to test, when they are not the ones on the PATH. */
const CHOSEN_PROGRAMS = ["CODEX_CLI_BIN", "OPENCODE_CLI_BIN", "CLAWDEX_NODE_BIN"];

const NO_WAY_OUT = {
  HTTPS_PROXY: "http://127.0.0.1:9",
  HTTP_PROXY: "http://127.0.0.1:9",
  NO_PROXY: "127.0.0.1,localhost",
};

export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Fails when `what` does not happen in time. */
export async function soon(what, promise, ms = PATIENCE_MS) {
  let timer;
  const late = new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error(`${what}: not after ${ms / 1000} s`)), ms);
  });
  return Promise.race([promise, late]).finally(() => clearTimeout(timer));
}

/** Asks again and again until the answer is true, and returns it. */
export async function eventually(what, ask, ms = PATIENCE_MS) {
  const end = Date.now() + ms;
  for (;;) {
    const answer = await ask();
    if (answer) return answer;
    if (Date.now() > end) throw new Error(`${what}: not after ${ms / 1000} s`);
    await sleep(100);
  }
}

export class Computer {
  /** `signedOut`: Codex wants a sign-in. `opencode`: more settings for OpenCode. */
  static async start({ program, signedOut = false, opencode = {} }) {
    const it = new Computer();
    it.program = program;
    it.mock = await startMock({ tls: signedOut });
    it.place = devBridge.makePlace();
    it.home = it.place.home;
    it.work = it.place.work;
    writeCodexConfig(it.home, it.mock.baseUrl, {
      requiresAuth: signedOut,
      chatgptBaseUrl: signedOut ? `${it.mock.tlsUrl}/backend-api` : undefined,
    });
    writeOpencodeConfig(it.home, it.mock.baseUrl, opencode);
    const chosen = CHOSEN_PROGRAMS.filter((name) => process.env[name]);
    it.variables = {
      ...NO_WAY_OUT,
      ...Object.fromEntries(chosen.map((name) => [name, process.env[name]])),
      BRIDGE_ENABLED_ENGINES: "codex,opencode",
      ...(signedOut && {
        CODEX_APP_SERVER_LOGIN_ISSUER: it.mock.tlsUrl,
        SSL_CERT_FILE: it.mock.caFile,
        NODE_EXTRA_CA_CERTS: it.mock.caFile,
      }),
    };
    await it.startBridge();
    return it;
  }

  async startBridge() {
    this.bridge = await devBridge.startBridge(this.program, this.place, 0, this.variables);
    this.phone = await Phone.connect(this.bridge);
  }

  /** `SIGKILL` leaves the agents behind. */
  async stopBridge(signal = "SIGTERM") {
    this.phone.close();
    this.bridge.kill(signal);
    await soon("the bridge ends", this.bridge.ended);
  }

  async stop() {
    await this.stopBridge();
    this.mock.stop();
    this.place.remove();
  }

  /** A Git repository of its own. */
  project(name) {
    const folder = join(this.place.folder, name);
    this.git(this.place.folder, "clone", "-q", this.work, folder);
    return folder;
  }

  git(cwd, ...args) {
    const { status, stderr } = spawnSync("git", args, {
      cwd,
      env: { PATH: process.env.PATH, HOME: this.home },
      encoding: "utf8",
    });
    assert.equal(status, 0, stderr);
  }

  /** The process of this agent. */
  agentProcess(agentId) {
    const file = join(this.place.folder, "state", "children.json");
    const { children } = JSON.parse(readFileSync(file, "utf8"));
    const own = children.filter((child) => child.agentId === agentId);
    if (own.length !== 1) throw new Error(`${own.length} programs of ${agentId} are on record`);
    return own[0].pid;
  }

  /** Another program that uses the same Codex, as a terminal would. */
  async otherCodex() {
    const codex = spawnSync("which", [process.env.CODEX_CLI_BIN ?? "codex"], { encoding: "utf8" });
    const child = spawn(process.env.CLAWDEX_NODE_BIN ?? process.execPath, [ADAPTER], {
      cwd: this.home,
      stdio: ["pipe", "pipe", "ignore"],
      env: {
        PATH: process.env.PATH,
        HOME: this.home,
        CODEX_PATH: codex.stdout.trim(),
        ...NO_WAY_OUT,
      },
    });
    const answers = new Map();
    createInterface(child.stdout).on("line", (line) => {
      const message = JSON.parse(line);
      if (!message.method) answers.get(message.id)?.(message);
    });
    let id = 0;
    const call = (method, params) => {
      id += 1;
      const answer = new Promise((resolve) => answers.set(id, resolve));
      child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`);
      return soon(method, answer);
    };
    await call("initialize", { protocolVersion: 1, clientCapabilities: {} });
    return { call, stop: () => child.kill() };
  }
}

/** One socket. `path` is `/v2/rpc` or, for the apps of 5.x, `/rpc`. */
class Socket {
  constructor({ url, token }, path) {
    this.calls = new Map();
    this.heard = [];
    this.listeners = new Set();
    this.lastId = 0;
    this.socket = new WebSocket(`${url.replace("http", "ws")}${path}`, {
      headers: { authorization: `Bearer ${token}` },
    });
    this.opened = new Promise((resolve, reject) => {
      this.socket.onopen = resolve;
      this.socket.onerror = () => reject(new Error(`no connection to ${path}`));
    });
    this.socket.onmessage = ({ data }) => this.receive(JSON.parse(data));
  }

  receive(frame) {
    if (frame.method) {
      this.heard.push(frame);
      for (const listener of this.listeners) listener();
      return;
    }
    const { resolve, reject } = this.calls.get(frame.id);
    this.calls.delete(frame.id);
    if (frame.error) {
      reject(Object.assign(new Error(frame.error.message), { data: frame.error.data }));
    } else {
      resolve(frame.result);
    }
  }

  call(method, params = {}) {
    const id = ++this.lastId;
    const answer = new Promise((resolve, reject) => this.calls.set(id, { resolve, reject }));
    this.socket.send(JSON.stringify({ jsonrpc: "2.0", id, method, params }));
    return soon(method, answer);
  }

  /** The call must fail with this error word. */
  async refused(code, method, params) {
    const error = await this.call(method, params).then(
      () => assert.fail(`${method} was not refused`),
      (failure) => failure,
    );
    assert.equal(error.data?.code, code, error.message);
    return error.data;
  }

  /** The first notification that fits, also one that came before. */
  hears(what, fits) {
    let listener;
    const heard = new Promise((resolve) => {
      listener = () => {
        const frame = this.heard.find(fits);
        if (frame) resolve(frame.params);
      };
      this.listeners.add(listener);
      listener();
    });
    return soon(what, heard).finally(() => this.listeners.delete(listener));
  }

  close() {
    this.socket.close();
  }
}

/** A new app. */
export class Phone extends Socket {
  static async connect(bridge) {
    const phone = new Phone(bridge, "/v2/rpc");
    await phone.opened;
    phone.hello = await phone.call("hello", {
      protocol: { min: 1, max: 1 },
      client: { name: "e2e", version: "1.0.0", platform: "test", deviceId: "e2e" },
    });
    return phone;
  }

  async agent(id) {
    const { agents } = await this.call("agents.list");
    return agents.find((agent) => agent.id === id);
  }

  /** Waits until the agent is in this state. */
  agentIs(id, state) {
    return eventually(`${id} is ${state}`, async () => {
      const agent = await this.agent(id);
      return agent.state === state && agent;
    });
  }

  /** A new chat with a first message. */
  async chat(agentId, cwd, text, options = {}) {
    const { session } = await this.call("session.create", {
      createId: randomUUID(),
      agentId,
      cwd,
      options,
      message: message(text),
    });
    return new Chat(this, session.id);
  }
}

/** An app of 5.x. */
export class OldPhone extends Socket {
  static async connect(bridge) {
    const phone = new OldPhone(bridge, "/rpc");
    await phone.opened;
    return phone;
  }
}

function message(text) {
  return { messageId: randomUUID(), content: [{ type: "text", text }] };
}

export class Chat {
  constructor(phone, id) {
    this.phone = phone;
    this.id = id;
  }

  call(method, params = {}) {
    return this.phone.call(method, { sessionId: this.id, ...params });
  }

  send(text, more = {}) {
    return this.call("session.send", { ...message(text), delivery: "auto", ...more });
  }

  open() {
    return this.call("session.open", { limit: 100 });
  }

  /** Waits until the chat, as `session.open` shows it, fits. Returns it. */
  until(what, fits) {
    return eventually(what, async () => {
      const shown = await this.open();
      return fits(shown) && shown;
    });
  }

  /** Waits until the turn with this number, from 1, has ended. */
  async turn(number = 1) {
    const { turns, items } = await this.until(`turn ${number} ends`, ({ turns: all }) => {
      return ["completed", "interrupted", "failed"].includes(all[number - 1]?.state);
    });
    const turn = turns[number - 1];
    const own = items.filter((item) => item.turnId === turn.id);
    return {
      ...turn,
      items: own,
      tools: own.filter((item) => item.kind === "tool"),
      text: own
        .filter((item) => item.kind === "assistant")
        .map((item) => item.text)
        .join("\n"),
    };
  }

  /** Waits for an open request. */
  async request() {
    const { requests } = await this.until("a request", (shown) => shown.requests.length > 0);
    return requests[0];
  }

  /** Answers the open request with the option of this kind. */
  async choose(kind) {
    const request = await this.request();
    const option = request.options.find((one) => one.kind === kind);
    return this.resolve(request, { optionId: option.optionId });
  }

  async resolve(request, answer) {
    const { applied } = await this.phone.call("request.resolve", {
      requestId: request.id,
      ...answer,
    });
    assert.ok(applied);
  }
}

export function makeFolder(...path) {
  const folder = join(...path);
  mkdirSync(folder, { recursive: true });
  return folder;
}
