import { Ionicons } from '@expo/vector-icons';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ActivityIndicator,
  Alert,
  Linking,
  Pressable,
  ScrollView,
  StyleSheet,
  Switch,
  Text,
  TextInput,
  useWindowDimensions,
  View,
} from 'react-native';
import { SafeAreaView } from 'react-native-safe-area-context';

import type { HostBridgeApiClient } from '../api/client';
import type {
  Chat,
  GitBranchSummary,
  GitHistoryCommit,
  GitDiffResponse,
  GitStatusFile,
  GitStatusResponse,
} from '../api/types';
import { useAppTheme, type AppTheme } from '../theme';
import {
  parseUnifiedGitDiff,
  type UnifiedDiffFile,
} from './gitDiff';

interface GitScreenProps {
  api: HostBridgeApiClient;
  chat: Chat;
  onBack: () => void;
  onChatUpdated?: (chat: Chat) => void;
  /**
   * Optional React Navigation route param: when present, the matching file's
   * diff is selected, highlighted, and scrolled into view on focus.
   */
  focusPath?: string;
}

export function GitScreen({ api, chat, onBack, onChatUpdated, focusPath }: GitScreenProps) {
  const theme = useAppTheme();
  const [activeChat, setActiveChat] = useState(chat);
  const [status, setStatus] = useState<GitStatusResponse | null>(null);
  const [diff, setDiff] = useState<GitDiffResponse | null>(null);
  const [history, setHistory] = useState<GitHistoryCommit[]>([]);
  const [branches, setBranches] = useState<GitBranchSummary[]>([]);
  const [branchDraft, setBranchDraft] = useState('');
  const [branchPanelOpen, setBranchPanelOpen] = useState(false);
  const [commitMessage, setCommitMessage] = useState('chore: checkpoint');
  const [workspaceDraft, setWorkspaceDraft] = useState(chat.cwd ?? '');
  const [loading, setLoading] = useState(true);
  const [savingWorkspace, setSavingWorkspace] = useState(false);
  const [committing, setCommitting] = useState(false);
  const [pushing, setPushing] = useState(false);
  const [pulling, setPulling] = useState(false);
  const [fetching, setFetching] = useState(false);
  const [prPanelOpen, setPrPanelOpen] = useState(false);
  const [prTitle, setPrTitle] = useState('');
  const [prBody, setPrBody] = useState('');
  const [prDraft, setPrDraft] = useState(false);
  const [openingPr, setOpeningPr] = useState(false);
  const [prResult, setPrResult] = useState<{ url: string; number: number } | null>(null);
  const [restoringPath, setRestoringPath] = useState<string | null>(null);
  const [switchingBranch, setSwitchingBranch] = useState(false);
  const [stagingPath, setStagingPath] = useState<string | null>(null);
  const [unstagingPath, setUnstagingPath] = useState<string | null>(null);
  const [stagingAll, setStagingAll] = useState(false);
  const [unstagingAll, setUnstagingAll] = useState(false);
  const [bodyScrollEnabled, setBodyScrollEnabled] = useState(true);
  const [selectedDiffFileId, setSelectedDiffFileId] = useState<string | null>(null);
  const [pendingDiffFileId, setPendingDiffFileId] = useState<string | null>(null);
  const [switchingDiffFile, setSwitchingDiffFile] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [highlightedDiffFileId, setHighlightedDiffFileId] = useState<string | null>(null);
  const diffSelectionRequestRef = useRef(0);
  const diffSelectionTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const bodyScrollRef = useRef<ScrollView | null>(null);
  const diffSectionOffsetRef = useRef<number | null>(null);
  const handledFocusPathRef = useRef<string | null>(null);
  const highlightTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const { height: windowHeight } = useWindowDimensions();
  const styles = useMemo(() => createStyles(theme), [theme]);

  useEffect(() => {
    setActiveChat(chat);
    setWorkspaceDraft(chat.cwd ?? '');
    setBranches([]);
    setBranchDraft('');
    setBranchPanelOpen(false);
    setPrPanelOpen(false);
    setPrResult(null);
    setError(null);
  }, [chat]);

  const workspaceCwd = useMemo(
    () => activeChat.cwd?.trim() ?? '',
    [activeChat.cwd]
  );
  const requestedCwd = useMemo(() => {
    const draft = workspaceDraft.trim();
    if (draft.length > 0) {
      return draft;
    }
    return workspaceCwd.length > 0 ? workspaceCwd : undefined;
  }, [workspaceCwd, workspaceDraft]);
  const hasWorkspace = Boolean(requestedCwd);

  const refresh = useCallback(async () => {
    try {
      setLoading(true);
      const [nextStatus, nextDiff, nextHistory, nextBranches] = await Promise.all([
        api.gitStatus(requestedCwd),
        api.gitDiff(requestedCwd),
        api.gitHistory(requestedCwd, 12),
        api.gitBranches(requestedCwd).catch(() => null),
      ]);
      setStatus(nextStatus);
      setDiff(nextDiff);
      setHistory(nextHistory.commits);
      setBranches(nextBranches?.branches ?? []);
      setBranchDraft(nextBranches?.current ?? nextStatus.branch ?? '');
      setError(null);
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setLoading(false);
    }
  }, [api, requestedCwd]);

  useEffect(() => {
    setLoading(true);
    void refresh();
  }, [refresh]);

  // Live refresh: the bridge broadcasts the full fresh git status after
  // commit/stage/unstage/switch/push (from any client, including agent edits
  // and Terminal ops), so adopt the payload directly instead of waiting for a
  // mount/mutation-triggered refetch. Only adopt status for this screen's
  // workspace so a mutation in another workspace can't overwrite our state.
  useEffect(() => {
    const unsubscribe = api.onGitUpdated((nextStatus) => {
      const payloadCwd = nextStatus.cwd?.trim() ?? '';
      const screenCwd = requestedCwd?.trim() ?? '';
      if (screenCwd && payloadCwd && payloadCwd !== screenCwd) {
        return;
      }
      setStatus(nextStatus);
    });
    return unsubscribe;
  }, [api, requestedCwd]);

  const saveWorkspace = useCallback(async () => {
    const nextWorkspace = workspaceDraft.trim();
    if (!nextWorkspace || savingWorkspace) {
      return;
    }

    try {
      setSavingWorkspace(true);
      const updated = await api.setChatWorkspace(activeChat.id, nextWorkspace);
      setActiveChat(updated);
      setWorkspaceDraft(updated.cwd ?? nextWorkspace);
      setError(null);
      onChatUpdated?.(updated);
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setSavingWorkspace(false);
    }
  }, [activeChat.id, api, onChatUpdated, savingWorkspace, workspaceDraft]);

  const commit = useCallback(async () => {
    const trimmedMessage = commitMessage.trim();
    if (!trimmedMessage) {
      return;
    }

    try {
      setCommitting(true);
      const result = await api.gitCommit({
        message: trimmedMessage,
        cwd: requestedCwd,
      });
      if (!result.committed) {
        setError(result.stderr || 'Commit failed.');
      } else {
        setError(null);
      }
      await refresh();
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setCommitting(false);
    }
  }, [api, commitMessage, refresh, requestedCwd]);

  const push = useCallback(async () => {
    try {
      setPushing(true);
      const result = await api.gitPush(requestedCwd);
      if (!result.pushed) {
        setError(result.stderr || 'Push failed.');
      } else {
        setError(null);
      }
      await refresh();
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setPushing(false);
    }
  }, [api, refresh, requestedCwd]);

  const pull = useCallback(async () => {
    try {
      setPulling(true);
      const result = await api.gitPull(requestedCwd);
      if (!result.pulled) {
        setError(result.stderr || result.stdout || 'Pull failed.');
      } else {
        setError(null);
      }
      await refresh();
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setPulling(false);
    }
  }, [api, refresh, requestedCwd]);

  const fetchRemote = useCallback(async () => {
    try {
      setFetching(true);
      const result = await api.gitFetch(requestedCwd);
      if (!result.fetched) {
        setError(result.stderr || result.stdout || 'Fetch failed.');
      } else {
        setError(null);
      }
      await refresh();
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setFetching(false);
    }
  }, [api, refresh, requestedCwd]);

  const defaultPrTitle = useCallback(() => {
    const subject = history[0]?.subject?.trim();
    if (subject) {
      return subject;
    }
    const branch = status?.branch?.trim();
    return branch && branch !== 'unknown' ? branch : '';
  }, [history, status?.branch]);

  const openPrPanel = useCallback(() => {
    setPrPanelOpen((current) => {
      const nextOpen = !current;
      if (nextOpen) {
        setPrResult(null);
        setPrTitle((existing) => (existing.trim() ? existing : defaultPrTitle()));
      }
      return nextOpen;
    });
  }, [defaultPrTitle]);

  const openPr = useCallback(async () => {
    if (openingPr) {
      return;
    }

    try {
      setOpeningPr(true);
      const trimmedBody = prBody.trim();
      const result = await api.gitOpenPr({
        cwd: requestedCwd,
        title: prTitle.trim() || undefined,
        body: trimmedBody.length > 0 ? trimmedBody : undefined,
        draft: prDraft,
      });
      setPrResult({ url: result.url, number: result.number });
      setError(null);
      await refresh();
    } catch (err) {
      setPrResult(null);
      setError((err as Error).message);
    } finally {
      setOpeningPr(false);
    }
  }, [api, openingPr, prBody, prDraft, prTitle, refresh, requestedCwd]);

  const openPrUrl = useCallback(async (url: string) => {
    try {
      const supported = await Linking.canOpenURL(url);
      if (!supported) {
        Alert.alert('Cannot open link', 'This pull request URL is not supported on this device.');
        return;
      }
      await Linking.openURL(url);
    } catch {
      Alert.alert('Could not open link', 'Please open the pull request URL manually.');
    }
  }, []);

  const openBranchPanel = useCallback(() => {
    setBranchPanelOpen((current) => {
      const nextOpen = !current;
      if (nextOpen) {
        setBranchDraft(status?.branch ?? '');
        void api
          .gitBranches(requestedCwd)
          .then((result) => {
            setBranches(result.branches);
            setBranchDraft(result.current ?? status?.branch ?? '');
          })
          .catch((err) => {
            setError((err as Error).message);
          });
      }
      return nextOpen;
    });
  }, [api, requestedCwd, status?.branch]);

  const switchBranch = useCallback(
    async (nextBranch?: string) => {
      const branch = (nextBranch ?? branchDraft).trim();
      if (!branch || switchingBranch) {
        return;
      }

      try {
        setSwitchingBranch(true);
        const result = await api.gitSwitch({
          branch,
          cwd: requestedCwd,
        });
        if (!result.switched) {
          setError(result.stderr || result.stdout || `Failed to switch to ${branch}.`);
        } else {
          setBranchPanelOpen(false);
          setBranchDraft(branch);
          setError(null);
          await refresh();
        }
      } catch (err) {
        setError((err as Error).message);
      } finally {
        setSwitchingBranch(false);
      }
    },
    [api, branchDraft, refresh, requestedCwd, switchingBranch]
  );

  const stageFile = useCallback(
    async (path: string) => {
      if (!path.trim()) {
        return;
      }

      try {
        setStagingPath(path);
        const result = await api.gitStage({
          path,
          cwd: requestedCwd,
        });
        if (!result.staged) {
          setError(result.stderr || `Failed to stage ${path}.`);
        } else {
          setError(null);
        }
        await refresh();
      } catch (err) {
        setError((err as Error).message);
      } finally {
        setStagingPath((current) => (current === path ? null : current));
      }
    },
    [api, refresh, requestedCwd]
  );

  const unstageFile = useCallback(
    async (path: string) => {
      if (!path.trim()) {
        return;
      }

      try {
        setUnstagingPath(path);
        const result = await api.gitUnstage({
          path,
          cwd: requestedCwd,
        });
        if (!result.unstaged) {
          setError(result.stderr || `Failed to unstage ${path}.`);
        } else {
          setError(null);
        }
        await refresh();
      } catch (err) {
        setError((err as Error).message);
      } finally {
        setUnstagingPath((current) => (current === path ? null : current));
      }
    },
    [api, refresh, requestedCwd]
  );

  const restoreFile = useCallback(
    async (path: string) => {
      if (!path.trim()) {
        return;
      }

      try {
        setRestoringPath(path);
        const result = await api.gitRestore({
          path,
          cwd: requestedCwd,
        });
        if (!result.restored) {
          setError(result.stderr || result.stdout || `Failed to discard ${path}.`);
        } else {
          setError(null);
        }
        await refresh();
      } catch (err) {
        setError((err as Error).message);
      } finally {
        setRestoringPath((current) => (current === path ? null : current));
      }
    },
    [api, refresh, requestedCwd]
  );

  const confirmRestoreFile = useCallback(
    (path: string, untracked: boolean) => {
      if (!path.trim()) {
        return;
      }

      Alert.alert(
        untracked ? 'Delete untracked file?' : 'Discard changes?',
        untracked
          ? `${path} is untracked and will be permanently deleted. This cannot be undone.`
          : `All changes to ${path} will be reverted to HEAD. This cannot be undone.`,
        [
          { text: 'Cancel', style: 'cancel' },
          {
            text: untracked ? 'Delete' : 'Discard',
            style: 'destructive',
            onPress: () => void restoreFile(path),
          },
        ]
      );
    },
    [restoreFile]
  );

  const stageAll = useCallback(async () => {
    try {
      setStagingAll(true);
      const result = await api.gitStageAll(requestedCwd);
      if (!result.staged) {
        setError(result.stderr || 'Failed to stage all files.');
      } else {
        setError(null);
      }
      await refresh();
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setStagingAll(false);
    }
  }, [api, refresh, requestedCwd]);

  const unstageAll = useCallback(async () => {
    try {
      setUnstagingAll(true);
      const result = await api.gitUnstageAll(requestedCwd);
      if (!result.unstaged) {
        setError(result.stderr || 'Failed to unstage all files.');
      } else {
        setError(null);
      }
      await refresh();
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setUnstagingAll(false);
    }
  }, [api, refresh, requestedCwd]);

  const workspaceChanged = workspaceDraft.trim() !== workspaceCwd;
  const commitWorkspaceIfChanged = useCallback(() => {
    if (!workspaceChanged || !workspaceDraft.trim() || savingWorkspace) {
      return;
    }

    void saveWorkspace();
  }, [saveWorkspace, savingWorkspace, workspaceChanged, workspaceDraft]);

  const changedFiles = useMemo(() => {
    if (status?.files?.length) {
      return status.files.map(mapStatusFileToChangedEntry);
    }
    return parseChangedFiles(status?.raw ?? '');
  }, [status?.files, status?.raw]);
  const parsedDiff = useMemo(
    () => parseUnifiedGitDiff(diff?.diff ?? ''),
    [diff?.diff]
  );
  const diffStatsByPath = useMemo(() => {
    const map = new Map<string, { additions: number; deletions: number }>();
    for (const file of parsedDiff.files) {
      const stats = {
        additions: file.additions,
        deletions: file.deletions,
      };
      const keys = getDiffFileLookupKeys(file);
      for (const key of keys) {
        map.set(key, stats);
      }
    }
    return map;
  }, [parsedDiff.files]);
  const changedFilesWithStats = useMemo(
    () =>
      changedFiles.map((entry) => ({
        ...entry,
        stats: diffStatsByPath.get(entry.path) ?? null,
        diffFileId: findDiffFileIdForEntry(entry, parsedDiff.files),
      })),
    [changedFiles, diffStatsByPath, parsedDiff.files]
  );
  const hasChanges = changedFiles.length > 0;
  const hasStagedFiles = useMemo(
    () => changedFiles.some((entry) => entry.staged),
    [changedFiles]
  );
  const hasUnstagedFiles = useMemo(
    () => changedFiles.some((entry) => entry.unstaged),
    [changedFiles]
  );
  const aheadCount = useMemo(
    () => parseAheadCount(status?.raw ?? ''),
    [status?.raw]
  );
  const behindCount = useMemo(
    () => parseBehindCount(status?.raw ?? ''),
    [status?.raw]
  );
  const hasUpstream = useMemo(
    () => parseHasUpstream(status?.raw ?? ''),
    [status?.raw]
  );
  const upstreamBranch = useMemo(
    () => parseUpstreamBranch(status?.raw ?? ''),
    [status?.raw]
  );
  const stagedCount = useMemo(
    () => changedFiles.filter((entry) => entry.staged).length,
    [changedFiles]
  );
  const unstagedCount = useMemo(
    () => changedFiles.filter((entry) => entry.unstaged).length,
    [changedFiles]
  );
  const untrackedCount = useMemo(
    () => changedFiles.filter((entry) => entry.untracked).length,
    [changedFiles]
  );
  const latestCommit = history[0] ?? null;
  const canPush = aheadCount > 0;
  const canPublishBranch = !hasUpstream && isPublishableBranch(status?.branch);
  const showPushAction = canPush || canPublishBranch;
  // A PR only makes sense on a non-default feature branch. We can't cheaply
  // know the repo's default branch here, so gate on the branch being
  // publishable and there being commits to PR: either commits ahead of the
  // upstream, or a branch that has never been pushed (no upstream) which the
  // bridge will reject with "branch not pushed" if it's truly empty.
  const onPublishableBranch = isPublishableBranch(status?.branch);
  const hasCommitsToPr = aheadCount > 0 || !hasUpstream;
  const showPrAction = onPublishableBranch;
  const prTitleEmpty = prTitle.trim().length === 0;
  const prSubmitDisabled =
    openingPr || pushing || committing || loading || prTitleEmpty || !hasCommitsToPr;
  const commitButtonDisabled = committing || !commitMessage.trim() || !hasStagedFiles;
  const pushButtonDisabled = pushing || committing || loading;
  const syncActionsDisabled = pulling || fetching || pushing || committing || loading;
  const upstreamDisplay = upstreamBranch ?? (canPublishBranch ? 'Not published' : null);
  const syncDisplay = formatSyncDisplay(aheadCount, behindCount);
  const reviewTitle = status?.clean
    ? 'Working tree clean'
    : hasStagedFiles
      ? 'Ready to commit'
      : hasChanges
        ? 'Review and stage'
        : 'No changes';
  const reviewDetail = status?.clean
    ? 'There are no local changes in this workspace.'
    : hasStagedFiles
      ? `${String(stagedCount)} staged, ${String(unstagedCount)} unstaged.`
      : `${String(changedFiles.length)} changed file${
          changedFiles.length === 1 ? '' : 's'
        }. Stage the ones you want to commit.`;
  const reviewHighlights = changedFilesWithStats.slice(0, 3);
  const pushButtonLabel = pushing
    ? canPublishBranch
      ? 'Publishing...'
      : 'Pushing...'
    : canPublishBranch
      ? 'Publish branch'
      : `Push (${aheadCount})`;
  const branchSwitchDisabled =
    switchingBranch ||
    loading ||
    !branchDraft.trim() ||
    branchDraft.trim() === (status?.branch ?? '');
  const branchRows = branches;
  const selectedDiffFile = useMemo(() => {
    if (parsedDiff.files.length === 0) {
      return null;
    }

    return (
      parsedDiff.files.find((file) => file.id === selectedDiffFileId) ??
      parsedDiff.files[0]
    );
  }, [parsedDiff.files, selectedDiffFileId]);
  const diffFileForView = useMemo(() => {
    if (parsedDiff.files.length === 0) {
      return null;
    }

    const targetId = pendingDiffFileId ?? selectedDiffFile?.id ?? parsedDiff.files[0].id;
    return parsedDiff.files.find((file) => file.id === targetId) ?? parsedDiff.files[0];
  }, [parsedDiff.files, pendingDiffFileId, selectedDiffFile]);
  const activeDiffTabId = pendingDiffFileId ?? diffFileForView?.id ?? null;
  const showDiffFileSwitching = switchingDiffFile && Boolean(pendingDiffFileId);
  const filesListMaxHeight = useMemo(() => {
    const proposed = Math.floor(windowHeight * 0.4);
    return Math.max(200, Math.min(360, proposed));
  }, [windowHeight]);
  const diffViewerMaxHeight = useMemo(() => {
    const proposed = Math.floor(windowHeight * 0.5);
    return Math.max(220, Math.min(480, proposed));
  }, [windowHeight]);

  const disableBodyScroll = useCallback(() => {
    setBodyScrollEnabled((previous) => (previous ? false : previous));
  }, []);

  const enableBodyScroll = useCallback(() => {
    setBodyScrollEnabled((previous) => (previous ? previous : true));
  }, []);

  useEffect(() => {
    if ((loading || !hasChanges) && !bodyScrollEnabled) {
      setBodyScrollEnabled(true);
    }
  }, [bodyScrollEnabled, hasChanges, loading]);

  useEffect(() => {
    if (stagingPath && !changedFiles.some((entry) => entry.stagePath === stagingPath)) {
      setStagingPath(null);
    }
    if (unstagingPath && !changedFiles.some((entry) => entry.stagePath === unstagingPath)) {
      setUnstagingPath(null);
    }
  }, [changedFiles, stagingPath, unstagingPath]);

  useEffect(() => {
    if (parsedDiff.files.length === 0) {
      if (selectedDiffFileId) {
        setSelectedDiffFileId(null);
      }
      if (pendingDiffFileId) {
        setPendingDiffFileId(null);
      }
      if (switchingDiffFile) {
        setSwitchingDiffFile(false);
      }
      return;
    }

    if (!selectedDiffFileId) {
      setSelectedDiffFileId(parsedDiff.files[0].id);
      return;
    }

    const stillExists = parsedDiff.files.some((file) => file.id === selectedDiffFileId);
    if (!stillExists) {
      setSelectedDiffFileId(parsedDiff.files[0].id);
    }

    if (pendingDiffFileId) {
      const pendingStillExists = parsedDiff.files.some((file) => file.id === pendingDiffFileId);
      if (!pendingStillExists) {
        setPendingDiffFileId(null);
        setSwitchingDiffFile(false);
      }
    }
  }, [parsedDiff.files, pendingDiffFileId, selectedDiffFileId, switchingDiffFile]);

  const selectDiffFile = useCallback(
    (fileId: string) => {
      if (!fileId || fileId === activeDiffTabId) {
        return;
      }

      diffSelectionRequestRef.current += 1;
      const requestId = diffSelectionRequestRef.current;
      setPendingDiffFileId(fileId);
      setSwitchingDiffFile(true);
      if (diffSelectionTimerRef.current) {
        clearTimeout(diffSelectionTimerRef.current);
      }
      diffSelectionTimerRef.current = setTimeout(() => {
        if (diffSelectionRequestRef.current !== requestId) {
          return;
        }

        setSelectedDiffFileId(fileId);
        setSwitchingDiffFile(false);
        setPendingDiffFileId(null);
        diffSelectionTimerRef.current = null;
      }, 120);
    },
    [activeDiffTabId]
  );

  useEffect(() => {
    return () => {
      if (diffSelectionTimerRef.current) {
        clearTimeout(diffSelectionTimerRef.current);
      }
      if (highlightTimerRef.current) {
        clearTimeout(highlightTimerRef.current);
      }
    };
  }, []);

  // A new focusPath should always re-run the focus handler below.
  useEffect(() => {
    handledFocusPathRef.current = null;
  }, [focusPath]);

  // Focus-path: when navigated here with a focusPath param, select that file's
  // diff, highlight its tab, and scroll the diff into view once the diff list
  // has parsed. Guarded by handledFocusPathRef so it runs once per focusPath
  // (later status broadcasts re-parse the diff but must not re-scroll).
  useEffect(() => {
    const target = focusPath?.trim();
    if (!target || loading || parsedDiff.files.length === 0) {
      return;
    }
    if (handledFocusPathRef.current === target) {
      return;
    }

    const fileId = findDiffFileIdForPath(target, parsedDiff.files);
    if (!fileId) {
      return;
    }

    handledFocusPathRef.current = target;
    selectDiffFile(fileId);
    setHighlightedDiffFileId(fileId);
    if (highlightTimerRef.current) {
      clearTimeout(highlightTimerRef.current);
    }
    highlightTimerRef.current = setTimeout(() => {
      setHighlightedDiffFileId((current) => (current === fileId ? null : current));
      highlightTimerRef.current = null;
    }, 2400);

    const offset = diffSectionOffsetRef.current;
    if (offset != null) {
      bodyScrollRef.current?.scrollTo({ y: Math.max(0, offset - 16), animated: true });
    }
  }, [focusPath, loading, parsedDiff.files, selectDiffFile]);

  return (
    <SafeAreaView style={styles.container}>
      <View style={styles.header}>
        <Pressable onPress={onBack} hitSlop={8} style={styles.backBtn}>
          <Ionicons name="chevron-back" size={22} color={theme.colors.textPrimary} />
        </Pressable>
        <View style={styles.headerTitles}>
          <Text style={styles.headerTitle}>Git</Text>
          <Text style={styles.headerSubtitle} numberOfLines={1}>
            {activeChat.title || 'Untitled chat'}
          </Text>
        </View>
        <Pressable
          onPress={() => void refresh()}
          hitSlop={8}
          style={({ pressed }) => [
            styles.refreshBtn,
            pressed && styles.refreshBtnPressed,
            loading && styles.refreshBtnDisabled,
          ]}
          disabled={loading}
        >
          <Ionicons name="refresh" size={16} color={theme.colors.textMuted} />
        </Pressable>
      </View>

      <ScrollView
        ref={bodyScrollRef}
        style={styles.body}
        contentContainerStyle={styles.bodyContent}
        scrollEnabled={bodyScrollEnabled}
        nestedScrollEnabled
        keyboardShouldPersistTaps="handled"
      >
        <View style={[styles.card, styles.workspaceCard]}>
          <Text style={styles.sectionLabel}>Workspace</Text>
          <TextInput
            style={[styles.input, styles.workspaceInput]}
            value={workspaceDraft}
            onChangeText={(value) => setWorkspaceDraft(value.replace(/\r?\n/g, ''))}
            keyboardAppearance={theme.keyboardAppearance}
            onSubmitEditing={commitWorkspaceIfChanged}
            onBlur={commitWorkspaceIfChanged}
            placeholder="/path/to/project"
            placeholderTextColor={theme.colors.textMuted}
            autoCapitalize="none"
            autoCorrect={false}
            returnKeyType="done"
            multiline
            numberOfLines={2}
            blurOnSubmit
            scrollEnabled={false}
            textAlignVertical="top"
            editable={!savingWorkspace}
          />

          {!hasWorkspace ? (
            <Text style={styles.warningText}>Using bridge root workspace.</Text>
          ) : null}
          {savingWorkspace ? (
            <Text style={styles.metaText}>Saving workspace...</Text>
          ) : null}
        </View>

        {loading ? (
          <ActivityIndicator color={theme.colors.textPrimary} style={styles.loader} />
        ) : (
          <>
            <View style={styles.card}>
              <View style={styles.branchHeaderRow}>
                <View style={styles.branchBadge}>
                  <Ionicons
                    name="git-branch-outline"
                    size={14}
                    color={theme.colors.textPrimary}
                  />
                  <Text style={styles.branchBadgeText}>
                    {status?.branch ?? '—'}
                  </Text>
                </View>
                <View style={styles.branchActionsRow}>
                  <View
                    style={[
                      styles.repoStateBadge,
                      status?.clean ? styles.repoStateBadgeClean : styles.repoStateBadgeDirty,
                    ]}
                  >
                    <Text style={styles.repoStateBadgeText}>
                      {status?.clean ? 'Clean' : 'Changes'}
                    </Text>
                  </View>
                  <Pressable
                    onPress={openBranchPanel}
                    style={({ pressed }) => [
                      styles.branchSwitchToggle,
                      branchPanelOpen && styles.branchSwitchToggleActive,
                      pressed && styles.branchSwitchTogglePressed,
                    ]}
                  >
                    <Ionicons
                      name="swap-horizontal-outline"
                      size={14}
                      color={theme.colors.textPrimary}
                    />
                    <Text style={styles.branchSwitchToggleText}>
                      {branchPanelOpen ? 'Close' : 'Change branch'}
                    </Text>
                  </Pressable>
                </View>
              </View>
              {branchPanelOpen ? (
                <View style={styles.branchSwitchPanel}>
                  <View style={styles.branchPanelHeader}>
                    <Text style={styles.branchPanelTitle}>Branches</Text>
                    {branchDraft ? (
                      <Text style={styles.branchPanelSelected} numberOfLines={1}>
                        Selected: {branchDraft}
                      </Text>
                    ) : null}
                  </View>
                  {branchRows.length > 0 ? (
                    <ScrollView
                      style={styles.branchList}
                      showsVerticalScrollIndicator
                      nestedScrollEnabled
                      keyboardShouldPersistTaps="handled"
                      contentContainerStyle={styles.branchListContent}
                      onTouchStart={disableBodyScroll}
                      onTouchCancel={enableBodyScroll}
                      onTouchEnd={enableBodyScroll}
                      onScrollBeginDrag={disableBodyScroll}
                      onScrollEndDrag={enableBodyScroll}
                      onMomentumScrollEnd={enableBodyScroll}
                    >
                      {branchRows.map((branch) => {
                        const selected = branchDraft === branch.name;
                        const branchMeta = branch.current
                          ? 'Current branch'
                          : branch.remote
                            ? 'Remote'
                            : 'Local';
                        return (
                          <Pressable
                            key={`${branch.remote ? 'remote' : 'local'}:${branch.name}`}
                            onPress={() => setBranchDraft(branch.name)}
                            disabled={switchingBranch}
                            style={({ pressed }) => [
                              styles.branchRow,
                              selected && styles.branchRowSelected,
                              pressed && styles.branchRowPressed,
                              switchingBranch && styles.fileActionBtnDisabled,
                            ]}
                          >
                            <View style={styles.branchRowTextBlock}>
                              <Text style={styles.branchRowName} numberOfLines={1}>
                                {branch.name}
                              </Text>
                              <Text style={styles.branchRowMeta}>{branchMeta}</Text>
                            </View>
                            <Ionicons
                              name={selected ? 'radio-button-on' : 'radio-button-off'}
                              size={18}
                              color={selected ? theme.colors.textPrimary : theme.colors.textMuted}
                            />
                          </Pressable>
                        );
                      })}
                    </ScrollView>
                  ) : (
                    <Text style={styles.emptyFilesText}>No branches found.</Text>
                  )}
                  <Pressable
                    onPress={() => void switchBranch()}
                    disabled={branchSwitchDisabled}
                    style={({ pressed }) => [
                      styles.branchSwitchButton,
                      pressed && styles.actionBtnPressed,
                      branchSwitchDisabled && styles.actionBtnDisabled,
                    ]}
                  >
                    <Text
                      style={[
                        styles.branchSwitchButtonText,
                        branchSwitchDisabled && styles.actionBtnTextDisabled,
                      ]}
                    >
                      {switchingBranch ? 'Switching...' : 'Switch'}
                    </Text>
                  </Pressable>
                </View>
              ) : null}
              {hasChanges ? (
                <View style={styles.statsGrid}>
                  <View style={styles.statTile}>
                    <Text style={styles.statTileLabel}>Changed</Text>
                    <Text style={styles.statTileValue}>{changedFiles.length}</Text>
                  </View>
                  <View style={styles.statTile}>
                    <Text style={styles.statTileLabel}>Staged</Text>
                    <Text style={styles.statTileValue}>{stagedCount}</Text>
                  </View>
                  <View style={styles.statTile}>
                    <Text style={styles.statTileLabel}>Unstaged</Text>
                    <Text style={styles.statTileValue}>{unstagedCount}</Text>
                  </View>
                  <View style={styles.statTile}>
                    <Text style={styles.statTileLabel}>Untracked</Text>
                    <Text style={styles.statTileValue}>{untrackedCount}</Text>
                  </View>
                </View>
              ) : null}
              {(upstreamDisplay || syncDisplay || latestCommit) ? (
                <>
                  <View style={styles.separator} />
                  {upstreamDisplay ? (
                    <View style={styles.infoRow}>
                      <Text style={styles.infoLabel}>Upstream</Text>
                      <Text style={styles.infoValue}>{upstreamDisplay}</Text>
                    </View>
                  ) : null}
                  {syncDisplay ? (
                    <View style={styles.infoRow}>
                      <Text style={styles.infoLabel}>Sync</Text>
                      <Text style={styles.infoValue}>{syncDisplay}</Text>
                    </View>
                  ) : null}
                  {latestCommit ? (
                    <View style={styles.latestCommitBlock}>
                      <View style={styles.latestCommitHeader}>
                        <Text style={styles.latestCommitLabel}>Latest commit</Text>
                        <Text style={styles.latestCommitHash}>{latestCommit.shortHash}</Text>
                      </View>
                      <Text style={styles.latestCommitSubject}>{latestCommit.subject}</Text>
                      <Text style={styles.latestCommitMeta}>
                        {latestCommit.authorName}
                        {' · '}
                        {formatRelativeTime(latestCommit.authoredAt)}
                      </Text>
                    </View>
                  ) : null}
                </>
              ) : null}
            </View>

            {hasChanges ? (
              <>
                <View style={[styles.reviewCard, styles.reviewCardDirty]}>
                  <View style={styles.reviewHeader}>
                    <View style={styles.reviewIconWrap}>
                      <Ionicons
                        name={hasStagedFiles ? 'checkmark-done-circle-outline' : 'git-compare-outline'}
                        size={18}
                        color={theme.colors.textPrimary}
                      />
                    </View>
                    <View style={styles.reviewCopy}>
                      <Text style={styles.reviewTitle}>{reviewTitle}</Text>
                      <Text style={styles.reviewDetail}>{reviewDetail}</Text>
                    </View>
                  </View>
                  <View style={styles.reviewStatsRow}>
                    <View style={styles.reviewStat}>
                      <Text style={styles.reviewStatLabel}>Files</Text>
                      <Text style={styles.reviewStatValue}>{changedFiles.length}</Text>
                    </View>
                    <View style={styles.reviewStat}>
                      <Text style={styles.reviewStatLabel}>Added</Text>
                      <Text style={[styles.reviewStatValue, styles.fileAdded]}>
                        +{parsedDiff.totalAdditions}
                      </Text>
                    </View>
                    <View style={styles.reviewStat}>
                      <Text style={styles.reviewStatLabel}>Removed</Text>
                      <Text style={[styles.reviewStatValue, styles.fileRemoved]}>
                        -{parsedDiff.totalDeletions}
                      </Text>
                    </View>
                  </View>
                  {reviewHighlights.length > 0 ? (
                    <View style={styles.reviewFiles}>
                      {reviewHighlights.map((entry) => (
                        <View key={`${entry.code}:${entry.path}`} style={styles.reviewFileRow}>
                          <Text style={styles.reviewFileCode}>{formatStatusCode(entry.code)}</Text>
                          <Text style={styles.reviewFilePath} numberOfLines={1}>
                            {entry.path}
                          </Text>
                          {entry.stats ? (
                            <Text style={styles.reviewFileStats}>
                              +{entry.stats.additions} -{entry.stats.deletions}
                            </Text>
                          ) : null}
                        </View>
                      ))}
                    </View>
                  ) : null}
                  {hasUnstagedFiles || hasStagedFiles ? (
                    <View style={styles.reviewActionRow}>
                      {hasUnstagedFiles ? (
                        <Pressable
                          onPress={() => void stageAll()}
                          disabled={
                            loading ||
                            committing ||
                            pushing ||
                            stagingAll ||
                            unstagingAll ||
                            Boolean(stagingPath) ||
                            Boolean(unstagingPath)
                          }
                          style={({ pressed }) => [
                            styles.bulkActionBtn,
                            styles.bulkActionBtnStage,
                            pressed && styles.fileActionBtnPressed,
                            (loading ||
                              committing ||
                              pushing ||
                              stagingAll ||
                              unstagingAll ||
                              Boolean(stagingPath) ||
                              Boolean(unstagingPath)) &&
                              styles.fileActionBtnDisabled,
                          ]}
                        >
                          <Text style={styles.bulkActionText}>
                            {stagingAll ? 'Staging all...' : 'Stage all'}
                          </Text>
                        </Pressable>
                      ) : null}
                      {hasStagedFiles ? (
                        <Pressable
                          onPress={() => void unstageAll()}
                          disabled={
                            loading ||
                            committing ||
                            pushing ||
                            unstagingAll ||
                            stagingAll ||
                            Boolean(stagingPath) ||
                            Boolean(unstagingPath)
                          }
                          style={({ pressed }) => [
                            styles.bulkActionBtn,
                            styles.bulkActionBtnUnstage,
                            pressed && styles.fileActionBtnPressed,
                            (loading ||
                              committing ||
                              pushing ||
                              unstagingAll ||
                              stagingAll ||
                              Boolean(stagingPath) ||
                              Boolean(unstagingPath)) &&
                              styles.fileActionBtnDisabled,
                          ]}
                        >
                          <Text style={styles.bulkActionText}>
                            {unstagingAll ? 'Unstaging all...' : 'Unstage all'}
                          </Text>
                        </Pressable>
                      ) : null}
                    </View>
                  ) : null}
                </View>

                <Text style={styles.sectionLabel}>Commit message</Text>
                <TextInput
                  style={styles.input}
                  value={commitMessage}
                  onChangeText={setCommitMessage}
                  keyboardAppearance={theme.keyboardAppearance}
                  placeholder="Commit message..."
                  placeholderTextColor={theme.colors.textMuted}
                />

                <Pressable
                  onPress={() => void commit()}
                  disabled={commitButtonDisabled}
                  style={({ pressed }) => [
                    styles.actionBtn,
                    pressed && styles.actionBtnPressed,
                    commitButtonDisabled && styles.actionBtnDisabled,
                  ]}
                >
                  <Text
                    style={[
                      styles.actionBtnText,
                      commitButtonDisabled && styles.actionBtnTextDisabled,
                    ]}
                  >
                    {committing
                      ? 'Committing...'
                      : hasStagedFiles
                        ? 'Commit'
                        : 'Stage files first'}
                  </Text>
                </Pressable>
              </>
            ) : null}

            {showPushAction ? (
              <Pressable
                onPress={() => void push()}
                disabled={pushButtonDisabled}
                style={({ pressed }) => [
                  styles.actionBtn,
                  styles.pushBtn,
                  pressed && styles.actionBtnPressed,
                  pushButtonDisabled && styles.actionBtnDisabled,
                ]}
              >
                <Text
                  style={[
                    styles.actionBtnText,
                    pushButtonDisabled && styles.actionBtnTextDisabled,
                  ]}
                >
                  {pushButtonLabel}
                </Text>
              </Pressable>
            ) : null}

            {showPrAction ? (
              <View style={styles.prCard}>
                <Pressable
                  onPress={openPrPanel}
                  style={({ pressed }) => [
                    styles.prToggle,
                    prPanelOpen && styles.prToggleActive,
                    pressed && styles.branchSwitchTogglePressed,
                  ]}
                >
                  <View style={styles.prToggleLabel}>
                    <Ionicons
                      name="git-pull-request-outline"
                      size={16}
                      color={theme.colors.textPrimary}
                    />
                    <Text style={styles.prToggleText}>Open pull request</Text>
                  </View>
                  <Ionicons
                    name={prPanelOpen ? 'chevron-up' : 'chevron-down'}
                    size={16}
                    color={theme.colors.textMuted}
                  />
                </Pressable>

                {prPanelOpen ? (
                  <View style={styles.prPanel}>
                    {!hasCommitsToPr ? (
                      <Text style={styles.warningText}>
                        Nothing to open a pull request for — this branch has no commits ahead.
                      </Text>
                    ) : null}

                    <Text style={styles.prFieldLabel}>Title</Text>
                    <TextInput
                      style={styles.input}
                      value={prTitle}
                      onChangeText={setPrTitle}
                      keyboardAppearance={theme.keyboardAppearance}
                      placeholder={defaultPrTitle() || 'Pull request title'}
                      placeholderTextColor={theme.colors.textMuted}
                      editable={!openingPr}
                    />

                    <Text style={styles.prFieldLabel}>Description (optional)</Text>
                    <TextInput
                      style={[styles.input, styles.prBodyInput]}
                      value={prBody}
                      onChangeText={setPrBody}
                      keyboardAppearance={theme.keyboardAppearance}
                      placeholder="Add a description..."
                      placeholderTextColor={theme.colors.textMuted}
                      multiline
                      textAlignVertical="top"
                      editable={!openingPr}
                    />

                    <View style={styles.prDraftRow}>
                      <View style={styles.prDraftCopy}>
                        <Text style={styles.prDraftLabel}>Draft</Text>
                        <Text style={styles.prDraftHint}>
                          Open as a draft that can&apos;t be merged yet.
                        </Text>
                      </View>
                      <Switch
                        value={prDraft}
                        onValueChange={setPrDraft}
                        disabled={openingPr}
                        trackColor={{
                          false: theme.colors.bgInput,
                          true: theme.colors.accent,
                        }}
                      />
                    </View>

                    <Pressable
                      onPress={() => void openPr()}
                      disabled={prSubmitDisabled}
                      style={({ pressed }) => [
                        styles.branchSwitchButton,
                        pressed && styles.actionBtnPressed,
                        prSubmitDisabled && styles.actionBtnDisabled,
                      ]}
                    >
                      <Text
                        style={[
                          styles.branchSwitchButtonText,
                          prSubmitDisabled && styles.actionBtnTextDisabled,
                        ]}
                      >
                        {openingPr
                          ? 'Opening...'
                          : prDraft
                            ? 'Open draft PR'
                            : 'Open pull request'}
                      </Text>
                    </Pressable>

                    {prResult ? (
                      <Pressable
                        onPress={() => void openPrUrl(prResult.url)}
                        style={({ pressed }) => [
                          styles.prResult,
                          pressed && styles.branchRowPressed,
                        ]}
                      >
                        <View style={styles.prResultCopy}>
                          <Text style={styles.prResultTitle}>
                            Pull request #{prResult.number} opened
                          </Text>
                          <Text style={styles.prResultUrl} numberOfLines={1}>
                            {prResult.url}
                          </Text>
                        </View>
                        <Ionicons
                          name="open-outline"
                          size={18}
                          color={theme.colors.textPrimary}
                        />
                      </Pressable>
                    ) : null}
                  </View>
                ) : null}
              </View>
            ) : null}

            <View style={styles.syncActionRow}>
              <Pressable
                onPress={() => void pull()}
                disabled={syncActionsDisabled}
                style={({ pressed }) => [
                  styles.syncActionBtn,
                  pressed && styles.actionBtnPressed,
                  syncActionsDisabled && styles.actionBtnDisabled,
                ]}
              >
                <Text
                  style={[
                    styles.syncActionText,
                    syncActionsDisabled && styles.actionBtnTextDisabled,
                  ]}
                >
                  {pulling ? 'Pulling...' : 'Pull'}
                </Text>
              </Pressable>
              <Pressable
                onPress={() => void fetchRemote()}
                disabled={syncActionsDisabled}
                style={({ pressed }) => [
                  styles.syncActionBtn,
                  pressed && styles.actionBtnPressed,
                  syncActionsDisabled && styles.actionBtnDisabled,
                ]}
              >
                <Text
                  style={[
                    styles.syncActionText,
                    syncActionsDisabled && styles.actionBtnTextDisabled,
                  ]}
                >
                  {fetching ? 'Fetching...' : 'Fetch'}
                </Text>
              </Pressable>
            </View>

            <Text style={styles.sectionLabel}>Recent commits</Text>
            <View style={styles.card}>
              {history.length === 0 ? (
                <Text style={styles.emptyFilesText}>No commit history available.</Text>
              ) : (
                <View style={styles.historyList}>
                  {history.map((commit, index) => (
                    <View
                      key={commit.hash}
                      style={[
                        styles.historyEntry,
                        index < history.length - 1 && styles.historyEntryBorder,
                      ]}
                    >
                      <View style={styles.historyEntryHeader}>
                        <Text style={styles.historyEntrySubject}>{commit.subject}</Text>
                        <View style={styles.historyHashBadge}>
                          <Text style={styles.historyHashBadgeText}>{commit.shortHash}</Text>
                        </View>
                      </View>
                      <Text style={styles.historyEntryMeta}>
                        {commit.authorName}
                        {' · '}
                        {formatRelativeTime(commit.authoredAt)}
                      </Text>
                      {commit.refNames.length > 0 ? (
                        <View style={styles.historyRefRow}>
                          {commit.refNames.map((refName) => (
                            <View
                              key={`${commit.hash}:${refName}`}
                              style={[
                                styles.historyRefChip,
                                commit.isHead &&
                                  (refName === 'HEAD' || refName.startsWith('HEAD ->')) &&
                                  styles.historyRefChipHead,
                              ]}
                            >
                              <Text style={styles.historyRefChipText}>{refName}</Text>
                            </View>
                          ))}
                        </View>
                      ) : null}
                    </View>
                  ))}
                </View>
              )}
            </View>

            {hasChanges ? (
              <>
                <View style={styles.filesHeaderRow}>
                  <Text style={[styles.sectionLabel, styles.sectionLabelResetMargin]}>
                    Changed files ({changedFiles.length})
                  </Text>
                </View>
                <View style={styles.filesCard}>
                  <ScrollView
                    style={[styles.filesScroll, { maxHeight: filesListMaxHeight }]}
                    contentContainerStyle={styles.filesScrollContent}
                    showsVerticalScrollIndicator
                    nestedScrollEnabled
                    keyboardShouldPersistTaps="handled"
                    onTouchStart={disableBodyScroll}
                    onTouchCancel={enableBodyScroll}
                    onTouchEnd={enableBodyScroll}
                    onScrollBeginDrag={disableBodyScroll}
                    onScrollEndDrag={enableBodyScroll}
                    onMomentumScrollEnd={enableBodyScroll}
                  >
                    {changedFilesWithStats.map((entry) => (
                      <View key={`${entry.code}:${entry.path}`} style={styles.fileRow}>
                        <Text style={styles.fileCode}>{formatStatusCode(entry.code)}</Text>
                        {entry.diffFileId ? (
                          <Pressable
                            style={styles.filePathPressable}
                            onPress={() => {
                              if (entry.diffFileId) {
                                selectDiffFile(entry.diffFileId);
                              }
                            }}
                            disabled={switchingDiffFile}
                          >
                            <Text
                              style={[
                                styles.filePath,
                                styles.filePathInteractive,
                                switchingDiffFile && styles.filePathDisabled,
                              ]}
                            >
                              {entry.path}
                            </Text>
                          </Pressable>
                        ) : (
                          <Text style={styles.filePath}>
                            {entry.path}
                          </Text>
                        )}
                        {entry.stats ? (
                          <View style={styles.fileStats}>
                            <Text style={styles.fileAdded}>+{entry.stats.additions}</Text>
                            <Text style={styles.fileRemoved}>-{entry.stats.deletions}</Text>
                          </View>
                        ) : null}
                        <View style={styles.fileActions}>
                          {entry.unstaged ? (
                            <Pressable
                              onPress={() => void stageFile(entry.stagePath)}
                              disabled={
                                loading ||
                                committing ||
                                pushing ||
                                stagingAll ||
                                unstagingAll ||
                                stagingPath === entry.stagePath ||
                                unstagingPath === entry.stagePath
                              }
                              style={({ pressed }) => [
                                styles.fileActionBtn,
                                styles.fileActionBtnStage,
                                pressed && styles.fileActionBtnPressed,
                                (loading ||
                                  committing ||
                                  pushing ||
                                  stagingAll ||
                                  unstagingAll ||
                                  stagingPath === entry.stagePath ||
                                  unstagingPath === entry.stagePath) &&
                                  styles.fileActionBtnDisabled,
                              ]}
                            >
                              <Text style={styles.fileActionText}>
                                {stagingPath === entry.stagePath ? 'Staging...' : 'Stage'}
                              </Text>
                            </Pressable>
                          ) : null}
                          {entry.staged ? (
                            <Pressable
                              onPress={() => void unstageFile(entry.stagePath)}
                              disabled={
                                loading ||
                                committing ||
                                pushing ||
                                stagingAll ||
                                unstagingAll ||
                                unstagingPath === entry.stagePath ||
                                stagingPath === entry.stagePath
                              }
                              style={({ pressed }) => [
                                styles.fileActionBtn,
                                styles.fileActionBtnUnstage,
                                pressed && styles.fileActionBtnPressed,
                                (loading ||
                                  committing ||
                                  pushing ||
                                  stagingAll ||
                                  unstagingAll ||
                                  unstagingPath === entry.stagePath ||
                                  stagingPath === entry.stagePath) &&
                                  styles.fileActionBtnDisabled,
                              ]}
                            >
                              <Text style={styles.fileActionText}>
                                {unstagingPath === entry.stagePath
                                  ? 'Unstaging...'
                                  : 'Unstage'}
                              </Text>
                            </Pressable>
                          ) : null}
                          <Pressable
                            onPress={() =>
                              confirmRestoreFile(entry.stagePath, entry.untracked)
                            }
                            disabled={
                              loading ||
                              committing ||
                              pushing ||
                              stagingAll ||
                              unstagingAll ||
                              restoringPath === entry.stagePath ||
                              stagingPath === entry.stagePath ||
                              unstagingPath === entry.stagePath
                            }
                            style={({ pressed }) => [
                              styles.fileActionBtn,
                              styles.fileActionBtnDiscard,
                              pressed && styles.fileActionBtnPressed,
                              (loading ||
                                committing ||
                                pushing ||
                                stagingAll ||
                                unstagingAll ||
                                restoringPath === entry.stagePath ||
                                stagingPath === entry.stagePath ||
                                unstagingPath === entry.stagePath) &&
                                styles.fileActionBtnDisabled,
                            ]}
                          >
                            <Text style={[styles.fileActionText, styles.fileActionTextDiscard]}>
                              {restoringPath === entry.stagePath
                                ? entry.untracked
                                  ? 'Deleting...'
                                  : 'Discarding...'
                                : entry.untracked
                                  ? 'Delete'
                                  : 'Discard'}
                            </Text>
                          </Pressable>
                        </View>
                      </View>
                    ))}
                  </ScrollView>
                </View>

                {parsedDiff.files.length > 0 ? (
                  <>
                    <Text style={styles.sectionLabel}>Diff summary</Text>
                    <View style={styles.diffSummaryRow}>
                      <View style={styles.diffSummaryPill}>
                        <Text style={styles.diffSummaryLabel}>Files</Text>
                        <Text style={styles.diffSummaryValue}>{parsedDiff.files.length}</Text>
                      </View>
                      <View style={styles.diffSummaryPill}>
                        <Text style={styles.diffSummaryLabel}>Added</Text>
                        <Text style={[styles.diffSummaryValue, styles.fileAdded]}>
                          +{parsedDiff.totalAdditions}
                        </Text>
                      </View>
                      <View style={styles.diffSummaryPill}>
                        <Text style={styles.diffSummaryLabel}>Removed</Text>
                        <Text style={[styles.diffSummaryValue, styles.fileRemoved]}>
                          -{parsedDiff.totalDeletions}
                        </Text>
                      </View>
                    </View>
                  </>
                ) : null}

                <Text style={styles.sectionLabel}>Unified diff</Text>
                <View
                  style={styles.diffCard}
                  onLayout={(event) => {
                    diffSectionOffsetRef.current = event.nativeEvent.layout.y;
                  }}
                >
                  {parsedDiff.files.length === 0 ? (
                    <Text style={styles.emptyFilesText}>
                      No patch output for current changes yet (likely untracked files only).
                    </Text>
                  ) : (
                    <>
                      <ScrollView
                        horizontal
                        style={styles.diffTabsScroll}
                        contentContainerStyle={styles.diffTabsContent}
                        showsHorizontalScrollIndicator={false}
                        nestedScrollEnabled
                        keyboardShouldPersistTaps="handled"
                        onTouchStart={disableBodyScroll}
                        onTouchCancel={enableBodyScroll}
                        onTouchEnd={enableBodyScroll}
                      >
                        {parsedDiff.files.map((file) => {
                          const selected = file.id === activeDiffTabId;
                          const highlighted = file.id === highlightedDiffFileId;
                          return (
                            <Pressable
                              key={file.id}
                              onPress={() => selectDiffFile(file.id)}
                              style={({ pressed }) => [
                                styles.diffTab,
                                selected && styles.diffTabActive,
                                highlighted && styles.diffTabHighlighted,
                                pressed && styles.diffTabPressed,
                              ]}
                            >
                              <Text style={styles.diffTabTitle}>
                                {file.displayPath}
                              </Text>
                              <View style={styles.diffTabStats}>
                                <Text style={styles.fileAdded}>+{file.additions}</Text>
                                <Text style={styles.fileRemoved}>-{file.deletions}</Text>
                              </View>
                            </Pressable>
                          );
                        })}
                      </ScrollView>

                  {diffFileForView ? (
                    <>
                      <View style={styles.diffFileHeader}>
                        <Text style={styles.diffFilePath}>
                          {diffFileForView.displayPath}
                        </Text>
                        <Text style={styles.diffFileStatus}>{diffFileForView.status}</Text>
                      </View>

                      {showDiffFileSwitching ? (
                        <View style={styles.diffLoadingContainer}>
                          <ActivityIndicator color={theme.colors.textPrimary} size="small" />
                          <Text style={styles.diffLoadingText}>Loading diff…</Text>
                        </View>
                      ) : diffFileForView.hunks.length === 0 ? (
                        <Text style={styles.emptyFilesText}>
                          No textual hunks available for this file.
                        </Text>
                      ) : (
                        <ScrollView
                          style={[styles.diffVerticalScroll, { maxHeight: diffViewerMaxHeight }]}
                          contentContainerStyle={styles.diffVerticalContent}
                          showsVerticalScrollIndicator
                          nestedScrollEnabled
                          keyboardShouldPersistTaps="handled"
                          onTouchStart={disableBodyScroll}
                          onTouchCancel={enableBodyScroll}
                          onTouchEnd={enableBodyScroll}
                          onScrollBeginDrag={disableBodyScroll}
                          onScrollEndDrag={enableBodyScroll}
                          onMomentumScrollEnd={enableBodyScroll}
                        >
                          <ScrollView
                            horizontal
                            showsHorizontalScrollIndicator
                            nestedScrollEnabled
                            keyboardShouldPersistTaps="handled"
                            onTouchStart={disableBodyScroll}
                            onTouchCancel={enableBodyScroll}
                            onTouchEnd={enableBodyScroll}
                          >
                            <View style={styles.diffLines}>
                              {diffFileForView.hunks.map((hunk) => (
                                <View
                                  key={`${hunk.header}:${hunk.oldStart}:${hunk.newStart}`}
                                  style={styles.hunkBlock}
                                >
                                  <Text style={styles.hunkHeader}>{hunk.header}</Text>
                                  {hunk.lines.map((line, lineIndex) => (
                                    <View
                                      key={`${hunk.header}:${lineIndex}`}
                                      style={[
                                        styles.diffLineRow,
                                        line.kind === 'add' && styles.diffLineRowAdd,
                                        line.kind === 'remove' && styles.diffLineRowRemove,
                                        line.kind === 'meta' && styles.diffLineRowMeta,
                                      ]}
                                    >
                                      <Text style={styles.diffLineNumber}>
                                        {formatDiffLineNumber(line.oldLineNumber)}
                                      </Text>
                                      <Text style={styles.diffLineNumber}>
                                        {formatDiffLineNumber(line.newLineNumber)}
                                      </Text>
                                      <Text
                                        style={[
                                          styles.diffLinePrefix,
                                          line.kind === 'add' && styles.diffLinePrefixAdd,
                                          line.kind === 'remove' && styles.diffLinePrefixRemove,
                                          line.kind === 'meta' && styles.diffLinePrefixMeta,
                                        ]}
                                      >
                                        {line.prefix}
                                      </Text>
                                      <Text selectable style={styles.diffLineText}>
                                        {line.content || ' '}
                                      </Text>
                                    </View>
                                  ))}
                                </View>
                              ))}
                            </View>
                          </ScrollView>
                        </ScrollView>
                      )}
                    </>
                  ) : null}
                </>
              )}
            </View>
          </>
        ) : null}
          </>
        )}

        {error ? <Text style={styles.errorText}>{error}</Text> : null}
      </ScrollView>
    </SafeAreaView>
  );
}

const createStyles = (theme: AppTheme) => StyleSheet.create({
  container: {
    flex: 1,
    backgroundColor: theme.colors.bgMain,
  },
  header: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: theme.spacing.sm,
    paddingHorizontal: theme.spacing.lg,
    paddingVertical: theme.spacing.md,
  },
  backBtn: {
    padding: theme.spacing.xs,
  },
  headerTitles: {
    flex: 1,
  },
  headerTitle: {
    ...theme.typography.headline,
    color: theme.colors.textPrimary,
  },
  headerSubtitle: {
    ...theme.typography.caption,
    color: theme.colors.textMuted,
  },
  refreshBtn: {
    padding: theme.spacing.xs,
    borderRadius: theme.radius.full,
  },
  refreshBtnPressed: {
    backgroundColor: theme.colors.bgItem,
  },
  refreshBtnDisabled: {
    opacity: 0.4,
  },
  body: {
    flex: 1,
  },
  bodyContent: {
    padding: theme.spacing.lg,
    gap: theme.spacing.md,
  },
  loader: {
    marginTop: theme.spacing.lg,
  },
  card: {
    borderRadius: theme.radius.md,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.colors.borderLight,
    padding: theme.spacing.md,
    backgroundColor: theme.colors.bgItem,
    gap: theme.spacing.sm,
  },
  workspaceCard: {
    gap: theme.spacing.xs,
  },
  reviewCard: {
    borderRadius: theme.radius.md,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.colors.borderLight,
    padding: theme.spacing.md,
    backgroundColor: theme.colors.bgItem,
    gap: theme.spacing.md,
  },
  reviewCardClean: {
    borderColor: theme.colors.successBorder,
  },
  reviewCardDirty: {
    borderColor: theme.colors.borderLight,
  },
  reviewHeader: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: theme.spacing.sm,
  },
  reviewIconWrap: {
    width: 34,
    height: 34,
    borderRadius: theme.radius.full,
    alignItems: 'center',
    justifyContent: 'center',
    backgroundColor: theme.colors.bgInput,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.colors.borderLight,
  },
  reviewCopy: {
    flex: 1,
    minWidth: 0,
    gap: 2,
  },
  reviewTitle: {
    ...theme.typography.body,
    color: theme.colors.textPrimary,
    fontWeight: '700',
  },
  reviewDetail: {
    ...theme.typography.caption,
    color: theme.colors.textSecondary,
  },
  reviewStatsRow: {
    flexDirection: 'row',
    gap: theme.spacing.sm,
  },
  reviewStat: {
    flex: 1,
    minWidth: 0,
    borderRadius: theme.radius.sm,
    backgroundColor: theme.colors.bgInput,
    paddingHorizontal: theme.spacing.sm,
    paddingVertical: 7,
    gap: 2,
  },
  reviewStatLabel: {
    ...theme.typography.caption,
    color: theme.colors.textMuted,
    fontSize: 10,
    lineHeight: 13,
  },
  reviewStatValue: {
    ...theme.typography.body,
    color: theme.colors.textPrimary,
    fontWeight: '700',
  },
  reviewFiles: {
    gap: 6,
  },
  reviewActionRow: {
    flexDirection: 'row',
    flexWrap: 'wrap',
    gap: theme.spacing.sm,
  },
  reviewFileRow: {
    minHeight: 26,
    flexDirection: 'row',
    alignItems: 'center',
    gap: theme.spacing.sm,
  },
  reviewFileCode: {
    ...theme.typography.mono,
    width: 24,
    color: theme.colors.textMuted,
    fontSize: 11,
  },
  reviewFilePath: {
    ...theme.typography.caption,
    flex: 1,
    color: theme.colors.textPrimary,
    fontWeight: '600',
  },
  reviewFileStats: {
    ...theme.typography.mono,
    color: theme.colors.textMuted,
    fontSize: 11,
  },
  branchHeaderRow: {
    gap: theme.spacing.sm,
  },
  branchActionsRow: {
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: theme.spacing.sm,
  },
  branchBadge: {
    flexDirection: 'row',
    alignItems: 'flex-start',
    gap: theme.spacing.xs,
    paddingHorizontal: theme.spacing.sm,
    paddingVertical: 7,
    borderRadius: theme.radius.full,
    backgroundColor: theme.colors.bgInput,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.colors.borderLight,
  },
  branchBadgeText: {
    ...theme.typography.body,
    color: theme.colors.textPrimary,
    fontWeight: '700',
    flex: 1,
    lineHeight: 21,
  },
  branchSwitchToggle: {
    minHeight: 34,
    flexDirection: 'row',
    alignItems: 'center',
    gap: theme.spacing.xs,
    borderRadius: theme.radius.full,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.colors.borderLight,
    backgroundColor: theme.colors.bgInput,
    paddingHorizontal: theme.spacing.sm,
    paddingVertical: 7,
  },
  branchSwitchToggleActive: {
    borderColor: theme.colors.borderHighlight,
    backgroundColor: theme.colors.bgCanvasAccent,
  },
  branchSwitchTogglePressed: {
    opacity: 0.82,
  },
  branchSwitchToggleText: {
    ...theme.typography.caption,
    color: theme.colors.textPrimary,
    fontWeight: '700',
  },
  branchSwitchPanel: {
    gap: theme.spacing.sm,
  },
  branchPanelHeader: {
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: theme.spacing.sm,
  },
  branchPanelTitle: {
    ...theme.typography.caption,
    color: theme.colors.textMuted,
    textTransform: 'uppercase',
    letterSpacing: 0,
  },
  branchPanelSelected: {
    ...theme.typography.caption,
    flex: 1,
    minWidth: 0,
    textAlign: 'right',
    color: theme.colors.textSecondary,
  },
  branchSwitchButton: {
    minHeight: 46,
    alignItems: 'center',
    justifyContent: 'center',
    borderRadius: theme.radius.md,
    backgroundColor: theme.colors.accent,
    paddingHorizontal: theme.spacing.md,
  },
  branchSwitchButtonText: {
    ...theme.typography.headline,
    color: theme.colors.accentText,
    fontSize: 14,
  },
  branchList: {
    maxHeight: 260,
    borderRadius: theme.radius.md,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.colors.borderLight,
    backgroundColor: theme.colors.bgInput,
  },
  branchListContent: {
    paddingVertical: theme.spacing.xs,
  },
  branchRow: {
    minHeight: 52,
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: theme.spacing.sm,
    paddingHorizontal: theme.spacing.md,
    paddingVertical: theme.spacing.sm,
    borderTopWidth: StyleSheet.hairlineWidth,
    borderTopColor: theme.colors.borderLight,
  },
  branchRowSelected: {
    backgroundColor: theme.colors.bgCanvasAccent,
  },
  branchRowPressed: {
    opacity: 0.8,
  },
  branchRowTextBlock: {
    flex: 1,
    minWidth: 0,
    gap: 2,
  },
  branchRowName: {
    ...theme.typography.body,
    color: theme.colors.textPrimary,
    fontWeight: '600',
  },
  branchRowMeta: {
    ...theme.typography.caption,
    color: theme.colors.textMuted,
  },
  repoStateBadge: {
    paddingHorizontal: theme.spacing.sm,
    paddingVertical: 7,
    borderRadius: theme.radius.full,
  },
  repoStateBadgeClean: {
    backgroundColor: theme.colors.successBg,
  },
  repoStateBadgeDirty: {
    backgroundColor: theme.colors.errorBg,
  },
  repoStateBadgeText: {
    ...theme.typography.caption,
    color: theme.colors.textPrimary,
    fontWeight: '700',
    letterSpacing: 0,
    textTransform: 'uppercase',
  },
  statsGrid: {
    flexDirection: 'row',
    flexWrap: 'wrap',
    gap: theme.spacing.sm,
  },
  statTile: {
    flexBasis: '48%',
    flexGrow: 0,
    backgroundColor: theme.colors.bgInput,
    borderRadius: theme.radius.md,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.colors.borderLight,
    paddingHorizontal: theme.spacing.md,
    paddingVertical: theme.spacing.sm,
    gap: 2,
  },
  statTileLabel: {
    ...theme.typography.caption,
    color: theme.colors.textMuted,
    textTransform: 'uppercase',
    letterSpacing: 0,
  },
  statTileValue: {
    ...theme.typography.headline,
    color: theme.colors.textPrimary,
    fontSize: 16,
  },
  sectionLabel: {
    ...theme.typography.caption,
    textTransform: 'uppercase',
    letterSpacing: 0,
    marginTop: theme.spacing.sm,
    marginBottom: theme.spacing.xs,
  },
  sectionLabelResetMargin: {
    marginTop: 0,
    marginBottom: 0,
  },
  input: {
    backgroundColor: theme.colors.bgInput,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.colors.borderLight,
    borderRadius: theme.radius.md,
    paddingHorizontal: theme.spacing.lg,
    paddingVertical: theme.spacing.md,
    color: theme.colors.textPrimary,
    fontSize: 15,
  },
  workspaceInput: {
    minHeight: 44,
    paddingTop: 7,
    paddingBottom: 7,
    fontSize: 14,
    lineHeight: 20,
    includeFontPadding: false,
  },
  actionBtn: {
    backgroundColor: theme.colors.accent,
    borderRadius: theme.radius.md,
    paddingVertical: theme.spacing.md,
    alignItems: 'center',
    marginTop: theme.spacing.sm,
  },
  actionBtnPressed: {
    backgroundColor: theme.colors.accentPressed,
  },
  actionBtnDisabled: {
    backgroundColor: theme.colors.bgInput,
    opacity: 0.6,
  },
  pushBtn: {
    marginTop: theme.spacing.xs,
  },
  prCard: {
    borderRadius: theme.radius.md,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.colors.borderLight,
    backgroundColor: theme.colors.bgItem,
    padding: theme.spacing.md,
    gap: theme.spacing.sm,
    marginTop: theme.spacing.xs,
  },
  prToggle: {
    minHeight: 34,
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: theme.spacing.sm,
    borderRadius: theme.radius.full,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.colors.borderLight,
    backgroundColor: theme.colors.bgInput,
    paddingHorizontal: theme.spacing.md,
    paddingVertical: 7,
  },
  prToggleActive: {
    borderColor: theme.colors.borderHighlight,
    backgroundColor: theme.colors.bgCanvasAccent,
  },
  prToggleLabel: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: theme.spacing.xs,
  },
  prToggleText: {
    ...theme.typography.caption,
    color: theme.colors.textPrimary,
    fontWeight: '700',
  },
  prPanel: {
    gap: theme.spacing.sm,
  },
  prFieldLabel: {
    ...theme.typography.caption,
    color: theme.colors.textMuted,
    textTransform: 'uppercase',
    letterSpacing: 0,
  },
  prBodyInput: {
    minHeight: 80,
    paddingTop: theme.spacing.md,
    lineHeight: 20,
  },
  prDraftRow: {
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: theme.spacing.sm,
  },
  prDraftCopy: {
    flex: 1,
    minWidth: 0,
    gap: 2,
  },
  prDraftLabel: {
    ...theme.typography.body,
    color: theme.colors.textPrimary,
    fontWeight: '600',
  },
  prDraftHint: {
    ...theme.typography.caption,
    color: theme.colors.textMuted,
  },
  prResult: {
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: theme.spacing.sm,
    borderRadius: theme.radius.md,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.colors.successBorder,
    backgroundColor: theme.colors.successBg,
    paddingHorizontal: theme.spacing.md,
    paddingVertical: theme.spacing.sm,
  },
  prResultCopy: {
    flex: 1,
    minWidth: 0,
    gap: 2,
  },
  prResultTitle: {
    ...theme.typography.body,
    color: theme.colors.textPrimary,
    fontWeight: '600',
  },
  prResultUrl: {
    ...theme.typography.caption,
    color: theme.colors.textSecondary,
  },
  syncActionRow: {
    flexDirection: 'row',
    gap: theme.spacing.sm,
    marginTop: theme.spacing.sm,
  },
  syncActionBtn: {
    flex: 1,
    borderRadius: theme.radius.md,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.colors.borderLight,
    backgroundColor: theme.colors.bgInput,
    paddingVertical: theme.spacing.md,
    alignItems: 'center',
  },
  syncActionText: {
    ...theme.typography.headline,
    color: theme.colors.textPrimary,
    fontSize: 15,
  },
  actionBtnText: {
    ...theme.typography.headline,
    color: theme.colors.accentText,
    fontSize: 15,
  },
  actionBtnTextDisabled: {
    color: theme.colors.textMuted,
  },
  metaText: {
    ...theme.typography.caption,
    color: theme.colors.textSecondary,
  },
  warningText: {
    ...theme.typography.caption,
    color: theme.colors.textMuted,
  },
  infoRow: {
    gap: 4,
    paddingVertical: theme.spacing.sm,
  },
  separator: {
    height: StyleSheet.hairlineWidth,
    backgroundColor: theme.colors.borderLight,
  },
  infoLabel: {
    ...theme.typography.caption,
    color: theme.colors.textMuted,
    textTransform: 'uppercase',
    letterSpacing: 0,
  },
  infoValue: {
    ...theme.typography.body,
    fontWeight: '600',
    color: theme.colors.textPrimary,
    lineHeight: 22,
  },
  clean: {
    color: theme.colors.statusComplete,
  },
  dirty: {
    color: theme.colors.statusError,
  },
  latestCommitBlock: {
    gap: 4,
  },
  latestCommitHeader: {
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: theme.spacing.sm,
  },
  latestCommitLabel: {
    ...theme.typography.caption,
    color: theme.colors.textMuted,
    textTransform: 'uppercase',
    letterSpacing: 0,
  },
  latestCommitHash: {
    ...theme.typography.mono,
    color: theme.colors.textMuted,
    fontSize: 12,
  },
  latestCommitSubject: {
    ...theme.typography.body,
    color: theme.colors.textPrimary,
    fontWeight: '600',
  },
  latestCommitMeta: {
    ...theme.typography.caption,
    color: theme.colors.textMuted,
  },
  historyList: {
    gap: 0,
  },
  historyEntry: {
    paddingVertical: theme.spacing.sm,
    gap: theme.spacing.xs,
  },
  historyEntryBorder: {
    borderBottomWidth: StyleSheet.hairlineWidth,
    borderBottomColor: theme.colors.borderLight,
  },
  historyEntryHeader: {
    flexDirection: 'row',
    alignItems: 'flex-start',
    justifyContent: 'space-between',
    gap: theme.spacing.sm,
  },
  historyEntrySubject: {
    ...theme.typography.body,
    color: theme.colors.textPrimary,
    fontWeight: '600',
    flex: 1,
  },
  historyEntryMeta: {
    ...theme.typography.caption,
    color: theme.colors.textMuted,
  },
  historyHashBadge: {
    paddingHorizontal: theme.spacing.xs,
    paddingVertical: 4,
    borderRadius: theme.radius.sm,
    backgroundColor: theme.colors.bgInput,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.colors.borderLight,
  },
  historyHashBadgeText: {
    ...theme.typography.mono,
    color: theme.colors.textSecondary,
    fontSize: 11,
  },
  historyRefRow: {
    flexDirection: 'row',
    flexWrap: 'wrap',
    gap: theme.spacing.xs,
  },
  historyRefChip: {
    paddingHorizontal: theme.spacing.xs,
    paddingVertical: 4,
    borderRadius: theme.radius.full,
    backgroundColor: theme.colors.bgInput,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.colors.borderLight,
  },
  historyRefChipHead: {
    borderColor: theme.colors.borderHighlight,
    backgroundColor: theme.colors.bgCanvasAccent,
  },
  historyRefChipText: {
    ...theme.typography.caption,
    color: theme.colors.textSecondary,
  },
  filesCard: {
    backgroundColor: theme.colors.bgItem,
    borderRadius: theme.radius.md,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.colors.borderLight,
    overflow: 'hidden',
  },
  filesHeaderRow: {
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: theme.spacing.sm,
    marginTop: theme.spacing.sm,
  },
  filesHeaderActions: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: theme.spacing.xs,
  },
  filesScroll: {
    minHeight: 56,
  },
  filesScrollContent: {
    paddingVertical: theme.spacing.xs,
  },
  fileRow: {
    flexDirection: 'row',
    alignItems: 'flex-start',
    gap: theme.spacing.sm,
    paddingHorizontal: theme.spacing.md,
    paddingVertical: theme.spacing.sm,
    borderTopWidth: StyleSheet.hairlineWidth,
    borderTopColor: theme.colors.borderLight,
  },
  fileCode: {
    ...theme.typography.mono,
    color: theme.colors.textMuted,
    width: 24,
    fontSize: 12,
    lineHeight: 18,
  },
  filePath: {
    ...theme.typography.body,
    color: theme.colors.textSecondary,
    flex: 1,
    flexShrink: 1,
    lineHeight: 18,
  },
  filePathPressable: {
    flex: 1,
  },
  filePathInteractive: {
    color: theme.colors.textPrimary,
  },
  filePathDisabled: {
    opacity: 0.6,
  },
  fileStats: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: theme.spacing.xs,
    marginLeft: theme.spacing.sm,
  },
  fileActions: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: theme.spacing.xs,
    marginLeft: theme.spacing.sm,
  },
  fileActionBtn: {
    borderRadius: theme.radius.sm,
    borderWidth: StyleSheet.hairlineWidth,
    paddingHorizontal: theme.spacing.sm,
    paddingVertical: 6,
  },
  fileActionBtnStage: {
    borderColor: theme.colors.successBorder,
    backgroundColor: theme.colors.successBg,
  },
  fileActionBtnUnstage: {
    borderColor: theme.colors.errorBorder,
    backgroundColor: theme.colors.errorBg,
  },
  fileActionBtnPressed: {
    opacity: 0.8,
  },
  fileActionBtnDisabled: {
    opacity: 0.55,
  },
  fileActionText: {
    ...theme.typography.caption,
    color: theme.colors.textPrimary,
    fontWeight: '600',
  },
  fileActionBtnDiscard: {
    borderColor: theme.colors.errorBorder,
    backgroundColor: theme.colors.errorBg,
  },
  fileActionTextDiscard: {
    color: theme.colors.error,
  },
  bulkActionBtn: {
    borderRadius: theme.radius.sm,
    borderWidth: StyleSheet.hairlineWidth,
    paddingHorizontal: theme.spacing.sm,
    paddingVertical: 7,
  },
  bulkActionBtnStage: {
    borderColor: theme.colors.successBorder,
    backgroundColor: theme.colors.successBg,
  },
  bulkActionBtnUnstage: {
    borderColor: theme.colors.errorBorder,
    backgroundColor: theme.colors.errorBg,
  },
  bulkActionText: {
    ...theme.typography.caption,
    color: theme.colors.textPrimary,
    fontWeight: '600',
  },
  fileAdded: {
    ...theme.typography.mono,
    color: theme.colors.statusComplete,
    fontSize: 12,
  },
  fileRemoved: {
    ...theme.typography.mono,
    color: theme.colors.statusError,
    fontSize: 12,
  },
  diffSummaryRow: {
    flexDirection: 'row',
    gap: theme.spacing.sm,
  },
  diffSummaryPill: {
    flex: 1,
    backgroundColor: theme.colors.bgItem,
    borderRadius: theme.radius.md,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.colors.borderLight,
    paddingHorizontal: theme.spacing.md,
    paddingVertical: theme.spacing.sm,
    gap: 2,
  },
  diffSummaryLabel: {
    ...theme.typography.caption,
    color: theme.colors.textMuted,
  },
  diffSummaryValue: {
    ...theme.typography.body,
    fontWeight: '700',
    color: theme.colors.textPrimary,
  },
  diffCard: {
    backgroundColor: theme.colors.bgItem,
    borderRadius: theme.radius.md,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.colors.borderLight,
    overflow: 'hidden',
  },
  diffTabsScroll: {
    borderBottomWidth: StyleSheet.hairlineWidth,
    borderBottomColor: theme.colors.borderLight,
  },
  diffTabsContent: {
    paddingHorizontal: theme.spacing.sm,
    paddingVertical: theme.spacing.sm,
    gap: theme.spacing.sm,
  },
  diffTab: {
    minWidth: 140,
    maxWidth: 220,
    backgroundColor: theme.colors.bgInput,
    borderRadius: theme.radius.sm,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: theme.colors.borderLight,
    paddingHorizontal: theme.spacing.sm,
    paddingVertical: theme.spacing.sm,
    gap: theme.spacing.xs,
  },
  diffTabActive: {
    borderColor: theme.colors.borderHighlight,
    backgroundColor: theme.colors.bgItem,
  },
  diffTabHighlighted: {
    borderColor: theme.colors.accent,
    backgroundColor: theme.colors.bgCanvasAccent,
  },
  diffTabPressed: {
    opacity: 0.85,
  },
  diffTabTitle: {
    ...theme.typography.body,
    color: theme.colors.textPrimary,
    flexShrink: 1,
    fontSize: 13,
    lineHeight: 18,
  },
  diffTabStats: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: theme.spacing.xs,
  },
  diffFileHeader: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: theme.spacing.md,
    justifyContent: 'space-between',
    paddingHorizontal: theme.spacing.md,
    paddingVertical: theme.spacing.sm,
    borderBottomWidth: StyleSheet.hairlineWidth,
    borderBottomColor: theme.colors.borderLight,
  },
  diffFilePath: {
    ...theme.typography.body,
    color: theme.colors.textSecondary,
    flex: 1,
    flexShrink: 1,
    fontSize: 13,
    lineHeight: 18,
  },
  diffFileStatus: {
    ...theme.typography.caption,
    textTransform: 'uppercase',
    letterSpacing: 0,
    color: theme.colors.textMuted,
  },
  diffLoadingContainer: {
    minHeight: 120,
    alignItems: 'center',
    justifyContent: 'center',
    paddingHorizontal: theme.spacing.md,
    paddingVertical: theme.spacing.lg,
    gap: theme.spacing.sm,
  },
  diffLoadingText: {
    ...theme.typography.caption,
    color: theme.colors.textMuted,
  },
  diffVerticalScroll: {
    minHeight: 120,
  },
  diffVerticalContent: {
    paddingVertical: theme.spacing.sm,
  },
  diffLines: {
    minWidth: '100%',
  },
  hunkBlock: {
    marginBottom: theme.spacing.sm,
  },
  hunkHeader: {
    ...theme.typography.mono,
    color: theme.colors.accent,
    backgroundColor: theme.colors.toolBlockBg,
    paddingHorizontal: theme.spacing.md,
    paddingVertical: theme.spacing.xs,
    borderTopWidth: StyleSheet.hairlineWidth,
    borderTopColor: theme.colors.borderLight,
    borderBottomWidth: StyleSheet.hairlineWidth,
    borderBottomColor: theme.colors.borderLight,
  },
  diffLineRow: {
    flexDirection: 'row',
    alignItems: 'flex-start',
    minWidth: '100%',
  },
  diffLineRowAdd: {
    backgroundColor: theme.colors.successBg,
  },
  diffLineRowRemove: {
    backgroundColor: theme.colors.errorBg,
  },
  diffLineRowMeta: {
    backgroundColor: theme.colors.bgCanvasAccent,
  },
  diffLineNumber: {
    ...theme.typography.mono,
    width: 44,
    textAlign: 'right',
    color: theme.colors.textMuted,
    paddingHorizontal: theme.spacing.xs,
    paddingVertical: 3,
    fontSize: 11,
    lineHeight: 17,
  },
  diffLinePrefix: {
    ...theme.typography.mono,
    width: 16,
    color: theme.colors.textMuted,
    paddingVertical: 3,
    fontSize: 11,
    lineHeight: 17,
  },
  diffLinePrefixAdd: {
    color: theme.colors.statusComplete,
  },
  diffLinePrefixRemove: {
    color: theme.colors.statusError,
  },
  diffLinePrefixMeta: {
    color: theme.colors.textMuted,
  },
  diffLineText: {
    ...theme.typography.mono,
    color: theme.colors.textPrimary,
    paddingRight: theme.spacing.md,
    paddingVertical: 3,
    fontSize: 12,
    lineHeight: 17,
  },
  emptyFilesText: {
    ...theme.typography.caption,
    color: theme.colors.textMuted,
    paddingHorizontal: theme.spacing.md,
    paddingVertical: theme.spacing.sm,
  },
  errorText: {
    ...theme.typography.caption,
    color: theme.colors.error,
    marginTop: theme.spacing.xs,
  },
});

interface ChangedFileEntry {
  code: string;
  path: string;
  stagePath: string;
  staged: boolean;
  unstaged: boolean;
  untracked: boolean;
}

function parseChangedFiles(rawStatus: string): ChangedFileEntry[] {
  const lines = rawStatus
    .split('\n')
    .map((line) => line.trimEnd())
    .filter(Boolean);

  const files: ChangedFileEntry[] = [];
  for (const line of lines) {
    if (line.startsWith('## ')) {
      continue;
    }

    if (line.length < 3) {
      continue;
    }

    const indexStatus = line[0] ?? ' ';
    const worktreeStatus = line[1] ?? ' ';
    const code = `${indexStatus}${worktreeStatus}`;
    const path = line.slice(3).trim();
    if (!path) {
      continue;
    }

    const stagePath = extractStagePath(path);
    const untracked = code === '??';
    const staged = !untracked && indexStatus !== ' ';
    const unstaged = untracked || worktreeStatus !== ' ';

    files.push({
      code,
      path,
      stagePath,
      staged,
      unstaged,
      untracked,
    });
  }

  return files;
}

function mapStatusFileToChangedEntry(file: GitStatusFile): ChangedFileEntry {
  const displayPath = file.originalPath ? `${file.originalPath} -> ${file.path}` : file.path;
  return {
    code: `${file.indexStatus}${file.worktreeStatus}`,
    path: displayPath,
    stagePath: file.path,
    staged: file.staged,
    unstaged: file.unstaged,
    untracked: file.untracked,
  };
}

function parseAheadCount(rawStatus: string): number {
  const header = rawStatus
    .split('\n')
    .map((line) => line.trim())
    .find((line) => line.startsWith('## '));
  if (!header) {
    return 0;
  }

  const match = header.match(/\bahead\s+(\d+)\b/i);
  if (!match) {
    return 0;
  }

  const value = Number.parseInt(match[1], 10);
  return Number.isFinite(value) && value > 0 ? value : 0;
}

function parseBehindCount(rawStatus: string): number {
  const header = rawStatus
    .split('\n')
    .map((line) => line.trim())
    .find((line) => line.startsWith('## '));
  if (!header) {
    return 0;
  }

  const match = header.match(/\bbehind\s+(\d+)\b/i);
  if (!match) {
    return 0;
  }

  const value = Number.parseInt(match[1], 10);
  return Number.isFinite(value) && value > 0 ? value : 0;
}

function parseHasUpstream(rawStatus: string): boolean {
  const header = rawStatus
    .split('\n')
    .map((line) => line.trim())
    .find((line) => line.startsWith('## '));
  return header?.includes('...') ?? false;
}

function parseUpstreamBranch(rawStatus: string): string | null {
  const header = rawStatus
    .split('\n')
    .map((line) => line.trim())
    .find((line) => line.startsWith('## '));
  if (!header) {
    return null;
  }

  const normalized = header.replace(/^##\s+/, '');
  const upstreamSection = normalized.split('...')[1] ?? '';
  const upstream = upstreamSection.split('[')[0]?.trim() ?? '';
  return upstream || null;
}

function formatSyncDisplay(aheadCount: number, behindCount: number): string | null {
  if (aheadCount <= 0 && behindCount <= 0) {
    return null;
  }

  const parts: string[] = [];
  if (aheadCount > 0) {
    parts.push(`${aheadCount} ahead`);
  }
  if (behindCount > 0) {
    parts.push(`${behindCount} behind`);
  }
  return parts.join(', ');
}

function isPublishableBranch(branch: string | null | undefined): boolean {
  const normalized = branch?.trim();
  return Boolean(normalized && normalized !== 'unknown' && !normalized.startsWith('HEAD'));
}

function formatRelativeTime(value: string): string {
  const timestamp = Date.parse(value);
  if (!Number.isFinite(timestamp)) {
    return value;
  }

  const deltaSeconds = Math.round((timestamp - Date.now()) / 1000);
  const absoluteSeconds = Math.abs(deltaSeconds);

  if (absoluteSeconds < 60) {
    return deltaSeconds >= 0 ? 'in a moment' : 'just now';
  }

  const chosen: { unit: Intl.RelativeTimeFormatUnit; seconds: number } =
    absoluteSeconds < 60 * 60
      ? { unit: 'minute', seconds: 60 }
      : absoluteSeconds < 60 * 60 * 24
        ? { unit: 'hour', seconds: 60 * 60 }
        : absoluteSeconds < 60 * 60 * 24 * 7
          ? { unit: 'day', seconds: 60 * 60 * 24 }
          : absoluteSeconds < 60 * 60 * 24 * 30
            ? { unit: 'week', seconds: 60 * 60 * 24 * 7 }
            : absoluteSeconds < 60 * 60 * 24 * 365
              ? { unit: 'month', seconds: 60 * 60 * 24 * 30 }
              : { unit: 'year', seconds: 60 * 60 * 24 * 365 };

  const valueInUnit = Math.round(deltaSeconds / chosen.seconds);
  try {
    return new Intl.RelativeTimeFormat(undefined, { numeric: 'auto' }).format(
      valueInUnit,
      chosen.unit
    );
  } catch {
    const label = Math.abs(valueInUnit) === 1 ? chosen.unit : `${chosen.unit}s`;
    return valueInUnit < 0 ? `${Math.abs(valueInUnit)} ${label} ago` : `in ${valueInUnit} ${label}`;
  }
}

function formatDiffLineNumber(value: number | null): string {
  if (value === null || value <= 0) {
    return '';
  }
  return String(value);
}

function formatStatusCode(code: string): string {
  if (!code) {
    return '??';
  }
  if (code === '??') {
    return code;
  }

  const normalized = code.replace(/ /g, '·');
  return normalized.trim() ? normalized : '··';
}

function getDiffFileLookupKeys(file: UnifiedDiffFile): string[] {
  const keys = [file.displayPath, file.oldPath, file.newPath].filter(
    (value): value is string => Boolean(value)
  );
  return Array.from(new Set(keys));
}

function findDiffFileIdForEntry(
  entry: Pick<ChangedFileEntry, 'path' | 'stagePath'>,
  files: UnifiedDiffFile[]
): string | null {
  if (files.length === 0) {
    return null;
  }

  const lookupCandidates = new Set<string>([entry.path, entry.stagePath]);
  for (const file of files) {
    const keys = getDiffFileLookupKeys(file);
    if (keys.some((key) => lookupCandidates.has(key))) {
      return file.id;
    }
  }

  return null;
}

function findDiffFileIdForPath(
  path: string,
  files: UnifiedDiffFile[]
): string | null {
  const target = path.trim();
  if (!target || files.length === 0) {
    return null;
  }

  // Exact match against the diff's known path keys (display/old/new).
  for (const file of files) {
    if (getDiffFileLookupKeys(file).includes(target)) {
      return file.id;
    }
  }

  // Fall back to a suffix match so an absolute or differently-rooted focusPath
  // still resolves to its repo-relative diff entry.
  for (const file of files) {
    const keys = getDiffFileLookupKeys(file);
    if (keys.some((key) => target.endsWith(key) || key.endsWith(target))) {
      return file.id;
    }
  }

  return null;
}

function extractStagePath(path: string): string {
  const parts = path.split(' -> ');
  const candidate = parts[parts.length - 1]?.trim() ?? path.trim();
  return candidate || path.trim();
}
