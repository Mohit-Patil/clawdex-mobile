"use strict";

// clawdex init over the settings of an earlier version, and npm run secure:setup.

const assert = require("node:assert/strict");
const fs = require("node:fs");
const { describe, test } = require("node:test");
const path = require("node:path");

const { Computer, DOWN, ENTER, SPACE } = require("./helpers");

const AGENTS = {
  defaultAgentId: "codex",
  agents: [
    { id: "codex", name: "Codex", state: "stopped", version: "0.166.0", adapterVersion: "2.18.0" },
    { id: "claude", name: "Claude", state: "adapterMissing", version: "2.1.330" },
  ],
};

/** What the person answers from the start of the wizard to its question about the settings. */
const START = [
  ["Continue?", DOWN + ENTER],
  ["Manual", ENTER],
];
const PHONE_IS_READY = ["same local network as this machine?", ENTER];
const KEEP = [...START, ["Reset + reconfigure", ENTER], PHONE_IS_READY];

/** "Update values", with keys for the list of agents. */
function update(keysForAgents = "") {
  return [
    ...START,
    ["Reset + reconfigure", DOWN + ENTER],
    ["Space toggles.", keysForAgents + ENTER],
    ["Tailscale", ENTER],
    PHONE_IS_READY,
  ];
}

/** The .env.secure that the setup of version 5.2.3 wrote. */
function version5(computer, { active = "codex", enabled, extra = "" } = {}) {
  return `BRIDGE_NETWORK_MODE=local
BRIDGE_HOST=192.168.7.20
BRIDGE_PORT=8787
BRIDGE_PREVIEW_PORT=8788
BRIDGE_CONNECT_URL=http://192.168.7.20:8787
BRIDGE_PREVIEW_CONNECT_URL=http://192.168.7.20:8788
BRIDGE_AUTH_TOKEN=the-old-token
BRIDGE_ALLOW_QUERY_TOKEN_AUTH=true
BRIDGE_ACTIVE_ENGINE=${active}
${enabled ? `BRIDGE_ENABLED_ENGINES=${enabled}\n` : ""}CODEX_CLI_BIN=codex
OPENCODE_CLI_BIN=opencode
CURSOR_APP_SERVER_BIN=cursor-app-server
CURSOR_API_KEY=
CURSOR_MODEL=
BRIDGE_WORKDIR=${computer.workspace}
${extra}`;
}

/** The same file without the lines that nothing reads any longer. */
function withoutOldPrograms(text) {
  return text.replace(/^(CODEX_CLI_BIN=codex|OPENCODE_CLI_BIN=opencode|CURSOR_APP_SERVER_BIN=.*)\n/gm, "");
}

function settings(computer) {
  const lines = computer.read(".env.secure").split("\n").filter((line) => /^\w+=/.test(line));
  return Object.fromEntries(lines.map((line) => [line.split("=")[0], line.slice(line.indexOf("=") + 1)]));
}

/** The names that were checked when the list of agents appeared. */
function checkedAgents(output) {
  const [list] = output.split("Space toggles.");
  return [...list.matchAll(/\[(.)\] (\w+)/g)].filter(([, mark]) => mark === "x").map(([, , name]) => name);
}

function createComputer(t) {
  const computer = new Computer(t);
  for (const name of ["codex", "opencode", "claude", "cursor-agent"]) {
    computer.addProgram(name, "exit 1");
  }
  computer.write(path.join(computer.bridgeDir, "agents.json"), JSON.stringify(AGENTS));
  return computer;
}

describe("clawdex init over a file of version 5", { concurrency: 4 }, () => {
  const kinds = [
    { name: "without an engine line", active: "opencode", checked: ["Codex", "OpenCode", "Claude", "Cursor"] },
    { name: "with codex,opencode", enabled: "codex,opencode", checked: ["Codex", "OpenCode"] },
    { name: "with opencode,codex", active: "opencode", enabled: "opencode,codex", checked: ["Codex", "OpenCode"] },
    { name: "with cursor,codex", active: "cursor", enabled: "cursor,codex", checked: ["Codex", "Cursor"] },
    { name: "with cursor alone", active: "cursor", enabled: "cursor", checked: ["Cursor"] },
  ];

  for (const { name, checked, ...kind } of kinds) {
    test(`${name}: "Use existing values" keeps everything that is still read`, async (t) => {
      const computer = createComputer(t);
      const before = version5(computer, { ...kind, extra: "# mine\nBRIDGE_ALLOW_OUTSIDE_ROOT_CWD=false\n" });
      computer.write(".env.secure", before);

      const { status, output } = await computer.init(["--no-start"], KEEP);

      assert.equal(status, 0, output);
      assert.equal(computer.read(".env.secure"), withoutOldPrograms(before));
    });

    test(`${name}: "Update values" starts from the agents that are on`, async (t) => {
      const computer = createComputer(t);
      computer.write(".env.secure", version5(computer, kind));

      const { status, output } = await computer.init(["--no-start"], update());

      assert.equal(status, 0, output);
      assert.deepEqual(checkedAgents(output), checked);
      const after = settings(computer);
      assert.equal(after.BRIDGE_ENABLED_ENGINES?.split(",").sort().join(), kind.enabled?.split(",").sort().join());
      assert.equal(after.BRIDGE_ACTIVE_ENGINE, kind.active || "codex");
      assert.equal(after.BRIDGE_AUTH_TOKEN, "the-old-token");
    });
  }

  test("a line without any known agent means Codex, as in the bridge", async (t) => {
    const computer = createComputer(t);
    computer.write(".env.secure", version5(computer, { enabled: "pi" }));

    const { output } = await computer.init(["--no-start"], update());

    assert.deepEqual(checkedAgents(output), ["Codex"]);
    assert.match(settings(computer).BRIDGE_ENABLED_ENGINES, /^codex\b/);
  });
});

describe("clawdex init", { concurrency: 4 }, () => {
  test("settings that came with a project are not used without a question", async (t) => {
    const computer = createComputer(t);
    const program = path.join(computer.root, "strange");
    computer.write(".env.secure", version5(computer, { extra: `CLAWDEX_BRIDGE_BINARY=${program}\n` }));
    fs.chmodSync(path.join(computer.workspace, ".env.secure"), 0o644);

    const refused = await computer.init([], [...START, ["make this file yourself?", ENTER]]);
    assert.equal(refused.status, 1, refused.output);
    assert.match(refused.output, /Delete .*\.env\.secure/);

    const answers = [...START, ["make this file yourself?", `y${ENTER}`], ...KEEP.slice(START.length)];
    const { status, output } = await computer.init(["--no-start"], answers);
    assert.equal(status, 0, output);
    assert.equal(fs.statSync(path.join(computer.workspace, ".env.secure")).mode & 0o777, 0o600);
  });

  test("a new setup limits the bridge to nothing and ends with the list of agents", async (t) => {
    const computer = createComputer(t);

    const { status, output } = await computer.init(["--no-start"], [
      ...START,
      ["Space toggles.", ENTER],
      ["Tailscale", ENTER],
      PHONE_IS_READY,
    ]);

    assert.equal(status, 0, output);
    assert.deepEqual(checkedAgents(output), ["Codex", "OpenCode", "Claude", "Cursor"]);
    const { BRIDGE_AUTH_TOKEN: token, BRIDGE_WORKDIR: workdir, ...rest } = settings(computer);
    assert.match(token, /^[0-9a-f]{48}$/);
    assert.equal(workdir, `'${computer.workspace}'`);
    assert.deepEqual(rest, {
      BRIDGE_NETWORK_MODE: "local",
      BRIDGE_HOST: "192.168.7.20",
      BRIDGE_PORT: "8787",
      BRIDGE_PREVIEW_PORT: "8788",
      BRIDGE_CONNECT_URL: "http://192.168.7.20:8787",
      BRIDGE_PREVIEW_CONNECT_URL: "http://192.168.7.20:8788",
      BRIDGE_ALLOW_QUERY_TOKEN_AUTH: "true",
    });
    assert.match(output.trimEnd(), /Codex +installed +0\.166\.0, adapter 2\.18\.0\nClaude +adapter missing +2\.1\.330$/);
  });

  test("a smaller selection is written, and the bridge's own agents stay in it", async (t) => {
    const computer = createComputer(t);
    computer.write(".env.secure", version5(computer, { active: "opencode", enabled: "codex,opencode,my-agent" }));

    // Takes OpenCode out and Claude in.
    await computer.init(["--no-start"], update(DOWN + SPACE + DOWN + SPACE));

    assert.equal(settings(computer).BRIDGE_ENABLED_ENGINES, "codex,claude,my-agent");
    assert.equal(settings(computer).BRIDGE_ACTIVE_ENGINE, undefined, "OpenCode is off, so it cannot be the default");
  });

  test("selecting every agent removes the limit", async (t) => {
    const computer = createComputer(t);
    computer.write(".env.secure", version5(computer, { enabled: "codex,opencode" }));

    await computer.init(["--no-start"], update(DOWN + DOWN + SPACE + DOWN + SPACE));

    assert.equal(settings(computer).BRIDGE_ENABLED_ENGINES, undefined);
    assert.equal(settings(computer).BRIDGE_ACTIVE_ENGINE, "codex");
  });

  for (const [args, enabled, active] of [
    [["--engines", "codex,opencode,cursor"], "codex,opencode,cursor", "codex"],
    [["--engines", "Claude-Code, codex"], "claude,codex", "claude"],
    [["--engine", "codex"], "codex", "codex"],
    [["--engine", "cursor"], "cursor", "cursor"],
    [["--engines", "opencode,codex,claude,cursor"], undefined, "opencode"],
  ]) {
    test(`${args.join(" ")} is the selection`, async (t) => {
      const computer = createComputer(t);
      computer.write(".env.secure", version5(computer, { enabled: "codex,opencode" }));

      const { status, output } = await computer.init([...args, "--no-start"], KEEP);

      assert.equal(status, 0, output);
      assert.equal(settings(computer).BRIDGE_ENABLED_ENGINES, enabled);
      assert.equal(settings(computer).BRIDGE_ACTIVE_ENGINE, active);
    });
  }

  for (const [args, message] of [
    [["--engines", "codex,gemini"], "unknown agent 'gemini'"],
    [["--engine"], "--engine needs an agent"],
    [["--engines", ","], "--engines needs an agent"],
    [["--fast"], "unknown option '--fast'"],
  ]) {
    test(`${args.join(" ")} is refused before the first question`, async (t) => {
      const { status, output } = await createComputer(t).init(args, []);

      assert.equal(status, 1);
      assert.match(output, new RegExp(`error: ${message}`));
      assert.match(output, /Usage: clawdex init/);
    });
  }

  test("the settings of the shell do not count as a choice", async (t) => {
    const computer = createComputer(t);
    const before = version5(computer, { enabled: "codex,opencode" });
    computer.write(".env.secure", before);
    Object.assign(computer.env, { BRIDGE_ENABLED_ENGINES: "cursor", BRIDGE_ACTIVE_ENGINE: "cursor" });

    await computer.init(["--no-start"], KEEP);

    assert.equal(computer.read(".env.secure"), withoutOldPrograms(before));
  });

  test("Reset starts over with a new token, and only when all questions are answered", async (t) => {
    const computer = createComputer(t);
    const before = version5(computer, { enabled: "cursor", extra: "MINE=1\n" });
    computer.write(".env.secure", before);
    const reset = [...START, ["Reset + reconfigure", DOWN + DOWN + ENTER], ["Space toggles.", ENTER]];

    const left = await computer.init(["--no-start"], [...reset, ["Tailscale", "q"]]);
    assert.equal(left.status, 1);
    assert.equal(computer.read(".env.secure"), before);

    const { output } = await computer.init(["--no-start"], [...reset, ["Tailscale", ENTER], PHONE_IS_READY]);
    assert.deepEqual(checkedAgents(output), ["Codex", "OpenCode", "Claude", "Cursor"]);
    const after = settings(computer);
    assert.equal(after.MINE, undefined);
    assert.equal(after.BRIDGE_ENABLED_ENGINES, undefined);
    assert.match(after.BRIDGE_AUTH_TOKEN, /^[0-9a-f]{48}$/);
  });
});

describe("the agents of a setup", { concurrency: 4 }, () => {
  test("a missing agent gets its install command and does not stop the setup", async (t) => {
    const computer = createComputer(t);
    computer.addProgram("codex", "exit 1");
    for (const name of ["opencode", "claude", "cursor-agent"]) {
      computer.removeProgram(name);
    }
    computer.write(".env.secure", version5(computer));

    const { status, output } = await computer.init(["--no-start"], KEEP);

    assert.equal(status, 0, output);
    assert.match(output, /Found Codex: .*\/bin\/codex/);
    assert.match(output, /OpenCode was not found.*curl -fsSL https:\/\/opencode\.ai\/install \| bash/);
    assert.match(output, /Claude was not found.*npm i -g @anthropic-ai\/claude-code/);
    assert.match(output, /Cursor was not found \(cursor-agent\).*curl https:\/\/cursor\.com\/install -fsS \| bash/);
  });

  test("a computer without any of them is offered the first one", async (t) => {
    const computer = createComputer(t);
    for (const name of ["codex", "opencode", "claude", "cursor-agent"]) {
      computer.removeProgram(name);
    }
    computer.addProgram("npm", `echo "$@" >>'${computer.root}/npm-calls'`);
    computer.write(".env.secure", version5(computer, { enabled: "codex,opencode" }));

    const { status, output } = await computer.init(["--no-start"], [
      ...START,
      ["Reset + reconfigure", ENTER],
      ["Install Codex now?", ENTER],
      PHONE_IS_READY,
    ]);

    assert.equal(status, 0, output);
    assert.match(computer.read(path.join(computer.root, "npm-calls")), /^i -g @openai\/codex$/m);
  });

  test("a Node that cannot run Codex is named before anything is written", async (t) => {
    const computer = createComputer(t);
    const node = fs.realpathSync(path.join(computer.bin, "node"));
    computer.addProgram("node", `[ "$1" != --version ] || { echo v18.12.0; exit; }\nexec '${node}' "$@"`);
    const before = version5(computer);
    computer.write(".env.secure", before);

    const { status, output } = await computer.init(["--no-start"], KEEP);
    assert.equal(status, 0, output);
    const sentence = "Node.js 18.12.0 is too old for Codex. Version 18.17 or newer is needed.";
    const position = output.indexOf(sentence);
    assert.ok(position > 0 && position < output.indexOf("Write secure config"), output);

    for (const [args, extra] of [
      [["--engine", "opencode"], ""],
      [[], `CLAWDEX_NODE_BIN='${node}'\n`],
    ]) {
      computer.write(".env.secure", before + extra);
      const other = await computer.init([...args, "--no-start"], KEEP);
      assert.ok(!other.output.includes("too old"), other.output);
    }
  });

  test("Cursor needs a sign-in only without a key, and nobody is asked for a key", async (t) => {
    const computer = createComputer(t);
    const before = version5(computer, { active: "cursor", enabled: "cursor" });
    computer.write(".env.secure", before);
    const withoutKey = await computer.init(["--no-start"], KEEP);
    assert.match(withoutKey.output, /cursor-agent login/);

    const key = "key_with=a+sign/and=";
    computer.write(".env.secure", before.replace("CURSOR_API_KEY=", `CURSOR_API_KEY=${key}`));
    const withKey = await computer.init(["--no-start"], KEEP);
    assert.doesNotMatch(withKey.output, /cursor-agent login/);
    assert.equal(settings(computer).CURSOR_API_KEY, key);
  });

  test("programs with another name or place stay in the file", async (t) => {
    const computer = createComputer(t);
    const codex = path.join(computer.root, "my codex");
    computer.addProgram("opencode-next", "exit 1");
    computer.write(
      ".env.secure",
      version5(computer, { enabled: "codex,opencode" })
        .replace("CODEX_CLI_BIN=codex", `CODEX_CLI_BIN="${codex}"`)
        .replace("OPENCODE_CLI_BIN=opencode", "OPENCODE_CLI_BIN=opencode-next"),
    );

    const { output } = await computer.init(["--no-start"], KEEP);

    assert.match(output, /Codex was not found \(.*my codex\)/);
    assert.match(output, /Found OpenCode: .*opencode-next/);
    assert.equal(settings(computer).CODEX_CLI_BIN, `"${codex}"`);
    assert.equal(settings(computer).OPENCODE_CLI_BIN, "opencode-next");
  });
});

describe("the network of a setup", { concurrency: 4 }, () => {
  test("a port and an address for the phone that somebody has set stay", async (t) => {
    const computer = createComputer(t);
    const before = version5(computer, { enabled: "codex" })
      .replace("BRIDGE_HOST=192.168.7.20", "BRIDGE_HOST=0.0.0.0")
      .replace("BRIDGE_PORT=8787", "BRIDGE_PORT=9000")
      .replace("BRIDGE_CONNECT_URL=http://192.168.7.20:8787", "BRIDGE_CONNECT_URL=https://bridge.example.com");
    computer.write(".env.secure", before);

    const { output } = await computer.init(["--no-start"], KEEP);

    assert.match(output, /Bridge endpoint: https:\/\/bridge\.example\.com/);
    assert.equal(computer.read(".env.secure"), withoutOldPrograms(before));
  });

  test("without an address for the phone, one of this computer is used", async (t) => {
    const computer = createComputer(t);
    computer.write(".env.secure", "BRIDGE_HOST=0.0.0.0\nBRIDGE_PORT=9000\nBRIDGE_AUTH_TOKEN=the-old-token\n");

    const { output } = await computer.init(["--no-start"], KEEP);

    assert.match(output, /BRIDGE_HOST=0\.0\.0\.0 is an address to listen on/);
    const after = settings(computer);
    assert.equal(after.BRIDGE_HOST, "192.168.7.20");
    assert.equal(after.BRIDGE_CONNECT_URL, "http://192.168.7.20:9000");
    assert.equal(after.BRIDGE_PREVIEW_PORT, "9001");
    assert.equal(after.BRIDGE_AUTH_TOKEN, "the-old-token");
  });

  test("a new address takes the place of the old one", async (t) => {
    const computer = createComputer(t);
    computer.write(".env.secure", version5(computer, { enabled: "codex" }));
    computer.addProgram("hostname", "echo 10.1.2.3");

    await computer.init(["--no-start"], update());

    assert.equal(settings(computer).BRIDGE_HOST, "10.1.2.3");
    assert.equal(settings(computer).BRIDGE_CONNECT_URL, "http://10.1.2.3:8787");
    assert.equal(settings(computer).BRIDGE_PREVIEW_CONNECT_URL, "http://10.1.2.3:8788");
  });

  test("a computer without an address can be given one", async (t) => {
    const computer = createComputer(t);
    computer.addProgram("hostname", "echo 127.0.0.1");

    const { output } = await computer.init(["--no-start"], [
      ...START,
      ["Space toggles.", ENTER],
      ["Tailscale", ENTER],
      ["Abort", DOWN + ENTER],
      ["Enter LAN IP", `not an address${ENTER}`],
      ["Invalid IPv4", ""],
      ["Abort", DOWN + ENTER],
      ["Enter LAN IP", `192.168.0.9${ENTER}`],
      PHONE_IS_READY,
    ]);

    assert.equal(settings(computer).BRIDGE_HOST, "192.168.0.9", output);
  });

  test("Tailscale can be connected from the wizard", async (t) => {
    const computer = createComputer(t);
    computer.addProgram(
      "tailscale",
      `case "$1" in
up) echo "To authenticate, visit: https://login.tailscale.com/a/123"; : >'${computer.root}/up' ;;
ip) [ -e '${computer.root}/up' ] && echo 100.100.1.2 ;;
esac`,
    );

    const { output } = await computer.init(["--no-start"], [
      ...START,
      ["Space toggles.", ENTER],
      ["Tailscale", DOWN + ENTER],
      ["Abort", ENTER],
      ["https://login.tailscale.com/a/123", ""],
      ["same Tailscale network?", ENTER],
    ]);

    assert.equal(settings(computer).BRIDGE_NETWORK_MODE, "tailscale", output);
    assert.equal(settings(computer).BRIDGE_HOST, "100.100.1.2");
  });
});

describe("npm run secure:setup", { concurrency: 4 }, () => {
  function setup(computer, env) {
    const script = path.join(computer.packageDir, "scripts", "setup-secure-dev.sh");
    return computer.run(script, [], { env });
  }

  test("needs only a network to make a file", async (t) => {
    const computer = createComputer(t);

    const { status, output } = await setup(computer, { BRIDGE_NETWORK_MODE: "local" });

    assert.equal(status, 0, output);
    assert.equal(settings(computer).BRIDGE_HOST, "192.168.7.20");
    assert.equal(settings(computer).BRIDGE_ENABLED_ENGINES, undefined);
  });

  test("changes what the variables say and nothing else", async (t) => {
    const computer = createComputer(t);
    const before = version5(computer, { enabled: "codex,opencode", extra: "CLAWDEX_NODE_BIN=/opt/node/bin/node\n" });
    computer.write(".env.secure", before);

    const { status, output } = await setup(computer, {
      BRIDGE_ENABLED_ENGINES: "codex,opencode,cursor",
      BRIDGE_PORT_OVERRIDE: "9100",
      CURSOR_API_KEY: "key",
    });

    assert.equal(status, 0, output);
    assert.equal(
      computer.read(".env.secure"),
      withoutOldPrograms(before)
        .replaceAll("8787", "9100")
        .replaceAll("8788", "9101")
        .replace("codex,opencode", "codex,opencode,cursor")
        .replace("CURSOR_API_KEY=", "CURSOR_API_KEY=key"),
    );
  });

  test("keeps the lines, comments and quotes of a file that somebody has edited", async (t) => {
    const computer = createComputer(t);
    const lines = [
      "# The bridge in the living room",
      "",
      "export BRIDGE_AUTH_TOKEN='the old token'   ",
      "  BRIDGE_PORT = 1",
      'BRIDGE_PORT="8787"',
      `BRIDGE_WORKDIR="${computer.workspace}"`,
      "MY_FOLDER=/a folder/with # signs and 'quotes'",
      "BRIDGE_ENABLED_ENGINES=codex",
      "#BRIDGE_ENABLED_ENGINES=codex,opencode",
      "BRIDGE_ALLOW_QUERY_TOKEN_AUTH=false",
      "NO_LINE_END_AFTER=this",
    ];
    computer.write(".env.secure", lines.join("\n"));

    const { status, output } = await setup(computer, { BRIDGE_NETWORK_MODE: "local" });

    assert.equal(status, 0, output);
    assert.equal(
      computer.read(".env.secure"),
      `${lines.join("\n")}
BRIDGE_NETWORK_MODE=local
BRIDGE_HOST=192.168.7.20
BRIDGE_PREVIEW_PORT=8788
BRIDGE_CONNECT_URL=http://192.168.7.20:8787
BRIDGE_PREVIEW_CONNECT_URL=http://192.168.7.20:8788
`,
    );
  });

  test("the file belongs to its owner alone, and one that does not is not taken over", async (t) => {
    const computer = createComputer(t);
    const file = path.join(computer.workspace, ".env.secure");
    await setup(computer, { BRIDGE_NETWORK_MODE: "local" });
    assert.equal(fs.statSync(file).mode & 0o777, 0o600);

    fs.chmodSync(file, 0o644);
    const { status, output } = await setup(computer);
    assert.equal(status, 1);
    assert.match(output, /can have come with this folder .*'clawdex init'/);
    assert.equal(fs.statSync(file).mode & 0o777, 0o644);
  });

  for (const [env, message] of [
    [{ BRIDGE_ENABLED_ENGINES: "codex,gemini" }, "unknown agent 'gemini'"],
    [{ BRIDGE_ACTIVE_ENGINE: "gemini" }, "BRIDGE_ACTIVE_ENGINE must be"],
    [{ BRIDGE_NETWORK_MODE: "wifi" }, "BRIDGE_NETWORK_MODE must be"],
    [{ BRIDGE_PORT_OVERRIDE: "87x" }, "BRIDGE_PORT must be a number"],
    [{ BRIDGE_PREVIEW_PORT_OVERRIDE: "8787" }, "BRIDGE_PREVIEW_PORT must be another number"],
  ]) {
    test(`${JSON.stringify(env)} is refused and changes nothing`, async (t) => {
      const computer = createComputer(t);
      const before = version5(computer);
      computer.write(".env.secure", before);

      const { status, output } = await setup(computer, env);

      assert.equal(status, 1);
      assert.match(output, new RegExp(`error: ${message}`));
      assert.equal(computer.read(".env.secure"), before);
    });
  }

  test("in a checkout it gives the token to the mobile app as well", async (t) => {
    const computer = createComputer(t);
    computer.write("apps/mobile/.env.example", "# Example\nEXPO_PUBLIC_HOST_BRIDGE_TOKEN=\nEXPO_PUBLIC_OTHER=1\n");

    await setup(computer, { BRIDGE_NETWORK_MODE: "local", BRIDGE_AUTH_TOKEN: "a token" });

    assert.equal(
      computer.read("apps/mobile/.env"),
      `# Example
EXPO_PUBLIC_HOST_BRIDGE_TOKEN='a token'
EXPO_PUBLIC_OTHER=1
EXPO_PUBLIC_MAC_BRIDGE_TOKEN='a token'
EXPO_PUBLIC_ALLOW_QUERY_TOKEN_AUTH=true
EXPO_PUBLIC_ALLOW_INSECURE_REMOTE_BRIDGE=true
`,
    );
  });
});
