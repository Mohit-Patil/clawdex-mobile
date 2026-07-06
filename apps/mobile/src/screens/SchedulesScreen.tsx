import { Ionicons } from '@expo/vector-icons';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ActivityIndicator,
  Alert,
  KeyboardAvoidingView,
  Modal,
  Platform,
  Pressable,
  RefreshControl,
  ScrollView,
  StyleSheet,
  Switch,
  Text,
  TextInput,
  View,
} from 'react-native';
import { SafeAreaView } from 'react-native-safe-area-context';

import type {
  CreateScheduleInput,
  Schedule,
  ScheduleCadence,
  ScheduleFiredEvent,
  UpdateScheduleInput,
} from '../api/client';
import type { HostBridgeApiClient } from '../api/client';
import type { ChatEngine } from '../api/types';
import type { HostBridgeWsClient } from '../api/ws';
import { getChatEngineLabel } from '../chatEngines';
import { useAppTheme, type AppTheme } from '../theme';

interface SchedulesScreenProps {
  api: HostBridgeApiClient;
  ws: HostBridgeWsClient;
  defaultCwd?: string | null;
  onOpenDrawer: () => void;
}

/**
 * How a schedule is targeted. A schedule fires either against an existing
 * thread (paste its id) or mints a fresh thread from an engine + workspace on
 * first fire. Mirrors the bridge requirement of "threadId OR engine".
 */
type ScheduleTargetKind = 'engine' | 'thread';
type CadenceKind = ScheduleCadence['type'];

const ENGINE_OPTIONS: ReadonlyArray<ChatEngine> = [
  'codex',
  'claude',
  'pi',
  'opencode',
  'cursor',
];

const CADENCE_OPTIONS: ReadonlyArray<{ key: CadenceKind; label: string }> = [
  { key: 'interval', label: 'Every…' },
  { key: 'dailyAt', label: 'Daily at…' },
];

const TARGET_OPTIONS: ReadonlyArray<{ key: ScheduleTargetKind; label: string }> = [
  { key: 'engine', label: 'New thread' },
  { key: 'thread', label: 'Existing thread' },
];

const DEFAULT_INTERVAL_MINUTES = 60;
const DEFAULT_DAILY_HOUR = 9;
const DEFAULT_DAILY_MINUTE = 0;
// schedule/fired toasts auto-dismiss so the list stays the focus.
const FIRED_NOTICE_TTL_MS = 6_000;

/**
 * Editable mirror of {@link Schedule}: numeric cadence fields live as strings
 * while the form is open so partially-typed values don't get coerced to 0.
 */
interface ScheduleFormState {
  name: string;
  prompt: string;
  enabled: boolean;
  target: ScheduleTargetKind;
  engine: ChatEngine;
  cwd: string;
  threadId: string;
  cadenceKind: CadenceKind;
  intervalMinutes: string;
  dailyHour: string;
  dailyMinute: string;
}

function createEmptyForm(defaultCwd?: string | null): ScheduleFormState {
  return {
    name: '',
    prompt: '',
    enabled: false,
    target: 'engine',
    engine: 'codex',
    cwd: defaultCwd?.trim() ?? '',
    threadId: '',
    cadenceKind: 'interval',
    intervalMinutes: String(DEFAULT_INTERVAL_MINUTES),
    dailyHour: String(DEFAULT_DAILY_HOUR),
    dailyMinute: String(DEFAULT_DAILY_MINUTE),
  };
}

function scheduleToForm(schedule: Schedule, defaultCwd?: string | null): ScheduleFormState {
  const base = createEmptyForm(defaultCwd);
  const cadence = schedule.cadence;
  return {
    ...base,
    name: schedule.name ?? '',
    prompt: schedule.prompt ?? '',
    enabled: schedule.enabled,
    target: schedule.threadId ? 'thread' : 'engine',
    engine: normalizeEngine(schedule.engine) ?? base.engine,
    cwd: schedule.cwd ?? base.cwd,
    threadId: schedule.threadId ?? '',
    cadenceKind: cadence.type,
    intervalMinutes:
      cadence.type === 'interval'
        ? String(Math.max(1, Math.round(cadence.intervalSecs / 60)))
        : base.intervalMinutes,
    dailyHour: cadence.type === 'dailyAt' ? String(cadence.hour) : base.dailyHour,
    dailyMinute: cadence.type === 'dailyAt' ? String(cadence.minute) : base.dailyMinute,
  };
}

function normalizeEngine(value: string | undefined | null): ChatEngine | null {
  if (
    value === 'codex' ||
    value === 'claude' ||
    value === 'pi' ||
    value === 'opencode' ||
    value === 'cursor'
  ) {
    return value;
  }
  return null;
}

/**
 * Resolve the form's cadence inputs into a {@link ScheduleCadence}, returning a
 * human-readable error when the numbers are out of range.
 */
function buildCadence(form: ScheduleFormState): { cadence: ScheduleCadence } | { error: string } {
  if (form.cadenceKind === 'interval') {
    const minutes = Number(form.intervalMinutes);
    if (!Number.isFinite(minutes) || minutes < 1) {
      return { error: 'Interval must be at least 1 minute.' };
    }
    return { cadence: { type: 'interval', intervalSecs: Math.round(minutes * 60) } };
  }

  const hour = Number(form.dailyHour);
  const minute = Number(form.dailyMinute);
  if (!Number.isInteger(hour) || hour < 0 || hour > 23) {
    return { error: 'Hour must be between 0 and 23.' };
  }
  if (!Number.isInteger(minute) || minute < 0 || minute > 59) {
    return { error: 'Minute must be between 0 and 59.' };
  }
  return { cadence: { type: 'dailyAt', hour, minute } };
}

function describeCadence(cadence: ScheduleCadence): string {
  if (cadence.type === 'interval') {
    const secs = cadence.intervalSecs;
    if (secs % 3600 === 0) {
      const hours = secs / 3600;
      return `Every ${hours}h`;
    }
    if (secs % 60 === 0) {
      return `Every ${secs / 60}m`;
    }
    return `Every ${secs}s`;
  }
  return `Daily at ${pad2(cadence.hour)}:${pad2(cadence.minute)} UTC`;
}

function pad2(value: number): string {
  return value < 10 ? `0${value}` : String(value);
}

function describeTarget(schedule: Schedule): string {
  if (schedule.threadId) {
    return `Thread ${schedule.threadId.slice(0, 8)}`;
  }
  if (schedule.engine) {
    return getChatEngineLabel(normalizeEngine(schedule.engine));
  }
  return 'No target';
}

function formatNextRun(nextRunAt: number): string {
  if (!Number.isFinite(nextRunAt) || nextRunAt <= 0) {
    return '—';
  }
  const target = nextRunAt * 1000;
  const diffMs = target - Date.now();
  if (diffMs <= 0) {
    return 'due now';
  }
  return `in ${formatDuration(diffMs)}`;
}

function formatLastRun(lastRunAt: string | null): string {
  if (!lastRunAt) {
    return 'never';
  }
  const parsed = new Date(lastRunAt).getTime();
  if (!Number.isFinite(parsed)) {
    return 'never';
  }
  const diffMs = Date.now() - parsed;
  if (diffMs < 0) {
    return 'just now';
  }
  return `${formatDuration(diffMs)} ago`;
}

function formatDuration(ms: number): string {
  const minutes = Math.floor(ms / 60_000);
  const hours = Math.floor(ms / 3_600_000);
  const days = Math.floor(ms / 86_400_000);
  if (minutes < 1) {
    return '<1m';
  }
  if (minutes < 60) {
    return `${minutes}m`;
  }
  if (hours < 24) {
    return `${hours}h`;
  }
  return `${days}d`;
}

export function SchedulesScreen({ api, ws, defaultCwd, onOpenDrawer }: SchedulesScreenProps) {
  const theme = useAppTheme();
  const styles = useMemo(() => createStyles(theme), [theme]);

  const [schedules, setSchedules] = useState<Schedule[]>([]);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);

  const [editorVisible, setEditorVisible] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [form, setForm] = useState<ScheduleFormState>(() => createEmptyForm(defaultCwd));
  const [formError, setFormError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const [firedNotice, setFiredNotice] = useState<ScheduleFiredEvent | null>(null);
  const firedTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (firedTimerRef.current) {
        clearTimeout(firedTimerRef.current);
        firedTimerRef.current = null;
      }
    };
  }, []);

  const loadSchedules = useCallback(
    async (showRefresh = false) => {
      if (showRefresh) {
        setRefreshing(true);
      }
      try {
        const next = await api.listSchedules();
        if (!mountedRef.current) {
          return;
        }
        setSchedules(sortSchedules(next));
        setError(null);
      } catch (err) {
        if (mountedRef.current) {
          setError((err as Error).message ?? 'Failed to load schedules');
        }
      } finally {
        if (mountedRef.current) {
          setLoading(false);
          setRefreshing(false);
        }
      }
    },
    [api]
  );

  useEffect(() => {
    void loadSchedules();
  }, [loadSchedules]);

  // Reload on (re)connect so a schedule created from another client appears.
  useEffect(() => {
    return ws.onStatus((connected) => {
      if (connected) {
        void loadSchedules();
      }
    });
  }, [loadSchedules, ws]);

  // Reflect schedule/fired: surface a transient banner and refresh the list so
  // lastRun/nextRun update without a manual pull.
  useEffect(() => {
    return api.onScheduleFired((event) => {
      if (!mountedRef.current) {
        return;
      }
      setFiredNotice(event);
      if (firedTimerRef.current) {
        clearTimeout(firedTimerRef.current);
      }
      firedTimerRef.current = setTimeout(() => {
        if (mountedRef.current) {
          setFiredNotice(null);
        }
      }, FIRED_NOTICE_TTL_MS);
      void loadSchedules();
    });
  }, [api, loadSchedules]);

  const openCreateEditor = useCallback(() => {
    setEditingId(null);
    setForm(createEmptyForm(defaultCwd));
    setFormError(null);
    setEditorVisible(true);
  }, [defaultCwd]);

  const openEditEditor = useCallback(
    (schedule: Schedule) => {
      setEditingId(schedule.id);
      setForm(scheduleToForm(schedule, defaultCwd));
      setFormError(null);
      setEditorVisible(true);
    },
    [defaultCwd]
  );

  const closeEditor = useCallback(() => {
    setEditorVisible(false);
    setFormError(null);
  }, []);

  const updateForm = useCallback(<K extends keyof ScheduleFormState>(
    key: K,
    value: ScheduleFormState[K]
  ) => {
    setForm((prev) => ({ ...prev, [key]: value }));
  }, []);

  const handleSave = useCallback(async () => {
    const prompt = form.prompt.trim();
    if (!prompt) {
      setFormError('Prompt is required.');
      return;
    }

    const cadenceResult = buildCadence(form);
    if ('error' in cadenceResult) {
      setFormError(cadenceResult.error);
      return;
    }

    const usingThread = form.target === 'thread';
    const threadId = form.threadId.trim();
    const cwd = form.cwd.trim();
    if (usingThread && !threadId) {
      setFormError('Enter the thread id to target, or switch to New thread.');
      return;
    }
    if (!usingThread && !form.engine) {
      setFormError('Pick an engine for the new thread.');
      return;
    }

    setSaving(true);
    setFormError(null);
    try {
      if (editingId) {
        const patch: UpdateScheduleInput = {
          name: form.name.trim(),
          enabled: form.enabled,
          prompt,
          cadence: cadenceResult.cadence,
          // Send both target fields so switching mode clears the other side.
          threadId: usingThread ? threadId : null,
          engine: usingThread ? null : form.engine,
          cwd: usingThread ? null : cwd || null,
        };
        const updated = await api.updateSchedule(editingId, patch);
        if (mountedRef.current) {
          setSchedules((prev) => sortSchedules(replaceSchedule(prev, updated)));
        }
      } else {
        const input: CreateScheduleInput = {
          name: form.name.trim(),
          enabled: form.enabled,
          prompt,
          cadence: cadenceResult.cadence,
          threadId: usingThread ? threadId : null,
          engine: usingThread ? null : form.engine,
          cwd: usingThread ? null : cwd || null,
        };
        const created = await api.createSchedule(input);
        if (mountedRef.current) {
          setSchedules((prev) => sortSchedules([created, ...prev]));
        }
      }
      if (mountedRef.current) {
        setEditorVisible(false);
      }
    } catch (err) {
      if (mountedRef.current) {
        setFormError((err as Error).message ?? 'Failed to save schedule');
      }
    } finally {
      if (mountedRef.current) {
        setSaving(false);
      }
    }
  }, [api, editingId, form]);

  const handleToggleEnabled = useCallback(
    async (schedule: Schedule, nextEnabled: boolean) => {
      // Optimistic toggle; revert on failure so the switch never lies.
      setSchedules((prev) =>
        prev.map((entry) =>
          entry.id === schedule.id ? { ...entry, enabled: nextEnabled } : entry
        )
      );
      setBusyId(schedule.id);
      try {
        const updated = await api.updateSchedule(schedule.id, { enabled: nextEnabled });
        if (mountedRef.current) {
          setSchedules((prev) => sortSchedules(replaceSchedule(prev, updated)));
        }
      } catch (err) {
        if (mountedRef.current) {
          setSchedules((prev) =>
            prev.map((entry) =>
              entry.id === schedule.id ? { ...entry, enabled: schedule.enabled } : entry
            )
          );
          setError((err as Error).message ?? 'Failed to update schedule');
        }
      } finally {
        if (mountedRef.current) {
          setBusyId(null);
        }
      }
    },
    [api]
  );

  const handleRunNow = useCallback(
    async (schedule: Schedule) => {
      setBusyId(schedule.id);
      try {
        await api.runScheduleNow(schedule.id);
        // The schedule/fired listener refreshes the list once the run lands.
      } catch (err) {
        if (mountedRef.current) {
          setError((err as Error).message ?? 'Failed to run schedule');
        }
      } finally {
        if (mountedRef.current) {
          setBusyId(null);
        }
      }
    },
    [api]
  );

  const confirmDelete = useCallback(
    (schedule: Schedule) => {
      Alert.alert(
        'Delete schedule?',
        schedule.name?.trim() ? schedule.name : 'This recurring run will be removed.',
        [
          { text: 'Cancel', style: 'cancel' },
          {
            text: 'Delete',
            style: 'destructive',
            onPress: () => {
              setBusyId(schedule.id);
              void api
                .deleteSchedule(schedule.id)
                .then((removed) => {
                  if (mountedRef.current && removed) {
                    setSchedules((prev) => prev.filter((entry) => entry.id !== schedule.id));
                  }
                })
                .catch((err: Error) => {
                  if (mountedRef.current) {
                    setError(err.message ?? 'Failed to delete schedule');
                  }
                })
                .finally(() => {
                  if (mountedRef.current) {
                    setBusyId(null);
                  }
                });
            },
          },
        ]
      );
    },
    [api]
  );

  const hasSchedules = schedules.length > 0;

  return (
    <SafeAreaView style={styles.container}>
      <View style={styles.header}>
        <Pressable onPress={onOpenDrawer} hitSlop={8} style={styles.menuBtn}>
          <Ionicons name="menu" size={22} color={theme.colors.textMuted} />
        </Pressable>
        <Ionicons name="time" size={16} color={theme.colors.textMuted} />
        <Text style={styles.headerTitle}>Schedules</Text>
        <View style={styles.headerSpacer} />
        <Pressable
          accessibilityLabel="Create schedule"
          onPress={openCreateEditor}
          hitSlop={8}
          style={({ pressed }) => [styles.addBtn, pressed && styles.addBtnPressed]}
        >
          <Ionicons name="add" size={18} color={theme.colors.accentText} />
        </Pressable>
      </View>

      {firedNotice ? (
        <View style={styles.firedBanner}>
          <Ionicons name="flash" size={14} color={theme.colors.success} />
          <Text style={styles.firedBannerText} numberOfLines={1}>
            Schedule fired on thread {firedNotice.threadId.slice(0, 8)}
          </Text>
        </View>
      ) : null}

      {error ? <Text style={styles.errorText}>{error}</Text> : null}

      {loading ? (
        <View style={styles.centerState}>
          <ActivityIndicator color={theme.colors.textMuted} />
          <Text style={styles.centerStateText}>Loading schedules…</Text>
        </View>
      ) : (
        <ScrollView
          style={styles.list}
          contentContainerStyle={styles.listContent}
          refreshControl={
            <RefreshControl
              refreshing={refreshing}
              onRefresh={() => {
                void loadSchedules(true);
              }}
              tintColor={theme.colors.textMuted}
            />
          }
        >
          {!hasSchedules ? (
            <View style={styles.emptyCard}>
              <View style={styles.emptyIconWrap}>
                <Ionicons name="time-outline" size={20} color={theme.colors.textPrimary} />
              </View>
              <Text style={styles.emptyTitle}>No schedules yet</Text>
              <Text style={styles.emptyHint}>
                Create a recurring agent run and it will fire on its cadence.
              </Text>
              <Pressable
                onPress={openCreateEditor}
                style={({ pressed }) => [
                  styles.emptyAction,
                  pressed && styles.emptyActionPressed,
                ]}
              >
                <Ionicons name="add" size={15} color={theme.colors.accentText} />
                <Text style={styles.emptyActionText}>New schedule</Text>
              </Pressable>
            </View>
          ) : (
            schedules.map((schedule) => {
              const isBusy = busyId === schedule.id;
              return (
                <View key={schedule.id} style={styles.scheduleCard}>
                  <View style={styles.scheduleTopRow}>
                    <Pressable
                      style={styles.scheduleTitleBlock}
                      onPress={() => openEditEditor(schedule)}
                    >
                      <Text style={styles.scheduleName} numberOfLines={1}>
                        {schedule.name?.trim() || 'Untitled schedule'}
                      </Text>
                      <Text style={styles.scheduleCadence}>{describeCadence(schedule.cadence)}</Text>
                    </Pressable>
                    <Switch
                      value={schedule.enabled}
                      disabled={isBusy}
                      onValueChange={(next) => {
                        void handleToggleEnabled(schedule, next);
                      }}
                      trackColor={{
                        false: theme.colors.bgInput,
                        true: theme.colors.accent,
                      }}
                      thumbColor={theme.colors.bgElevated}
                    />
                  </View>

                  <Text style={styles.schedulePrompt} numberOfLines={2}>
                    {schedule.prompt}
                  </Text>

                  <View style={styles.metaRow}>
                    <View style={styles.metaChip}>
                      <Ionicons
                        name={schedule.threadId ? 'chatbubble-outline' : 'sparkles-outline'}
                        size={11}
                        color={theme.colors.textMuted}
                      />
                      <Text style={styles.metaChipText} numberOfLines={1}>
                        {describeTarget(schedule)}
                      </Text>
                    </View>
                    <View style={styles.metaChip}>
                      <Ionicons name="play-forward-outline" size={11} color={theme.colors.textMuted} />
                      <Text style={styles.metaChipText}>Next {formatNextRun(schedule.nextRunAt)}</Text>
                    </View>
                    <View style={styles.metaChip}>
                      <Ionicons name="checkmark-done-outline" size={11} color={theme.colors.textMuted} />
                      <Text style={styles.metaChipText}>Last {formatLastRun(schedule.lastRunAt)}</Text>
                    </View>
                  </View>

                  <View style={styles.actionRow}>
                    <Pressable
                      onPress={() => {
                        void handleRunNow(schedule);
                      }}
                      disabled={isBusy}
                      style={({ pressed }) => [
                        styles.cardActionBtn,
                        pressed && !isBusy && styles.cardActionBtnPressed,
                        isBusy && styles.cardActionBtnDisabled,
                      ]}
                    >
                      <Ionicons name="play" size={13} color={theme.colors.textPrimary} />
                      <Text style={styles.cardActionText}>Run now</Text>
                    </Pressable>
                    <Pressable
                      onPress={() => openEditEditor(schedule)}
                      disabled={isBusy}
                      style={({ pressed }) => [
                        styles.cardActionBtn,
                        pressed && !isBusy && styles.cardActionBtnPressed,
                        isBusy && styles.cardActionBtnDisabled,
                      ]}
                    >
                      <Ionicons name="create-outline" size={13} color={theme.colors.textPrimary} />
                      <Text style={styles.cardActionText}>Edit</Text>
                    </Pressable>
                    <Pressable
                      onPress={() => confirmDelete(schedule)}
                      disabled={isBusy}
                      style={({ pressed }) => [
                        styles.cardActionBtn,
                        styles.cardActionBtnDanger,
                        pressed && !isBusy && styles.cardActionBtnDangerPressed,
                        isBusy && styles.cardActionBtnDisabled,
                      ]}
                    >
                      <Ionicons name="trash-outline" size={13} color={theme.colors.error} />
                      <Text style={[styles.cardActionText, styles.cardActionTextDanger]}>Delete</Text>
                    </Pressable>
                    {isBusy ? (
                      <ActivityIndicator
                        size="small"
                        color={theme.colors.textMuted}
                        style={styles.cardBusySpinner}
                      />
                    ) : null}
                  </View>
                </View>
              );
            })
          )}
        </ScrollView>
      )}

      <Modal
        visible={editorVisible}
        animationType="slide"
        transparent
        onRequestClose={closeEditor}
      >
        <KeyboardAvoidingView
          style={styles.modalRoot}
          behavior={Platform.OS === 'ios' ? 'padding' : undefined}
        >
          <View style={styles.modalCard}>
            <View style={styles.modalHeader}>
              <Text style={styles.modalTitle}>
                {editingId ? 'Edit schedule' : 'New schedule'}
              </Text>
              <Pressable onPress={closeEditor} hitSlop={8} style={styles.modalCloseBtn}>
                <Ionicons name="close" size={20} color={theme.colors.textMuted} />
              </Pressable>
            </View>

            <ScrollView
              style={styles.modalBody}
              contentContainerStyle={styles.modalBodyContent}
              keyboardShouldPersistTaps="handled"
            >
              <Text style={styles.fieldLabel}>Name</Text>
              <TextInput
                value={form.name}
                onChangeText={(value) => updateForm('name', value)}
                placeholder="Nightly summary"
                placeholderTextColor={theme.colors.textMuted}
                keyboardAppearance={theme.keyboardAppearance}
                style={styles.input}
              />

              <Text style={styles.fieldLabel}>Prompt</Text>
              <TextInput
                value={form.prompt}
                onChangeText={(value) => updateForm('prompt', value)}
                placeholder="What should the agent do each run?"
                placeholderTextColor={theme.colors.textMuted}
                keyboardAppearance={theme.keyboardAppearance}
                multiline
                style={[styles.input, styles.inputMultiline]}
              />

              <Text style={styles.fieldLabel}>Target</Text>
              <View style={styles.segmentRow}>
                {TARGET_OPTIONS.map((option) => {
                  const selected = form.target === option.key;
                  return (
                    <Pressable
                      key={option.key}
                      onPress={() => updateForm('target', option.key)}
                      style={[styles.segment, selected && styles.segmentSelected]}
                    >
                      <Text
                        style={[styles.segmentText, selected && styles.segmentTextSelected]}
                      >
                        {option.label}
                      </Text>
                    </Pressable>
                  );
                })}
              </View>

              {form.target === 'engine' ? (
                <>
                  <Text style={styles.fieldLabel}>Engine</Text>
                  <View style={styles.chipRow}>
                    {ENGINE_OPTIONS.map((engine) => {
                      const selected = form.engine === engine;
                      return (
                        <Pressable
                          key={engine}
                          onPress={() => updateForm('engine', engine)}
                          style={[styles.chip, selected && styles.chipSelected]}
                        >
                          <Text style={[styles.chipText, selected && styles.chipTextSelected]}>
                            {getChatEngineLabel(engine)}
                          </Text>
                        </Pressable>
                      );
                    })}
                  </View>

                  <Text style={styles.fieldLabel}>Workspace (cwd)</Text>
                  <TextInput
                    value={form.cwd}
                    onChangeText={(value) => updateForm('cwd', value)}
                    placeholder="/path/to/project (optional)"
                    placeholderTextColor={theme.colors.textMuted}
                    keyboardAppearance={theme.keyboardAppearance}
                    autoCapitalize="none"
                    autoCorrect={false}
                    style={[styles.input, styles.inputMono]}
                  />
                </>
              ) : (
                <>
                  <Text style={styles.fieldLabel}>Thread id</Text>
                  <TextInput
                    value={form.threadId}
                    onChangeText={(value) => updateForm('threadId', value)}
                    placeholder="Existing thread id"
                    placeholderTextColor={theme.colors.textMuted}
                    keyboardAppearance={theme.keyboardAppearance}
                    autoCapitalize="none"
                    autoCorrect={false}
                    style={[styles.input, styles.inputMono]}
                  />
                </>
              )}

              <Text style={styles.fieldLabel}>Cadence</Text>
              <View style={styles.segmentRow}>
                {CADENCE_OPTIONS.map((option) => {
                  const selected = form.cadenceKind === option.key;
                  return (
                    <Pressable
                      key={option.key}
                      onPress={() => updateForm('cadenceKind', option.key)}
                      style={[styles.segment, selected && styles.segmentSelected]}
                    >
                      <Text
                        style={[styles.segmentText, selected && styles.segmentTextSelected]}
                      >
                        {option.label}
                      </Text>
                    </Pressable>
                  );
                })}
              </View>

              {form.cadenceKind === 'interval' ? (
                <View style={styles.cadenceFieldRow}>
                  <TextInput
                    value={form.intervalMinutes}
                    onChangeText={(value) => updateForm('intervalMinutes', value)}
                    keyboardType="number-pad"
                    keyboardAppearance={theme.keyboardAppearance}
                    style={[styles.input, styles.inputNumber]}
                  />
                  <Text style={styles.cadenceUnit}>minutes</Text>
                </View>
              ) : (
                <View style={styles.cadenceFieldRow}>
                  <TextInput
                    value={form.dailyHour}
                    onChangeText={(value) => updateForm('dailyHour', value)}
                    keyboardType="number-pad"
                    keyboardAppearance={theme.keyboardAppearance}
                    style={[styles.input, styles.inputNumber]}
                  />
                  <Text style={styles.cadenceUnit}>:</Text>
                  <TextInput
                    value={form.dailyMinute}
                    onChangeText={(value) => updateForm('dailyMinute', value)}
                    keyboardType="number-pad"
                    keyboardAppearance={theme.keyboardAppearance}
                    style={[styles.input, styles.inputNumber]}
                  />
                  <Text style={styles.cadenceUnit}>UTC</Text>
                </View>
              )}

              <View style={styles.enabledRow}>
                <View style={styles.enabledCopy}>
                  <Text style={styles.fieldLabel}>Enabled</Text>
                  <Text style={styles.enabledHint}>A schedule never fires until enabled.</Text>
                </View>
                <Switch
                  value={form.enabled}
                  onValueChange={(value) => updateForm('enabled', value)}
                  trackColor={{ false: theme.colors.bgInput, true: theme.colors.accent }}
                  thumbColor={theme.colors.bgElevated}
                />
              </View>

              {formError ? <Text style={styles.formError}>{formError}</Text> : null}
            </ScrollView>

            <View style={styles.modalFooter}>
              <Pressable
                onPress={closeEditor}
                disabled={saving}
                style={({ pressed }) => [
                  styles.footerBtn,
                  styles.footerBtnSecondary,
                  pressed && styles.footerBtnSecondaryPressed,
                ]}
              >
                <Text style={styles.footerBtnSecondaryText}>Cancel</Text>
              </Pressable>
              <Pressable
                onPress={() => {
                  void handleSave();
                }}
                disabled={saving}
                style={({ pressed }) => [
                  styles.footerBtn,
                  styles.footerBtnPrimary,
                  pressed && !saving && styles.footerBtnPrimaryPressed,
                  saving && styles.footerBtnDisabled,
                ]}
              >
                {saving ? (
                  <ActivityIndicator size="small" color={theme.colors.accentText} />
                ) : (
                  <Text style={styles.footerBtnPrimaryText}>
                    {editingId ? 'Save' : 'Create'}
                  </Text>
                )}
              </Pressable>
            </View>
          </View>
        </KeyboardAvoidingView>
      </Modal>
    </SafeAreaView>
  );
}

function sortSchedules(schedules: Schedule[]): Schedule[] {
  return [...schedules].sort((a, b) => {
    if (a.enabled !== b.enabled) {
      return a.enabled ? -1 : 1;
    }
    return a.nextRunAt - b.nextRunAt;
  });
}

function replaceSchedule(schedules: Schedule[], updated: Schedule): Schedule[] {
  let found = false;
  const next = schedules.map((entry) => {
    if (entry.id === updated.id) {
      found = true;
      return updated;
    }
    return entry;
  });
  return found ? next : [updated, ...next];
}

const createStyles = (theme: AppTheme) =>
  StyleSheet.create({
    container: { flex: 1, backgroundColor: theme.colors.bgMain },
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
    addBtn: {
      width: 30,
      height: 30,
      borderRadius: 15,
      backgroundColor: theme.colors.accent,
      alignItems: 'center',
      justifyContent: 'center',
    },
    addBtnPressed: { backgroundColor: theme.colors.accentPressed },
    firedBanner: {
      flexDirection: 'row',
      alignItems: 'center',
      gap: theme.spacing.xs,
      marginHorizontal: theme.spacing.lg,
      marginBottom: theme.spacing.xs,
      paddingHorizontal: theme.spacing.md,
      paddingVertical: theme.spacing.sm,
      borderRadius: theme.radius.md,
      backgroundColor: theme.colors.bgItem,
      borderWidth: StyleSheet.hairlineWidth,
      borderColor: theme.colors.border,
    },
    firedBannerText: { ...theme.typography.caption, color: theme.colors.textSecondary, flexShrink: 1 },
    errorText: {
      ...theme.typography.caption,
      color: theme.colors.error,
      paddingHorizontal: theme.spacing.lg,
      paddingBottom: theme.spacing.xs,
    },
    centerState: { flex: 1, alignItems: 'center', justifyContent: 'center', gap: theme.spacing.sm },
    centerStateText: { ...theme.typography.caption, color: theme.colors.textMuted },
    list: { flex: 1 },
    listContent: { padding: theme.spacing.lg, gap: theme.spacing.md },
    emptyCard: {
      alignItems: 'center',
      gap: theme.spacing.sm,
      padding: theme.spacing.xl,
      borderRadius: theme.radius.md,
      backgroundColor: theme.colors.bgElevated,
      borderWidth: StyleSheet.hairlineWidth,
      borderColor: theme.colors.border,
    },
    emptyIconWrap: {
      width: 44,
      height: 44,
      borderRadius: 22,
      alignItems: 'center',
      justifyContent: 'center',
      backgroundColor: theme.colors.bgItem,
    },
    emptyTitle: { ...theme.typography.headline, color: theme.colors.textPrimary },
    emptyHint: { ...theme.typography.caption, color: theme.colors.textMuted, textAlign: 'center' },
    emptyAction: {
      flexDirection: 'row',
      alignItems: 'center',
      gap: theme.spacing.xs,
      marginTop: theme.spacing.sm,
      paddingHorizontal: theme.spacing.md,
      paddingVertical: theme.spacing.sm,
      borderRadius: theme.radius.md,
      backgroundColor: theme.colors.accent,
    },
    emptyActionPressed: { backgroundColor: theme.colors.accentPressed },
    emptyActionText: { ...theme.typography.caption, color: theme.colors.accentText, fontWeight: '700' },
    scheduleCard: {
      padding: theme.spacing.md,
      borderRadius: theme.radius.md,
      backgroundColor: theme.colors.bgElevated,
      borderWidth: StyleSheet.hairlineWidth,
      borderColor: theme.colors.border,
      gap: theme.spacing.sm,
    },
    scheduleTopRow: { flexDirection: 'row', alignItems: 'center', gap: theme.spacing.sm },
    scheduleTitleBlock: { flex: 1 },
    scheduleName: { ...theme.typography.body, color: theme.colors.textPrimary, fontWeight: '700' },
    scheduleCadence: { ...theme.typography.caption, color: theme.colors.textMuted, marginTop: 2 },
    schedulePrompt: { ...theme.typography.caption, color: theme.colors.textSecondary },
    metaRow: { flexDirection: 'row', flexWrap: 'wrap', gap: theme.spacing.xs },
    metaChip: {
      flexDirection: 'row',
      alignItems: 'center',
      gap: 4,
      paddingHorizontal: theme.spacing.sm,
      paddingVertical: 4,
      borderRadius: theme.radius.md,
      backgroundColor: theme.colors.bgItem,
    },
    metaChipText: { ...theme.typography.caption, color: theme.colors.textMuted, fontSize: 11 },
    actionRow: {
      flexDirection: 'row',
      alignItems: 'center',
      gap: theme.spacing.xs,
      marginTop: theme.spacing.xs,
    },
    cardActionBtn: {
      flexDirection: 'row',
      alignItems: 'center',
      gap: 4,
      paddingHorizontal: theme.spacing.md,
      paddingVertical: theme.spacing.sm,
      borderRadius: theme.radius.md,
      borderWidth: StyleSheet.hairlineWidth,
      borderColor: theme.colors.border,
      backgroundColor: theme.colors.bgItem,
    },
    cardActionBtnPressed: { backgroundColor: theme.colors.bgInput },
    cardActionBtnDisabled: { opacity: 0.5 },
    cardActionBtnDanger: { borderColor: theme.colors.border },
    cardActionBtnDangerPressed: { backgroundColor: theme.colors.bgInput },
    cardActionText: { ...theme.typography.caption, color: theme.colors.textPrimary, fontWeight: '600' },
    cardActionTextDanger: { color: theme.colors.error },
    cardBusySpinner: { marginLeft: theme.spacing.xs },
    modalRoot: { flex: 1, justifyContent: 'flex-end', backgroundColor: 'rgba(0,0,0,0.5)' },
    modalCard: {
      maxHeight: '90%',
      backgroundColor: theme.colors.bgMain,
      borderTopLeftRadius: theme.radius.lg,
      borderTopRightRadius: theme.radius.lg,
      borderTopWidth: StyleSheet.hairlineWidth,
      borderColor: theme.colors.border,
    },
    modalHeader: {
      flexDirection: 'row',
      alignItems: 'center',
      justifyContent: 'space-between',
      paddingHorizontal: theme.spacing.lg,
      paddingVertical: theme.spacing.md,
      borderBottomWidth: StyleSheet.hairlineWidth,
      borderBottomColor: theme.colors.border,
    },
    modalTitle: { ...theme.typography.headline, color: theme.colors.textPrimary },
    modalCloseBtn: { padding: theme.spacing.xs },
    modalBody: { paddingHorizontal: theme.spacing.lg },
    modalBodyContent: { paddingVertical: theme.spacing.md, gap: theme.spacing.xs },
    fieldLabel: {
      ...theme.typography.caption,
      color: theme.colors.textMuted,
      fontWeight: '700',
      marginTop: theme.spacing.sm,
      marginBottom: 4,
    },
    input: {
      ...theme.typography.body,
      color: theme.colors.textPrimary,
      backgroundColor: theme.colors.bgInput,
      borderWidth: StyleSheet.hairlineWidth,
      borderColor: theme.colors.border,
      borderRadius: theme.radius.md,
      paddingHorizontal: theme.spacing.md,
      paddingVertical: 10,
    },
    inputMultiline: { minHeight: 72, textAlignVertical: 'top' },
    inputMono: { ...theme.typography.mono, fontSize: 13 },
    inputNumber: { width: 72, textAlign: 'center' },
    segmentRow: {
      flexDirection: 'row',
      gap: theme.spacing.xs,
      backgroundColor: theme.colors.bgItem,
      borderRadius: theme.radius.md,
      padding: 3,
    },
    segment: {
      flex: 1,
      alignItems: 'center',
      paddingVertical: theme.spacing.sm,
      borderRadius: theme.radius.sm,
    },
    segmentSelected: { backgroundColor: theme.colors.accent },
    segmentText: { ...theme.typography.caption, color: theme.colors.textSecondary, fontWeight: '600' },
    segmentTextSelected: { color: theme.colors.accentText, fontWeight: '700' },
    chipRow: { flexDirection: 'row', flexWrap: 'wrap', gap: theme.spacing.xs },
    chip: {
      paddingHorizontal: theme.spacing.md,
      paddingVertical: theme.spacing.sm,
      borderRadius: theme.radius.md,
      borderWidth: StyleSheet.hairlineWidth,
      borderColor: theme.colors.border,
      backgroundColor: theme.colors.bgItem,
    },
    chipSelected: { backgroundColor: theme.colors.accent, borderColor: theme.colors.accent },
    chipText: { ...theme.typography.caption, color: theme.colors.textSecondary, fontWeight: '600' },
    chipTextSelected: { color: theme.colors.accentText, fontWeight: '700' },
    cadenceFieldRow: { flexDirection: 'row', alignItems: 'center', gap: theme.spacing.sm },
    cadenceUnit: { ...theme.typography.body, color: theme.colors.textSecondary },
    enabledRow: {
      flexDirection: 'row',
      alignItems: 'center',
      justifyContent: 'space-between',
      marginTop: theme.spacing.sm,
    },
    enabledCopy: { flex: 1, paddingRight: theme.spacing.md },
    enabledHint: { ...theme.typography.caption, color: theme.colors.textMuted },
    formError: { ...theme.typography.caption, color: theme.colors.error, marginTop: theme.spacing.sm },
    modalFooter: {
      flexDirection: 'row',
      gap: theme.spacing.sm,
      paddingHorizontal: theme.spacing.lg,
      paddingTop: theme.spacing.md,
      paddingBottom: Platform.OS === 'ios' ? theme.spacing.xl : theme.spacing.md,
      borderTopWidth: StyleSheet.hairlineWidth,
      borderTopColor: theme.colors.border,
    },
    footerBtn: {
      flex: 1,
      alignItems: 'center',
      justifyContent: 'center',
      paddingVertical: theme.spacing.md,
      borderRadius: theme.radius.md,
    },
    footerBtnSecondary: {
      backgroundColor: theme.colors.bgItem,
      borderWidth: StyleSheet.hairlineWidth,
      borderColor: theme.colors.border,
    },
    footerBtnSecondaryPressed: { backgroundColor: theme.colors.bgInput },
    footerBtnSecondaryText: { ...theme.typography.body, color: theme.colors.textPrimary, fontWeight: '600' },
    footerBtnPrimary: { backgroundColor: theme.colors.accent },
    footerBtnPrimaryPressed: { backgroundColor: theme.colors.accentPressed },
    footerBtnDisabled: { opacity: 0.6 },
    footerBtnPrimaryText: { ...theme.typography.body, color: theme.colors.accentText, fontWeight: '700' },
  });
