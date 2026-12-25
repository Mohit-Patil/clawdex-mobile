/**
 * Holds the frames of `contracts/legacy` against the app they are made for.
 *
 * The app in the stores does not change together with the bridge, so it decides what these frames mean. They
 * go through the app's own socket client, API client and main screen, and the tests read the screen the way
 * the person with the phone does. What must be on it is worked out from the frames: the files are the only
 * place with the texts.
 */
import { readdirSync, readFileSync } from 'fs';
import path from 'path';
import { createElement } from 'react';
import { AppState, StyleSheet } from 'react-native';
import { SafeAreaProvider } from 'react-native-safe-area-context';
import renderer, { act, type ReactTestInstance, type ReactTestRenderer } from 'react-test-renderer';

import { getChatEngineLabel } from '../../chatEngines';
import { APPROVAL_CATEGORY_ID, parsePushNavigationTarget } from '../../pushNotifications';
import { MainScreen, type MainScreenHandle } from '../../screens/MainScreen';
import { formatTokenCount } from '../../screens/mainScreenHelpers';
import { AppThemeProvider, createAppTheme } from '../../theme';
import { HostBridgeApiClient } from '../client';
import { HostBridgeWsClient } from '../ws';

// The parts of the app that need a real phone. An icon is drawn as its name, so every button has a label.
jest.mock('react-native-worklets', () => jest.requireActual('react-native-worklets/src/mock'));
jest.mock('react-native-reanimated', () => jest.requireActual('react-native-reanimated/mock'));
jest.mock('expo-notifications', () => ({}));
jest.mock('../../hooks/useVoiceRecorder', () => ({ useVoiceRecorder: () => ({ voiceState: 'idle' }) }));
jest.mock('@expo/vector-icons', () => {
  const { createElement: create } = jest.requireActual('react');
  const { Text } = jest.requireActual('react-native');
  return { Ionicons: ({ name }: { name: string }) => create(Text, null, `<${name}>`) };
});

const THEME = createAppTheme('dark');
const SEND = '<arrow-up>';
const STOP = '<square>';

/** Longer than the app waits between two reads of the open chat. */
const POLL_MS = 6_000;
/** Time for the app to act on a frame. A person takes it as "at once". */
const BLINK_MS = 500;
/** The shortest time between two pieces of one text. */
const FRAME_MS = 50;

// What the frames look like is what is tested, so nothing here promises a type for them.
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Json = any;

type Element = ReactTestInstance & {
  children: (Element | string)[];
  findAll(match: (element: Element) => boolean): Element[];
};

jest.useFakeTimers();
jest.setTimeout(30_000);
(AppState as Json).currentState = 'active'; // The person looks at the app.

const FOLDER = path.resolve(__dirname, '../../../../../contracts/legacy');
const files: Json[] = readdirSync(FOLDER)
  .filter((name) => name.endsWith('.json'))
  .map((name) => JSON.parse(readFileSync(path.join(FOLDER, name), 'utf8')));

/** The files that no test has taken yet. */
const untouched = new Set<string>(files.map(({ name }) => name));

/** A file by its name. With its `kind` and `frame` it is a step for `play`. */
function file(name: string): Json {
  const found = files.find((entry) => entry.name === `legacy.${name}`);
  if (!found) {
    throw new Error(`contracts/legacy has no legacy.${name}.json`);
  }
  untouched.delete(found.name);
  return found;
}

const STORED_CHAT = file('thread.read.response').frame.result.thread;

/** The files of one sort, as rows for `it.each`. */
const table = (match: (entry: Json) => boolean): [string, Json][] =>
  files.filter(match).map(({ name }) => [name, file(name.replace('legacy.', ''))]);

const withParams = ({ kind, frame }: Json, params: Json): Json => ({
  kind,
  frame: { ...frame, params: { ...frame.params, ...params } },
});

let lastEventId = Math.max(...files.map(({ frame }) => frame?.eventId ?? 0));
const numbered = (frame: Json): Json => ({ ...frame, eventId: (lastEventId += 1) });

/** Steps that a test puts together. The app drops an event that is not newer than the last one. */
const inOrder = (...steps: Json[]): Json[] =>
  steps.map(({ kind, frame }) => ({ kind, frame: kind === 'notification' ? numbered(frame) : frame }));

/** The words of a text. The app draws them with other quotes and without the signs of markdown. */
const words = (text: string) => text.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, ' ').trim();

/** The app takes an unknown status for a success. A command that was refused must not look like one. */
const orFailed = (status: string, text: string, failure: string) =>
  ['running', 'completed'].includes(status) ? text : failure;

/** What the person reads for each type of item. */
const ITEM_TEXT: Record<string, (item: Json) => string> = {
  userMessage: ({ content }) => content.find((part: Json) => part.type === 'text').text,
  agentMessage: ({ text }) => text,
  reasoning: ({ text }) => `Reasoning ${text}`,
  commandExecution: ({ status, command }) => `${orFailed(status, 'Ran', 'Command failed')} ${command}`,
  fileChange: ({ status, changes: [{ path: changed }] }) =>
    `${orFailed(status, 'Applied file changes', 'File changes failed')} to ${path.win32.basename(changed)}`, // It cuts at "/" and at "\\".
  mcpToolCall: ({ status, server, tool }) =>
    `${orFailed(status, 'Called tool', 'Tool failed')} ${server} ${tool}`,
  toolCall: ({ status, tool }) =>
    `${orFailed(status, status === 'running' ? 'Calling tool' : 'Called tool', 'Tool failed')} ${tool}`,
  contextCompaction: () => 'compacted',
};
const textOf = (item: Json) => words(ITEM_TEXT[item.type](item));
const itemsOf = ({ turns }: Json): Json[] => turns.flatMap((turn: Json) => turn.items);

/** What the app makes of the status of the last turn. */
const CHAT_STATUS: Record<string, string> = {
  in_progress: 'running',
  completed: 'complete',
  failed: 'error',
};

/** The bridge's end of the socket. It keeps the chat that its frames tell: the app draws what it reads. */
class Bridge {
  /** The app's last call of each method. `answer` is there while the call waits for the test. */
  readonly calls = new Map<string, { params: Json; answer?: (frame: Json) => void }>();
  /** Every notification with an event id. */
  readonly sent: Json[] = [];
  /** The errors that the person got for an answer. */
  readonly refusals: string[] = [];
  /** The `requested` frames that still wait for the person. */
  open: Json[] = [];
  queue: Json = { items: [], lastError: null };
  /** Answers that differ from the files, by method. */
  readonly answers: Record<string, Json> = {};
  private readonly thread: Json;
  private socket: Json = null;

  constructor(thread: Json) {
    this.thread = JSON.parse(JSON.stringify(thread));
    (globalThis as Json).WebSocket = jest.fn(() => {
      const send = (text: string) => this.receive(JSON.parse(text));
      this.socket = { readyState: 0, close: jest.fn(), send };
      return this.socket;
    });
  }

  /** Takes the app's connection: a greeting, then once more the frame of every open request. */
  accept() {
    this.socket.readyState = 1;
    this.socket.onopen({});
    this.write(file('connection.state.notification').frame);
    this.open.forEach((frame) => this.write(frame));
  }

  drop() {
    this.socket.readyState = 3;
    this.socket.onclose({});
  }

  /** Sends a notification. The chat has it first: what the app reads is never behind what it was told. */
  send(frame: Json) {
    this.remember(frame);
    this.write(frame);
  }

  /** Answers a call that waits for the test. False when the app does not wait for this answer. */
  answer(method: string, frame: Json): boolean {
    const call = this.calls.get(method);
    if (!call?.answer) {
      return false;
    }
    const { events = [], queue = this.queue, ok } = frame.result ?? {};
    events.forEach((event: Json) => this.remember(event));
    this.queue = queue;
    if (ok) {
      this.close(call.params.id);
    }
    this.calls.delete(method);
    call.answer(frame);
    return true;
  }

  /** Starts a turn with the message that the person sent. */
  startTurn(turnId: string, input: Json) {
    const content = input.map((part: Json) => ({ ...part, text_elements: undefined })); // Only requests have it.
    this.turn(turnId).status = 'in_progress';
    this.put(turnId, { id: `${turnId}:user`, type: 'userMessage', content });
  }

  waiting(kind: 'approval' | 'userInput'): Json[] {
    const method = `bridge/${kind}.requested`;
    return this.open.filter((frame) => frame.method === method).map(({ params }) => params);
  }

  isRunning(): boolean {
    return this.thread.turns.some((turn: Json) => turn.status === 'in_progress');
  }

  /** The chat as `thread/read` gives it, without a tool that waits for an approval: it would look done. */
  read(): Json {
    const waiting = this.waiting('approval').map(({ itemId }) => itemId);
    const turns = this.thread.turns.map((turn: Json) => ({
      ...turn,
      items: turn.items.filter(({ id }: Json) => !waiting.includes(id)),
    }));
    const status = { type: this.isRunning() || this.open.length > 0 ? 'running' : 'idle' };
    return { ...this.thread, turns, status };
  }

  /** Everything the bridge knows, to see whether a frame says something about the chat. */
  state(): string {
    return JSON.stringify([this.thread, this.queue, this.open]);
  }

  private remember(frame: Json) {
    const { method, eventId, params } = frame;
    if (eventId) {
      this.sent.push(frame);
    }
    switch (method) {
      case 'turn/started':
        this.turn(params.turnId).status = 'in_progress';
        break;
      case 'turn/completed':
        // A stopped turn is stored as completed: it is not an error.
        this.turn(params.turnId).status = params.status === 'failed' ? 'failed' : 'completed';
        this.turn(params.turnId).error = params.error;
        break;
      case 'item/started':
      case 'item/completed': {
        const { turnId, item } = params;
        // In the chat a tool that was refused, or ended with an error, has failed.
        const hasFailed = item.status === 'declined' || Boolean(item.exitCode);
        this.put(turnId, hasFailed ? { ...item, status: 'failed' } : item);
        break;
      }
      case 'item/agentMessage/delta':
      case 'item/reasoning/textDelta': {
        const { turnId, itemId, delta } = params;
        const type = method === 'item/agentMessage/delta' ? 'agentMessage' : 'reasoning';
        const before = this.turn(turnId).items.find(({ id }: Json) => id === itemId)?.text ?? '';
        this.put(turnId, { id: itemId, type, text: before + delta });
        break;
      }
      case 'thread/name/updated':
        this.thread.name = params.threadName;
        break;
      case 'bridge/thread/queue/updated':
        this.queue = params;
        break;
      case 'bridge/approval.requested':
      case 'bridge/userInput.requested':
        this.close(params.id);
        this.open.push(frame);
        break;
      case 'bridge/approval.resolved':
      case 'bridge/userInput.resolved':
        this.close(params.id);
    }
  }

  /** The turn with this id. One that was not started here is the work of another program, and is over. */
  private turn(id: string): Json {
    const { turns } = this.thread;
    const found = turns.find((turn: Json) => turn.id === id);
    return found ?? turns[turns.push({ id, status: 'completed', items: [] }) - 1];
  }

  private put(turnId: string, item: Json) {
    const { items } = this.turn(turnId);
    const at = items.findIndex(({ id }: Json) => id === item.id);
    items[at < 0 ? items.length : at] = item;
  }

  private close(requestId: string) {
    this.open = this.open.filter(({ params }) => params.id !== requestId);
  }

  private write(frame: Json) {
    this.socket?.onmessage?.({ data: JSON.stringify(frame) });
  }

  private receive({ id, method, params }: Json) {
    const answer = (frame: Json) => this.write({ ...frame, id });
    if (method in GESTURES) {
      this.calls.set(method, { params, answer });
    } else {
      this.calls.set(method, { params });
      void Promise.resolve().then(() => answer(this.answerFor(method)));
    }
  }

  /** What the app gets when it reads by itself: the chat as it is, or the file for that call. */
  private answerFor(method: string): Json {
    const known: Record<string, Json> = {
      'thread/read': { thread: this.read() },
      'bridge/thread/queue/read': { threadId: this.thread.id, ...this.queue },
      'bridge/approvals/list': this.waiting('approval').reverse(),
      ...this.answers,
    };
    const name = `${method.replace('bridge/', '').replace(/\//g, '.')}.response`;
    const isThere = files.some((entry) => entry.name === `legacy.${name}`);
    return method in known ? { result: known[method] } : file(isThere ? name : 'error.method_removed').frame;
  }
}

/** The app, read and touched the way a person does it. */
class Phone {
  readonly ws = new HostBridgeWsClient('http://localhost:8787');
  readonly api = new HostBridgeApiClient({ ws: this.ws });
  /** The numbered events that came through the socket client. */
  readonly events: Json[] = [];
  private tree?: ReactTestRenderer;
  private screen: MainScreenHandle | null = null;

  constructor(readonly bridge: Bridge) {
    this.ws.onEvent((event) => event.eventId && this.events.push(event));
  }

  connect() {
    this.ws.connect();
    this.bridge.accept();
  }

  async start() {
    const main = createElement(MainScreen, {
      ref: (screen: MainScreenHandle | null) => {
        this.screen = screen;
      },
      api: this.api,
      ws: this.ws,
      bridgeUrl: 'http://localhost:8787',
      onOpenDrawer: () => {},
      onOpenGit: () => {},
    });
    const initialMetrics = {
      frame: { x: 0, y: 0, width: 390, height: 844 },
      insets: { top: 0, left: 0, right: 0, bottom: 0 },
    };
    const themed = createElement(AppThemeProvider, { theme: THEME, children: main });
    await act(async () => {
      this.tree = renderer.create(createElement(SafeAreaProvider, { initialMetrics, children: themed }));
    });
    await act(async () => this.connect());
    await this.wait(POLL_MS);
  }

  async openChat(id: string) {
    await act(async () => this.screen?.openChat(id));
    await this.wait(POLL_MS);
  }

  close() {
    act(() => this.tree?.unmount());
    this.ws.disconnect();
  }

  /** Every text on the screen, from top to bottom. */
  texts(element: Element | string = this.tree?.root as Element): string[] {
    return typeof element === 'string' ? [element] : element.children.flatMap((child) => this.texts(child));
  }

  words(): string {
    return words(this.texts().join(' '));
  }

  /** The texts in the colour of an error. */
  redTexts(): string[] {
    const isRed = ({ props }: Json) => StyleSheet.flatten<Json>(props.style)?.color === THEME.colors.error;
    return (this.tree?.root as Element).findAll(isRed).flatMap((element) => this.texts(element));
  }

  /** Taps the button with this label that is on top, or the one that belongs to another text. */
  async press(label: string, near?: string) {
    const isButton = (element: Element) =>
      typeof element.props.onPress === 'function' &&
      !element.props.disabled &&
      this.texts(element).includes(label);
    const { onPress } = this.find(`"${label}" to tap`, isButton, near).props;
    await act(async () => (onPress as () => void)());
  }

  /** Types into the text field that is on top, or into the one that belongs to another text. */
  async type(text: string, near?: string) {
    const isField = ({ props }: Element) => typeof props.onChangeText === 'function';
    const { onChangeText } = this.find('text field', isField, near).props;
    await act(async () => (onChangeText as (value: string) => void)(text));
  }

  async wait(ms: number) {
    await act(async () => {
      await jest.advanceTimersByTimeAsync(ms);
    });
  }

  async loseConnection() {
    await act(async () => this.bridge.drop());
    await this.wait(POLL_MS);
    await act(async () => this.bridge.accept());
  }

  /** The last element that matches, in the smallest part of the screen that has it and the text `near`. */
  private find(what: string, match: (element: Element) => boolean, near = ''): Element {
    const screen = this.tree?.root as Element;
    const isPart = (part: Element) => this.texts(part).includes(near) && part.findAll(match).length > 0;
    const part = near ? screen.findAll(isPart).at(-1) : screen;
    const found = part?.findAll(match).at(-1);
    if (!found) {
      throw new Error(`There is no ${what} on the screen:\n${this.texts().join('\n')}`);
    }
    return found;
  }
}

let phone: Phone;
afterEach(() => phone.close());

/** Starts the app. `prepare` sets the bridge up before the app connects. */
async function startApp(thread: Json = STORED_CHAT, prepare: (bridge: Bridge) => void = () => {}) {
  const bridge = new Bridge(thread);
  prepare(bridge);
  phone = new Phone(bridge);
  await phone.start();
}

async function openChat(thread: Json, prepare?: (bridge: Bridge) => void) {
  await startApp(thread, prepare);
  await phone.openChat(thread.id);
}

/** The chat that a frame is about, before that frame: empty, or in the middle of the frame's turn. */
function chatBefore({ method, params }: Json): Json {
  const id: string = params.threadId ?? STORED_CHAT.id;
  const isInTurn = params.turnId && !['turn/started', 'item/completed'].includes(method);
  const turns = isInTurn ? [{ id: params.turnId, status: 'in_progress', items: [] }] : [];
  return { ...STORED_CHAT, id, engine: id.split(':')[0], name: 'A chat', turns };
}

const expectWords = (...texts: string[]) =>
  texts.forEach((text) => expect(phone.words()).toContain(words(text)));

/** What the person sees agrees with what the bridge knows. */
function expectTrueScreen() {
  const { bridge } = phone;
  const texts = phone.texts();
  expect(texts.includes(STOP)).toBe(bridge.isRunning());
  if (!bridge.isRunning()) {
    expect(texts).not.toContain('Working');
  }
  if (bridge.read().turns.at(-1)?.status !== 'failed') {
    expect(texts).not.toContain('Turn failed');
  }
  // The app says in red what went wrong, and two of its buttons are red.
  const known = ['Deny', 'Cancel', ...bridge.refusals];
  expect(phone.redTexts().filter((text) => !known.some((part) => text.includes(part)))).toEqual([]);

  const approval = bridge.waiting('approval').at(-1);
  expect(texts.includes('Approval requested')).toBe(Boolean(approval));
  if (approval) {
    expectWords(approval.command, approval.reason ?? '');
    expect(texts).toEqual(expect.arrayContaining(['Deny', 'Allow once', 'Session']));
    expect(texts.includes('Allow similar')).toBe(Boolean(approval.proposedExecpolicyAmendment?.length));
    expect(phone.words()).not.toContain(words(`Ran ${approval.command}`)); // It waits for the answer.
  }

  const question = bridge.waiting('userInput').at(-1);
  expect(texts.includes('Clarification needed')).toBe(Boolean(question));
  question?.questions.forEach(({ header, question: text, options }: Json) => {
    expectWords(header, text);
    options?.forEach(({ label, description }: Json) => expectWords(label, description));
  });
  // A question switches the app to plan mode. Nothing else may: the next message would ask for a plan.
  if (!bridge.sent.some(({ method }) => method === 'bridge/userInput.requested')) {
    expect(texts).not.toContain('Plan mode');
  }

  const { items: [queued], lastError } = bridge.queue;
  expect(texts.includes('Queued message')).toBe(Boolean(queued));
  if (queued) {
    expectWords(queued.content);
  }
  if (lastError) {
    expectWords(lastError.message);
  }
}

/** The whole chat is in the app's own model and on the screen, every message once. */
async function expectWholeChat() {
  const { bridge } = phone;
  const thread = bridge.read();
  const items = itemsOf(thread);
  const chat = await phone.api.getChat(thread.id);
  expect(chat.status).toBe(CHAT_STATUS[thread.turns.at(-1)?.status] ?? 'idle');
  expect(chat.messages.map(({ content }) => words(content))).toEqual(
    items.map((item) => expect.stringContaining(textOf(item)))
  );

  // The app keeps the agent's thoughts to itself for Codex, and folds a long row of tools.
  const screen = phone.words();
  const missing = items.filter((item) => item.type !== 'reasoning' && !screen.includes(textOf(item)));
  const folded = phone.texts().map((text) => Number(/^\+(\d+) more$/.exec(text)?.[1] ?? 0));
  expect(missing.map(textOf)).toHaveLength(folded.reduce((sum, count) => sum + count, 0));

  // A chat without a name has its first message as title, too.
  const messages = items.filter(({ type }) => type === 'userMessage').map(textOf);
  const drawn = thread.name ? messages : [messages[0], ...messages];
  messages.forEach((text) =>
    expect(screen.split(text)).toHaveLength(drawn.filter((other) => other === text).length + 1)
  );
  if (chat.status === 'complete' && bridge.open.length === 0) {
    expectWords('Turn completed');
  }
}

/** What a notification says at once, besides what `expectTrueScreen` looks at. */
const NOTICES: Record<string, (params: Json) => void> = {
  'bridge/connection/state': ({ status }) => expectWords(status),
  'thread/status/changed': () => {}, // It comes with the start or the end of a turn, which says it.
  'turn/started': () => expectWords('Working'),
  'turn/completed': ({ error }) => error && expectWords(`Turn failed ${error.message}`),
  'thread/tokenUsage/updated': ({ tokenUsage, modelContextWindow }) =>
    expectWords([tokenUsage.last.totalTokens, modelContextWindow].map(formatTokenCount).join(' / ')),
  'thread/name/updated': ({ threadName }) => expectWords(threadName),
  'account/rateLimits/updated': ({ rateLimits: { primary, secondary } }) =>
    [primary, secondary]
      .filter(Boolean)
      .forEach(({ usedPercent }) => expect(phone.texts()).toContain(`${100 - usedPercent}%`)),
};

/** What it says after the next poll. By then the greeting is gone, and the app has read a new piece of text. */
const LATER: typeof NOTICES = {
  ...NOTICES,
  'bridge/connection/state': () => {},
  'item/agentMessage/delta': ({ delta }) => expectWords(delta),
};

const BUTTONS: Record<string, string> = {
  accept: 'Allow once',
  acceptForSession: 'Session',
  decline: 'Deny',
};

/** What the person does to make the app send a call, and what the call must then say as the file does. */
const GESTURES: Record<string, (params: Json) => Promise<Json>> = {
  'turn/start': async ({ input }) => {
    await phone.type(input[0].text);
    await phone.press(SEND);
    return { input };
  },
  'bridge/thread/queue/send': async ({ threadId, content, turnStart }) => ({
    threadId,
    content,
    turnStart: await GESTURES['turn/start'](turnStart),
  }),
  'turn/interrupt': async (params) => {
    await phone.press(STOP);
    return params;
  },
  'bridge/approvals/resolve': async (params) => {
    if (!phone.bridge.waiting('approval').some(({ id }) => id === params.id)) {
      return null; // The person answers on a second phone, too late.
    }
    await phone.press(BUTTONS[params.decision] ?? 'Allow similar');
    return params;
  },
  'bridge/userInput/resolve': async (params) => {
    for (const { id, question, options } of phone.bridge.waiting('userInput').at(-1)?.questions) {
      const answer = params.answers[id].answers.join(', ');
      if (options?.some(({ label }: Json) => label === answer)) {
        await phone.press(answer, question);
      } else {
        await phone.type(answer, question);
      }
    }
    await phone.press('Submit answers');
    return params;
  },
  'bridge/events/replay': async (params) => {
    await phone.loseConnection();
    return params;
  },
};

/** The names of the fields, with those of a turn inside. The values are up to the person's settings. */
const fieldsOf = (params: Json) => Object.keys({ ...params, ...params?.turnStart }).sort();

/** Makes the app send a call. `result` is what the call will get: with a turn, the message is in the chat. */
async function sendCall({ method, params }: Json, result: Json) {
  const expected = await GESTURES[method]?.(params);
  if (!expected) {
    return; // The app reads by itself.
  }
  await phone.wait(0);
  const call = phone.bridge.calls.get(method);
  expect(call?.params).toMatchObject(expected);
  expect(fieldsOf(call?.params)).toEqual(fieldsOf(params));
  const turnId = result?.turnId ?? result?.turn?.id;
  if (turnId) {
    phone.bridge.startTurn(turnId, (params.turnStart ?? params).input);
  }
}

/**
 * Plays steps in their order: the bridge sends its frames, and the person does what makes the app send the
 * others. With a pause between them the screen is checked after each frame, at once and after the next poll.
 */
async function play(steps: Json[], pause = POLL_MS) {
  const { bridge } = phone;
  for (const [index, { kind, frame }] of steps.entries()) {
    const { id, method, params } = frame;
    const partner = steps.find((step) => id && step.frame.id === id && step.kind !== kind)?.frame;
    if (kind === 'request') {
      await sendCall(frame, partner?.result);
      continue;
    }

    // The app reads by itself, and gets what the frames before have told. The file must say the same.
    if (partner?.method === 'thread/read') {
      const { status, turns } = bridge.read();
      expect(frame.result.thread).toEqual({ ...frame.result.thread, status, turns });
    }
    if (partner?.method === 'bridge/approvals/list') {
      expect(frame.result).toEqual(bridge.waiting('approval').reverse());
    }
    const before = { state: bridge.state(), texts: phone.texts() };
    let isRefusal = false;
    await act(async () => {
      if (kind === 'notification') {
        bridge.send(frame);
      } else {
        isRefusal = bridge.answer(partner?.method, frame) && kind === 'error';
      }
    });
    if (isRefusal) {
      bridge.refusals.push(frame.error.message);
    }
    await phone.wait(pause ? BLINK_MS : FRAME_MS);

    // The end of one request and the next one belong together. Between them the app shows no request.
    const next = steps[index + 1];
    const isWhole = next?.kind !== 'notification' || !/\.(requested|resolved)$/.test(next.frame.method);
    if (pause && isWhole) {
      NOTICES[method]?.(params);
      if (kind === 'notification' && !NOTICES[method] && bridge.state() === before.state) {
        expect(phone.texts()).toEqual(before.texts);
      }
      if (isRefusal) {
        expectWords(frame.error.message);
      }
      expectTrueScreen();
      await phone.wait(pause);
      LATER[method]?.(params);
      expectTrueScreen();
      await expectWholeChat();
    }
  }
  await phone.wait(POLL_MS);
  expectTrueScreen();
  await expectWholeChat();
  if (!bridge.isRunning() && bridge.open.length === 0) {
    expect(phone.texts()).toContain('Default mode'); // The plan mode that a question brought is over, too.
  }
  expect(phone.events).toEqual(bridge.sent);
}

describe('the main screen', () => {
  // `play` takes a turn that never ends for the truth, too. But a scenario is a whole story.
  const scenarios = table((entry) => entry.frames);

  it.each(scenarios)('tells the truth after every frame of %s', async (_name, { frames }) => {
    await openChat(chatBefore(frames[0].frame));
    await play(frames);
    expectWords('Turn completed');
  });

  it.each(scenarios)('tells the truth after %s at full speed', async (_name, { frames }) => {
    await openChat(chatBefore(frames[0].frame));
    await play(frames, 0);
    expectWords('Turn completed');
  });

  // `thread/status/changed` never comes alone. The scenarios have it in its place.
  const isNews = ({ kind, frame }: Json) =>
    kind === 'notification' && frame.method !== 'thread/status/changed';
  it.each(table(isNews))('shows what %s says', async (_name, step) => {
    await openChat(chatBefore(step.frame), (bridge) => {
      // The quota on the screen must come from the frame, not from what the app reads.
      bridge.answers['account/rateLimits/read'] = { rateLimits: null };
    });
    await play([step]);
  });

  const chatOf = ({ frame, frames = [{ frame }] }: Json) => frames.at(-1).frame?.result?.thread;
  const hasChat = (entry: Json) => chatOf(entry)?.turns?.length > 0;
  it.each(table(hasChat))('draws the chat of %s', async (_name, entry) => {
    const thread = chatOf(entry);
    await openChat(thread, (bridge) => {
      bridge.answers['thread/read'] = { thread };
    });
    expectTrueScreen();
    await expectWholeChat();
  });

  it('offers every agent and model for a new chat', async () => {
    const { activeEngine, availableEngines } = file('capabilities.read.response').frame.result;
    const labels: string[] = availableEngines.map(getChatEngineLabel);
    expect(new Set(labels).size).toBe(labels.length); // The app calls an unknown agent Codex.
    await startApp();
    NOTICES['account/rateLimits/updated'](file('account.rateLimits.read.response').frame.result);
    await phone.press(getChatEngineLabel(activeEngine));
    expectWords(...labels);
    await phone.press('Close');
    await phone.press(phone.texts().find((text) => text.includes(' · ')) ?? 'the model');
    await phone.press('Change model');
    file('model.list.response').frame.result.data.forEach(({ displayName, description }: Json) =>
      expectWords(displayName, description)
    );
  });

  it('starts a chat and sends its first message', async () => {
    await startApp(file('thread.start.response').frame.result.thread);
    await play([file('turn.start.request'), file('turn.start.response')]);
  });

  const message = file('queue.send.request');
  const isAnswer = ({ kind, frame }: Json) =>
    kind === 'error' || (kind === 'response' && frame.id === message.frame.id);
  it.each(table(isAnswer))('shows what becomes of a message after %s', async (_name, { kind, frame }) => {
    await openChat(chatBefore(message.frame));
    await play([message, { kind, frame: { ...frame, id: message.frame.id } }]);
    if (kind === 'response') {
      expectWords(message.frame.params.content); // Sent or waiting, the message is still there.
    }
  });

  it('stops a turn', async () => {
    const stop = file('turn.interrupt.request');
    const { threadId, turnId } = stop.frame.params;
    const end = file('turn.completed.interrupted.notification');
    const turn = { ...end.frame.params.turn, id: turnId };
    await openChat(chatBefore(stop.frame));
    await play([stop, file('turn.interrupt.response'), withParams(end, { threadId, turnId, turn })]);
  });

  it('keeps a message that has to wait, and says why it waits', async () => {
    const start = file('turn.started.notification');
    const held = withParams(file('queue.updated.notification'), file('queue.read.response').frame.result);
    await openChat(chatBefore(start.frame));
    await play(inOrder(start, message, file('queue.send.queued.response'), held));
  });

  it('catches up after a lost connection', async () => {
    const request = file('events.replay.request');
    const missed = file('events.replay.response');
    const { kind, frame } = file('git.updated.notification');
    const seen = { kind, frame: { ...frame, eventId: request.frame.params.afterEventId } };
    await openChat(chatBefore(missed.frame.result.events[0]));
    await play([seen, request, missed]);
  });

  it('never says "Working" about a chat that another program works on', async () => {
    const { frames } = file('scenario.turn');
    const items = frames.filter(({ frame }: Json) => frame.method === 'item/completed');
    const end = frames.filter(({ frame }: Json) => frame.method === 'thread/status/changed').at(-1);
    await openChat(chatBefore(items[0].frame));
    await play([...items, end]);
  });

  // The live frame of such a command must not say "failed": the app would take the turn for failed.
  it.each([
    ['was refused', { status: 'declined' }],
    ['ended with an error', { status: 'completed', exitCode: 1 }],
  ])('says that a command failed which %s, but not the turn', async (_how, end) => {
    const start = file('turn.started.notification');
    const { threadId, turnId } = start.frame.params;
    const item = { id: 'tool', type: 'commandExecution', command: 'npm run build', ...end };
    const done = withParams(file('item.completed.notification'), { threadId, turnId, item });
    await openChat(chatBefore(start.frame));
    await play(inOrder(start, done));
    expectWords('Command failed npm run build', 'Working');
  });
});

/** What can happen to a request of the agent, as steps. */
function lifeOf(kind: string): Json {
  const isApproval = kind === 'approval';
  const calls = isApproval ? 'approvals' : 'userInput';
  const asked = file(`${kind}.requested.notification`);
  const { id, threadId, turnId, questions } = asked.frame.params;
  const command = 'the older request';
  const older = isApproval ? { command } : { questions: [{ ...questions[0], question: command }] };
  const answer = withParams(file(`${calls}.resolve.request`), { id });
  const turnEnd = file('turn.completed.notification');
  const turn = { ...turnEnd.frame.params.turn, id: turnId };
  return {
    asked,
    older: withParams(asked, { id: `${id}-older`, ...older }),
    answer,
    accepted: file(`${calls}.resolve.response`),
    refused: { kind: 'error', frame: { ...file('error.approval_not_found').frame, id: answer.frame.id } },
    closed: withParams(file(`${kind}.resolved.notification`), { id, threadId }),
    turnEnd: withParams(turnEnd, { threadId, turnId, turn }),
    list: file(`${calls}.list.response`).frame.result,
  };
}

describe.each(['approval', 'userInput'])('a request of the kind %s', (kind) => {
  const { asked, older, answer, accepted, refused, closed, turnEnd, list } = lifeOf(kind);

  it('waits for the person and takes the answer', async () => {
    await openChat(chatBefore(asked.frame));
    await play(inOrder(asked, answer, accepted, closed));
  });

  it('is on the screen of an app that connects later', async () => {
    const listed = list.map((params: Json) => ({ ...asked, frame: { ...asked.frame, params } }));
    await openChat(chatBefore(asked.frame), (bridge) =>
      inOrder(older, ...listed).forEach(({ frame }) => bridge.send(frame))
    );
    expectTrueScreen();
  });

  // The end of a turn takes a question from the app and ends the plan mode that came with it. So the question
  // is sent again after the end of its turn, and the end of the turn after the end of the question.
  it('can be answered after the end of its turn', async () => {
    await openChat(chatBefore(asked.frame));
    await play(inOrder(asked, turnEnd, asked, answer, accepted, closed, turnEnd));
  });

  it('waits in its chat while the person is somewhere else', async () => {
    const chat = chatBefore(asked.frame);
    await startApp(chat);
    await act(async () =>
      inOrder(asked, turnEnd, asked).forEach(({ frame }) => phone.bridge.send(frame))
    );
    await phone.openChat(chat.id);
    expectTrueScreen();
    await play(inOrder(answer, accepted, closed, turnEnd));
  });

  it('comes back when a newer one is answered', async () => {
    await openChat(chatBefore(asked.frame));
    await play(inOrder(older, asked, answer, accepted, closed, older));
  });

  it('goes away when it is over', async () => {
    await openChat(chatBefore(asked.frame));
    await play(inOrder(asked, answer, refused, closed));
  });

  it('can be answered again after a refused answer', async () => {
    await openChat(chatBefore(asked.frame));
    await play(inOrder(asked, answer, refused, closed, asked));
    await play(inOrder(answer, accepted, closed));
  });
});

describe('the answer', () => {
  const { asked: approval, answer: decided, accepted, closed } = lifeOf('approval');
  const amendment = { execpolicy_amendment: approval.frame.params.proposedExecpolicyAmendment };
  const decisions = [...Object.keys(BUTTONS), { acceptWithExecpolicyAmendment: amendment }];
  it.each(decisions)('is %j after a tap on its button', async (decision) => {
    await openChat(chatBefore(approval.frame));
    await play(inOrder(approval, withParams(decided, { decision }), accepted, closed));
  });

  it('comes in pieces when the label has a comma', async () => {
    const { asked, answer } = lifeOf('userInput');
    const [question] = asked.frame.params.questions;
    const options = [{ label: 'a.ts,  b.ts', description: '' }];
    await openChat(chatBefore(asked.frame));
    await play(inOrder(withParams(asked, { questions: [{ ...question, options }] })));
    await phone.press(options[0].label);
    await phone.press('Submit answers');
    const { answers } = phone.bridge.calls.get(answer.frame.method)?.params;
    expect(answers).toEqual({ [question.id]: { answers: ['a.ts', 'b.ts'] } });
  });
});

describe('the rest of the app', () => {
  beforeEach(() => {
    phone = new Phone(new Bridge(STORED_CHAT));
    phone.connect();
  });

  const CALLS: Record<string, (params: Json) => Promise<unknown>> = {
    'thread/list': (params) => phone.api.listChats(params),
    'thread/read': ({ threadId }) => phone.api.getChat(threadId),
    'thread/start': (params) => phone.api.createChat(params),
    'turn/steer': ({ threadId, expectedTurnId, input: [{ text }] }) =>
      phone.api.steerChatTurn(threadId, expectedTurnId, { content: text }),
  };
  const isCall = ({ kind, frame }: Json) => kind === 'request' && frame.method in CALLS;
  it.each(table(isCall))('sends %s', async (_name, { frame: { method, params } }) => {
    await CALLS[method](params);
    expect(phone.bridge.calls.get(method)?.params).toEqual(params);
  });

  it('lists every chat', async () => {
    const { data } = file('thread.list.response').frame.result;
    const updatedAt = expect.stringMatching(/^20\d\d-/); // Not a year in the far future: the unit is right.
    expect(await phone.api.listChats()).toEqual(
      data.map(({ id, engine, name, cwd }: Json) =>
        expect.objectContaining({ id, engine, title: name ?? expect.any(String), cwd, updatedAt })
      )
    );
  });

  // Two answers for the settings. The app puts what it knows of the account beside the rest.
  const READS: Record<string, () => Promise<unknown>> = {
    'legacy.account.read.response': () => phone.api.readAccount(),
    'legacy.cursor.credentials.read.response': () => phone.api.readCursorCredentials(),
  };
  it.each(table(({ name }) => name in READS))('reads %s', async (name, { frame }) => {
    const { account, ...rest } = frame.result;
    expect(await READS[name]()).toMatchObject({ ...account, ...rest });
  });

  const isPush = ({ kind, frame }: Json) => kind === 'http' && Array.isArray(frame.request.body);
  it.each(table(isPush))('opens the chat of %s, and has buttons for an approval only', (name, { frame }) => {
    const isApproval = name === 'legacy.push.payload.approval';
    for (const { data, categoryId } of frame.request.body) {
      const { threadId, approvalId } = data;
      expect(parsePushNavigationTarget(data)).toEqual({ type: expect.any(String), threadId, approvalId });
      // The buttons say yes or no to the request with this id, and the app does not show what it is about.
      expect(categoryId).toBe(isApproval ? APPROVAL_CATEGORY_ID : undefined);
      expect(isApproval).toBe(isApproval && Boolean(approvalId));
    }
  });
});

// The last test: by now the others have taken what they play.
it('leaves no file out', () => {
  expect([...untouched]).toEqual([
    'legacy.thread.resume.request', // The app sends other fields, and goes on whatever the answer is.
    'legacy.thread.status.changed.notification', // It never comes alone. The scenarios have it.
  ]);
});
