import { Ionicons } from '@expo/vector-icons';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Alert,
  KeyboardAvoidingView,
  type NativeSyntheticEvent,
  Platform,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  TextInput,
  type TextInputKeyPressEventData,
  View,
} from 'react-native';
import { SafeAreaView } from 'react-native-safe-area-context';

import type { HostBridgeApiClient } from '../api/client';
import type { HostBridgeWsClient } from '../api/ws';
import { useAppTheme, type AppTheme } from '../theme';

interface TerminalScreenProps {
  api: HostBridgeApiClient;
  ws: HostBridgeWsClient;
  defaultCwd?: string | null;
  onOpenDrawer: () => void;
}

const MAX_COMMAND_HISTORY = 50;
const MAX_OUTPUT_CHARS = 200_000;

/**
 * A single line in the scrollback. `command`/`exit` lines are styled distinctly
 * from streamed `stdout`/`stderr` so the transcript reads like a real terminal.
 */
type ScrollbackEntry = {
  id: string;
  kind: 'command' | 'stdout' | 'stderr' | 'exit' | 'error';
  text: string;
};

let scrollbackSeq = 0;
const nextEntryId = () => `${Date.now()}-${(scrollbackSeq += 1)}`;

const makeExecId = () =>
  `term-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;

export function TerminalScreen({ api, ws, defaultCwd, onOpenDrawer }: TerminalScreenProps) {
  const theme = useAppTheme();
  const styles = useMemo(() => createStyles(theme), [theme]);
  const [command, setCommand] = useState('pwd');
  const [scrollback, setScrollback] = useState<ScrollbackEntry[]>([]);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [execDisabled, setExecDisabled] = useState(false);
  const [history, setHistory] = useState<string[]>([]);

  const scrollRef = useRef<ScrollView>(null);
  // The exec currently streaming; chunks for other execIds are ignored.
  const activeExecIdRef = useRef<string | null>(null);
  const draftCommandRef = useRef('');
  // -1 means "editing a fresh command"; otherwise an index into `history`.
  // A ref because it is pure navigation bookkeeping and is never rendered.
  const historyCursorRef = useRef(-1);

  const appendEntry = useCallback((entry: Omit<ScrollbackEntry, 'id'>) => {
    setScrollback((prev) => {
      const next = [...prev, { ...entry, id: nextEntryId() }];
      // Bound transcript growth so long-lived sessions don't leak memory.
      let total = 0;
      let startIndex = next.length;
      for (let index = next.length - 1; index >= 0; index -= 1) {
        total += next[index].text.length;
        startIndex = index;
        if (total > MAX_OUTPUT_CHARS) {
          break;
        }
      }
      return startIndex > 0 ? next.slice(startIndex) : next;
    });
  }, []);

  // Append a streamed chunk onto the trailing entry of the same stream so partial
  // lines coalesce, mirroring how a real terminal renders incremental output.
  const appendChunk = useCallback((stream: 'stdout' | 'stderr', chunk: string) => {
    if (!chunk) {
      return;
    }
    setScrollback((prev) => {
      const last = prev[prev.length - 1];
      if (last && last.kind === stream) {
        const merged: ScrollbackEntry = { ...last, text: last.text + chunk };
        return [...prev.slice(0, -1), merged];
      }
      return [...prev, { id: nextEntryId(), kind: stream, text: chunk }];
    });
  }, []);

  useEffect(() => {
    const unsubscribeOutput = api.onTerminalOutput((event) => {
      if (event.execId !== activeExecIdRef.current) {
        return;
      }
      appendChunk(event.stream, event.chunk);
    });
    const unsubscribeExit = api.onTerminalExit((event) => {
      if (event.execId !== activeExecIdRef.current) {
        return;
      }
      activeExecIdRef.current = null;
      setRunning(false);
      const codeLabel = event.timedOut
        ? 'timed out'
        : `exit ${event.code === null ? 'unknown' : String(event.code)}`;
      const truncatedSuffix = event.truncated ? ' · output truncated' : '';
      appendEntry({
        kind: 'exit',
        text: `↳ ${codeLabel} · ${event.durationMs}ms${truncatedSuffix}`,
      });
    });

    return () => {
      unsubscribeOutput();
      unsubscribeExit();
    };
  }, [api, appendChunk, appendEntry]);

  // Surface bridge connectivity loss so a hung "running" state is never silent.
  useEffect(() => {
    return ws.onStatus((connected) => {
      if (!connected && activeExecIdRef.current) {
        activeExecIdRef.current = null;
        setRunning(false);
        appendEntry({
          kind: 'error',
          text: '↳ disconnected from bridge before the command finished',
        });
      }
    });
  }, [appendEntry, ws]);

  const scrollToEnd = useCallback(() => {
    scrollRef.current?.scrollToEnd({ animated: true });
  }, []);

  useEffect(() => {
    scrollToEnd();
  }, [scrollback, scrollToEnd]);

  const pushHistory = useCallback((entry: string) => {
    setHistory((prev) => {
      const deduped = prev.filter((item) => item !== entry);
      const next = [...deduped, entry];
      return next.length > MAX_COMMAND_HISTORY
        ? next.slice(next.length - MAX_COMMAND_HISTORY)
        : next;
    });
  }, []);

  const executeCommand = useCallback(
    async (trimmed: string) => {
      const execId = makeExecId();
      activeExecIdRef.current = execId;
      setRunning(true);
      setError(null);
      appendEntry({ kind: 'command', text: `$ ${trimmed}` });

      try {
        await api.runTerminalStream({
          command: trimmed,
          cwd: defaultCwd ?? undefined,
          execId,
        });
        // The `bridge/terminal/exit` notification finalizes state; if it never
        // arrives the disconnect handler clears `running`.
      } catch (err) {
        if (activeExecIdRef.current === execId) {
          activeExecIdRef.current = null;
          setRunning(false);
        }
        const message = (err as Error).message ?? 'Terminal command failed';
        if (isTerminalDisabledError(message)) {
          setExecDisabled(true);
        }
        setError(message);
        appendEntry({ kind: 'error', text: `↳ ${message}` });
      }
    },
    [api, appendEntry, defaultCwd]
  );

  const runCommand = useCallback(() => {
    const trimmed = command.trim();
    if (!trimmed || running || execDisabled) {
      return;
    }

    pushHistory(trimmed);
    historyCursorRef.current = -1;
    draftCommandRef.current = '';

    Alert.alert('Run command?', trimmed, [
      { text: 'Cancel', style: 'cancel' },
      {
        text: 'Run',
        onPress: () => {
          void executeCommand(trimmed);
        },
      },
    ]);
  }, [command, execDisabled, executeCommand, pushHistory, running]);

  const recallHistory = useCallback(
    (direction: 'older' | 'newer') => {
      if (history.length === 0) {
        return;
      }

      const cursor = historyCursorRef.current;
      if (direction === 'older') {
        if (cursor === -1) {
          // Stepping into history: remember the in-progress draft to restore.
          draftCommandRef.current = command;
          const nextIndex = history.length - 1;
          historyCursorRef.current = nextIndex;
          setCommand(history[nextIndex]);
          return;
        }
        const nextIndex = Math.max(0, cursor - 1);
        historyCursorRef.current = nextIndex;
        setCommand(history[nextIndex]);
        return;
      }

      if (cursor === -1) {
        return;
      }
      const nextIndex = cursor + 1;
      if (nextIndex >= history.length) {
        historyCursorRef.current = -1;
        setCommand(draftCommandRef.current);
        return;
      }
      historyCursorRef.current = nextIndex;
      setCommand(history[nextIndex]);
    },
    [command, history]
  );

  const handleKeyPress = useCallback(
    (event: NativeSyntheticEvent<TextInputKeyPressEventData>) => {
      const key = event.nativeEvent.key;
      if (key === 'ArrowUp') {
        recallHistory('older');
      } else if (key === 'ArrowDown') {
        recallHistory('newer');
      }
    },
    [recallHistory]
  );

  const handleSelectRecent = useCallback((entry: string) => {
    setCommand(entry);
    historyCursorRef.current = -1;
    draftCommandRef.current = '';
  }, []);

  const handleClear = useCallback(() => {
    setScrollback([]);
    setError(null);
  }, []);

  const handleChangeCommand = useCallback((value: string) => {
    setCommand(value);
    // Typing exits history navigation back to a fresh draft.
    historyCursorRef.current = -1;
  }, []);

  const recentCommands = useMemo(
    () => [...history].reverse().slice(0, 8),
    [history]
  );

  const runDisabled = running || execDisabled || !command.trim();
  const hasScrollback = scrollback.length > 0;

  return (
    <SafeAreaView style={styles.container}>
      <View style={styles.header}>
        <Pressable onPress={onOpenDrawer} hitSlop={8} style={styles.menuBtn}>
          <Ionicons name="menu" size={22} color={theme.colors.textMuted} />
        </Pressable>
        <Ionicons name="terminal" size={16} color={theme.colors.textMuted} />
        <Text style={styles.headerTitle}>Terminal</Text>
        <View style={styles.headerSpacer} />
        <Pressable
          accessibilityLabel="Clear terminal output"
          onPress={handleClear}
          disabled={!hasScrollback}
          hitSlop={8}
          style={({ pressed }) => [
            styles.clearBtn,
            pressed && hasScrollback && styles.clearBtnPressed,
          ]}
        >
          <Ionicons
            name="trash-outline"
            size={16}
            color={hasScrollback ? theme.colors.textMuted : theme.colors.border}
          />
        </Pressable>
      </View>

      <KeyboardAvoidingView
        style={styles.body}
        behavior={Platform.OS === 'ios' ? 'padding' : undefined}
      >
        <View style={styles.terminalWindow}>
          {/* macOS-style window header */}
          <View style={styles.windowHeader}>
            <View style={styles.trafficLights}>
              <View style={[styles.trafficLight, { backgroundColor: '#FF5F56' }]} />
              <View style={[styles.trafficLight, { backgroundColor: '#FFBD2E' }]} />
              <View style={[styles.trafficLight, { backgroundColor: '#8A93A5' }]} />
            </View>
            <Text style={styles.windowTitle}>bash — 80x24</Text>
            <View style={styles.trafficLightsPlaceholder} />
          </View>

          <ScrollView
            ref={scrollRef}
            style={styles.output}
            contentContainerStyle={styles.outputContent}
            onContentSizeChange={scrollToEnd}
          >
            {hasScrollback ? (
              scrollback.map((entry) => (
                <Text
                  key={entry.id}
                  selectable
                  style={[styles.outputText, scrollbackStyle(styles, entry.kind)]}
                >
                  {entry.text}
                </Text>
              ))
            ) : (
              <Text selectable style={styles.outputText}>
                {execDisabled
                  ? 'Terminal execution is disabled on this bridge.'
                  : 'Run a command to see streamed output.'}
              </Text>
            )}
          </ScrollView>
        </View>

        {execDisabled ? (
          <View style={styles.disabledBanner}>
            <Ionicons
              name="lock-closed-outline"
              size={14}
              color={theme.colors.warning}
            />
            <Text style={styles.disabledBannerText}>
              Terminal execution is disabled on this bridge.
            </Text>
          </View>
        ) : error ? (
          <Text style={styles.errorText}>{error}</Text>
        ) : null}

        {recentCommands.length > 0 && !execDisabled ? (
          <ScrollView
            horizontal
            showsHorizontalScrollIndicator={false}
            style={styles.recentRow}
            contentContainerStyle={styles.recentRowContent}
            keyboardShouldPersistTaps="handled"
          >
            {recentCommands.map((entry, index) => (
              <Pressable
                key={`${entry}-${index}`}
                onPress={() => handleSelectRecent(entry)}
                style={({ pressed }) => [
                  styles.recentChip,
                  pressed && styles.recentChipPressed,
                ]}
              >
                <Ionicons
                  name="time-outline"
                  size={12}
                  color={theme.colors.textMuted}
                />
                <Text style={styles.recentChipText} numberOfLines={1}>
                  {entry}
                </Text>
              </Pressable>
            ))}
          </ScrollView>
        ) : null}

        <View style={styles.inputRow}>
          <Text style={styles.prompt}>$</Text>
          <TextInput
            style={styles.input}
            value={command}
            onChangeText={handleChangeCommand}
            onKeyPress={handleKeyPress}
            editable={!execDisabled}
            keyboardAppearance={theme.keyboardAppearance}
            autoCapitalize="none"
            autoCorrect={false}
            returnKeyType="send"
            onSubmitEditing={runCommand}
            placeholder={execDisabled ? 'terminal disabled' : 'command'}
            placeholderTextColor={theme.colors.textMuted}
          />
          <Pressable
            onPress={runCommand}
            disabled={runDisabled}
            style={({ pressed }) => [
              styles.runBtn,
              pressed && !runDisabled && styles.runBtnPressed,
              runDisabled && styles.runBtnDisabled,
            ]}
          >
            <Ionicons
              name={running ? 'ellipsis-horizontal' : 'play'}
              size={14}
              color={runDisabled ? theme.colors.textMuted : theme.colors.accentText}
            />
          </Pressable>
        </View>
      </KeyboardAvoidingView>
    </SafeAreaView>
  );
}

function isTerminalDisabledError(message: string): boolean {
  return message.toLowerCase().includes('terminal execution is disabled');
}

function scrollbackStyle(
  styles: ReturnType<typeof createStyles>,
  kind: ScrollbackEntry['kind']
) {
  switch (kind) {
    case 'command':
      return styles.outputCommand;
    case 'stderr':
      return styles.outputStderr;
    case 'exit':
      return styles.outputExit;
    case 'error':
      return styles.outputError;
    case 'stdout':
    default:
      return undefined;
  }
}

const createStyles = (theme: AppTheme) => StyleSheet.create({
  container: { flex: 1, backgroundColor: theme.isDark ? '#000000' : theme.colors.bgMain },
  header: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: theme.spacing.sm,
    paddingHorizontal: theme.spacing.lg,
    paddingVertical: theme.spacing.md,
    backgroundColor: theme.colors.bgMain,
  },
  menuBtn: { padding: theme.spacing.xs },
  headerTitle: { ...theme.typography.headline, color: theme.colors.textPrimary },
  headerSpacer: { flex: 1 },
  clearBtn: { padding: theme.spacing.xs },
  clearBtnPressed: { opacity: 0.6 },
  body: { flex: 1, padding: theme.spacing.md },
  terminalWindow: {
    flex: 1,
    backgroundColor: theme.isDark ? '#1E1E1E' : theme.colors.bgElevated,
    borderRadius: theme.radius.md,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.isDark ? 'rgba(255,255,255,0.1)' : theme.colors.border,
    overflow: 'hidden',
    boxShadow: theme.isDark
      ? '0px 10px 20px rgba(0, 0, 0, 0.5)'
      : '0px 10px 20px rgba(15, 23, 42, 0.08)',
  },
  windowHeader: {
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'space-between',
    paddingHorizontal: theme.spacing.md,
    paddingVertical: theme.spacing.sm,
    backgroundColor: theme.isDark ? '#323233' : theme.colors.bgCanvasAccent,
    borderBottomWidth: StyleSheet.hairlineWidth,
    borderBottomColor: theme.isDark ? '#111' : theme.colors.border,
  },
  trafficLights: {
    flexDirection: 'row',
    gap: 6,
    width: 50,
  },
  trafficLightsPlaceholder: {
    width: 50,
  },
  trafficLight: {
    width: 12,
    height: 12,
    borderRadius: 6,
  },
  windowTitle: {
    ...theme.typography.caption,
    color: theme.colors.textMuted,
    fontWeight: '600',
  },
  output: { flex: 1 },
  outputContent: { padding: theme.spacing.md },
  outputText: {
    ...theme.typography.mono,
    color: theme.colors.textPrimary,
    fontSize: 13,
    lineHeight: 20,
  },
  outputCommand: {
    color: theme.colors.accent,
    fontWeight: '700',
  },
  outputStderr: {
    color: theme.colors.warning,
  },
  outputExit: {
    color: theme.colors.textMuted,
  },
  outputError: {
    color: theme.colors.error,
  },
  errorText: {
    ...theme.typography.caption,
    color: theme.colors.error,
    paddingHorizontal: theme.spacing.lg,
    paddingBottom: theme.spacing.xs,
  },
  disabledBanner: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: theme.spacing.xs,
    paddingHorizontal: theme.spacing.lg,
    paddingTop: theme.spacing.sm,
    paddingBottom: theme.spacing.xs,
  },
  disabledBannerText: {
    ...theme.typography.caption,
    color: theme.colors.warning,
    flexShrink: 1,
  },
  recentRow: {
    flexGrow: 0,
    marginTop: theme.spacing.sm,
  },
  recentRowContent: {
    gap: theme.spacing.xs,
    paddingRight: theme.spacing.md,
  },
  recentChip: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: 4,
    maxWidth: 180,
    paddingHorizontal: theme.spacing.sm,
    paddingVertical: 6,
    borderRadius: theme.radius.md,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.isDark ? 'rgba(255,255,255,0.1)' : theme.colors.border,
    backgroundColor: theme.isDark ? '#1E1E1E' : theme.colors.bgItem,
  },
  recentChipPressed: {
    backgroundColor: theme.isDark ? '#2A2A2A' : theme.colors.bgInput,
  },
  recentChipText: {
    ...theme.typography.mono,
    color: theme.colors.textSecondary,
    fontSize: 12,
  },
  inputRow: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: theme.spacing.sm,
    paddingTop: theme.spacing.md,
    paddingBottom: Platform.OS === 'ios' ? theme.spacing.xl : theme.spacing.md,
  },
  prompt: { ...theme.typography.mono, color: theme.colors.textSecondary, fontWeight: '700' },
  input: {
    flex: 1,
    ...theme.typography.mono,
    color: theme.colors.textPrimary,
    backgroundColor: theme.isDark ? '#1E1E1E' : theme.colors.bgInput,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.isDark ? 'rgba(255,255,255,0.1)' : theme.colors.border,
    borderRadius: theme.radius.md,
    paddingHorizontal: theme.spacing.md,
    paddingVertical: 10,
  },
  runBtn: {
    width: 30,
    height: 30,
    borderRadius: 15,
    backgroundColor: theme.colors.accent,
    alignItems: 'center',
    justifyContent: 'center',
  },
  runBtnPressed: { backgroundColor: theme.colors.accentPressed },
  runBtnDisabled: { backgroundColor: theme.colors.bgItem },
});
